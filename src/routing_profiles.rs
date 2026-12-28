//! Context-aware routing profile switcher (`WAN Failover`, `mwan3`, manual/whitelist modes).
//!
//! Switches active routing profiles cleanly using two tiers:
//! - Tier A (0 ms): instantaneous `clash_mode` switch via `PATCH /configs` when only
//!   section behaviors / node targets / domain overrides change.
//! - Tier B (atomic reload): full core config + `nftables` recompile when the profile changes
//!   `routing_strategy` (e.g., `split` <-> `full_tunnel`) or `default_tunnel_section`.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Value, json};

use crate::config_gen::{effective_default_tunnel_section, effective_routing_strategy};
use crate::core_mgr::CoreManager;
use crate::store::{
    GlobalSettings, RouterStoreData, RoutingProfile, normalize_profile_slug,
    normalize_routing_profiles,
};
use crate::ubus_bridge;
use crate::uplink_route_cache::detect_current_uplink_key;

const MWAN3_HOOK_BEGIN: &str = "# TACHYON-MWAN3-HOOK-BEGIN";
const MWAN3_HOOK_END: &str = "# TACHYON-MWAN3-HOOK-END";
const MWAN3_USER_PATH: &str = "/etc/mwan3.user";

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct Mwan3Status {
    pub installed: bool,
    pub running: bool,
    pub hook_installed: bool,
    pub online_ifaces: Vec<String>,
    pub offline_ifaces: Vec<String>,
    pub active_iface: String,
    pub active_device: String,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct WhitelistProbeProfileState {
    pub active: bool,
    pub activate_streak: u32,
    pub recover_streak: u32,
    pub baseline_ok: Option<bool>,
    pub restricted_ok_count: usize,
    pub restricted_total: usize,
    pub tunnel_ok: Option<bool>,
    pub status: String,
    pub checked_at: i64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct ActiveUplinkContext {
    pub active_iface: String,
    pub active_device: String,
    pub wan_failover_active: String,
    pub is_on_backup: bool,
    pub source: String,
    pub mwan3: Mwan3Status,
    #[serde(default)]
    pub whitelist_probe_active_ids: Vec<String>,
}

#[derive(Debug, Clone, Default)]
struct ProfileSwitchRuntimeState {
    last_reason: String,
    last_auto_level_a_at: Option<Instant>,
    last_auto_level_b_at: Option<Instant>,
    mwan3_event_iface: String,
    mwan3_event_action: String,
    mwan3_event_at: Option<Instant>,
    whitelist_probes: HashMap<String, WhitelistProbeProfileState>,
}

static PROFILE_RUNTIME: LazyLock<Mutex<ProfileSwitchRuntimeState>> =
    LazyLock::new(|| Mutex::new(ProfileSwitchRuntimeState::default()));

pub fn get_last_switch_reason() -> String {
    PROFILE_RUNTIME
        .lock()
        .map(|g| g.last_reason.clone())
        .unwrap_or_default()
}

pub fn record_mwan3_event_hint(action: &str, iface: &str) {
    if let Ok(mut g) = PROFILE_RUNTIME.lock() {
        g.mwan3_event_action = action.trim().to_ascii_lowercase();
        g.mwan3_event_iface = iface.trim().to_string();
        g.mwan3_event_at = Some(Instant::now());
    }
}

fn current_mwan3_hook_block() -> &'static str {
    concat!(
        "# TACHYON-MWAN3-HOOK-BEGIN\n",
        "case \"$ACTION\" in\n",
        "    connected|disconnected|ifup|ifdown)\n",
        "        command -v tachyon >/dev/null 2>&1 && (tachyon profile mwan3-event \"$ACTION\" \"$INTERFACE\" >/dev/null 2>&1 &)\n",
        "        ;;\n",
        "esac\n",
        "# TACHYON-MWAN3-HOOK-END"
    )
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn has_mwan3_hook(content: &str) -> bool {
    content.contains(MWAN3_HOOK_BEGIN) && content.contains(MWAN3_HOOK_END)
}

/// Insert or remove the managed hook block inside `/etc/mwan3.user` while preserving all
/// existing user-authored content around it.
pub fn patch_mwan3_user_content(existing: &str, install: bool) -> String {
    let mut lines: Vec<&str> = Vec::new();
    let mut skipping = false;
    for line in existing.lines() {
        let trimmed = line.trim();
        if trimmed == MWAN3_HOOK_BEGIN {
            skipping = true;
            continue;
        }
        if skipping {
            if trimmed == MWAN3_HOOK_END {
                skipping = false;
            }
            continue;
        }
        lines.push(line);
    }

    // Trim trailing empty lines so repeated install/remove stays idempotent.
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }

    if !install {
        if lines.is_empty() {
            return String::new();
        }
        return format!("{}\n", lines.join("\n"));
    }

    if lines.is_empty() {
        return format!("#!/bin/sh\n\n{}\n", current_mwan3_hook_block());
    }

    let mut out = lines.join("\n");
    out.push_str("\n\n");
    out.push_str(current_mwan3_hook_block());
    out.push('\n');
    out
}

pub fn install_mwan3_hook_at(path: &Path) -> anyhow::Result<()> {
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let updated = patch_mwan3_user_content(&existing, true);
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, updated)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(path) {
            let mut perms = meta.permissions();
            perms.set_mode(perms.mode() | 0o755);
            let _ = std::fs::set_permissions(path, perms);
        }
    }
    Ok(())
}

pub fn remove_mwan3_hook_at(path: &Path) -> anyhow::Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let updated = patch_mwan3_user_content(&existing, false);
    if updated.trim().is_empty() {
        let _ = std::fs::remove_file(path);
    } else {
        std::fs::write(path, updated)?;
    }
    Ok(())
}

pub fn install_mwan3_hook() -> anyhow::Result<()> {
    install_mwan3_hook_at(Path::new(MWAN3_USER_PATH))
}

pub fn remove_mwan3_hook() -> anyhow::Result<()> {
    remove_mwan3_hook_at(Path::new(MWAN3_USER_PATH))
}

/// Parse `/etc/config/mwan3` interface metrics (lower metric = higher priority).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn parse_mwan3_uci_metrics(raw: &str) -> HashMap<String, u32> {
    let mut metrics = HashMap::new();
    let mut cur_kind = String::new();
    let mut cur_name = String::new();
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let tokens: Vec<&str> = t.split_whitespace().collect();
        if tokens.len() >= 2 && tokens[0] == "config" {
            cur_kind = tokens[1].to_ascii_lowercase();
            cur_name = tokens
                .get(2)
                .map(|s| s.trim_matches(['\'', '"']).to_string())
                .unwrap_or_default();
            continue;
        }
        if cur_kind == "member" && tokens.len() >= 3 && tokens[0] == "option" {
            let key = tokens[1];
            let val = tokens[2].trim_matches(['\'', '"']);
            if key == "interface" {
                cur_name = val.to_string();
            } else if key == "metric"
                && !cur_name.is_empty()
                && let Ok(m) = val.parse::<u32>()
            {
                let entry = metrics.entry(cur_name.clone()).or_insert(u32::MAX);
                if m < *entry {
                    *entry = m;
                }
            }
        }
    }
    metrics
}

/// Parse `ubus call mwan3 status` JSON into `(online_ifaces, offline_ifaces, best_online_iface)`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn parse_mwan3_ubus_status(
    json_str: &str,
    metrics: &HashMap<String, u32>,
) -> Option<(Vec<String>, Vec<String>, String)> {
    let val: Value = serde_json::from_str(json_str).ok()?;
    let ifaces = val.get("interfaces").and_then(Value::as_object)?;
    let mut online = Vec::new();
    let mut offline = Vec::new();
    let mut scored_online: Vec<(u32, String)> = Vec::new();

    for (name, info) in ifaces {
        let Some(obj) = info.as_object() else {
            continue;
        };
        let status = obj
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let enabled = obj.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        if !enabled {
            continue;
        }
        let is_online = status == "online"
            || (obj.get("running").and_then(Value::as_bool) == Some(true)
                && status != "offline"
                && status != "disconnected");
        if status == "online" || (is_online && status.is_empty()) {
            online.push(name.clone());
            let m = metrics.get(name).copied().unwrap_or_else(|| {
                if name.eq_ignore_ascii_case("wan") {
                    1
                } else {
                    10
                }
            });
            scored_online.push((m, name.clone()));
        } else if status == "offline" || status == "disconnected" || status == "disabled" {
            offline.push(name.clone());
        }
    }

    online.sort();
    offline.sort();
    scored_online.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let active = scored_online
        .first()
        .map(|(_, n)| n.clone())
        .unwrap_or_default();
    Some((online, offline, active))
}

#[cfg(target_os = "linux")]
pub fn detect_mwan3_status() -> Mwan3Status {
    let installed = Path::new("/etc/config/mwan3").exists()
        || Path::new("/usr/sbin/mwan3").exists()
        || Path::new("/sbin/mwan3").exists();
    let hook_installed = std::fs::read_to_string(MWAN3_USER_PATH)
        .map(|c| has_mwan3_hook(&c))
        .unwrap_or(false);
    if !installed {
        return Mwan3Status {
            installed: false,
            running: false,
            hook_installed,
            online_ifaces: Vec::new(),
            offline_ifaces: Vec::new(),
            active_iface: String::new(),
            active_device: String::new(),
        };
    }

    let metrics = std::fs::read_to_string("/etc/config/mwan3")
        .map(|s| parse_mwan3_uci_metrics(&s))
        .unwrap_or_default();

    let mut online_ifaces = Vec::new();
    let mut offline_ifaces = Vec::new();
    let mut active_iface = String::new();
    let mut running = false;

    if let Ok(output) = std::process::Command::new("ubus")
        .args(["call", "mwan3", "status"])
        .output()
        && output.status.success()
        && let Some((on, off, best)) =
            parse_mwan3_ubus_status(&String::from_utf8_lossy(&output.stdout), &metrics)
    {
        online_ifaces = on;
        offline_ifaces = off;
        active_iface = best;
        running = !online_ifaces.is_empty() || !offline_ifaces.is_empty();
    }

    if !running && let Ok(entries) = std::fs::read_dir("/var/run/mwan3track") {
        for entry in entries.flatten() {
            let iface = entry.file_name().to_string_lossy().to_string();
            let status_path = entry.path().join("STATUS");
            if let Ok(st) = std::fs::read_to_string(&status_path) {
                let s = st.trim().to_ascii_lowercase();
                if s == "online" {
                    online_ifaces.push(iface);
                    running = true;
                } else if !s.is_empty() {
                    offline_ifaces.push(iface);
                    running = true;
                }
            }
        }
        online_ifaces.sort();
        offline_ifaces.sort();
        if active_iface.is_empty() && !online_ifaces.is_empty() {
            let mut scored: Vec<(u32, &String)> = online_ifaces
                .iter()
                .map(|n| {
                    let m = metrics
                        .get(n)
                        .copied()
                        .unwrap_or_else(|| if n.eq_ignore_ascii_case("wan") { 1 } else { 10 });
                    (m, n)
                })
                .collect();
            scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
            if let Some((_, best)) = scored.first() {
                active_iface = (*best).clone();
            }
        }
    }

    let active_device = detect_default_route_device();
    Mwan3Status {
        installed,
        running,
        hook_installed,
        online_ifaces,
        offline_ifaces,
        active_iface,
        active_device,
    }
}

#[cfg(not(target_os = "linux"))]
pub fn detect_mwan3_status() -> Mwan3Status {
    Mwan3Status::default()
}

fn detect_default_route_device() -> String {
    detect_current_uplink_key()
        .and_then(|k| k.split('|').next().map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty())
        .unwrap_or_default()
}

#[derive(serde::Deserialize)]
struct WanFailoverStateProbe {
    #[serde(default)]
    active_wan: String,
    #[serde(default)]
    active_interface: String,
}

fn read_wan_failover_runtime_active(settings: &GlobalSettings) -> (String, String) {
    let path = crate::store::runtime_state_dir().join("wan_failover_state.json");
    if let Ok(raw) = std::fs::read_to_string(path)
        && let Ok(parsed) = crate::store::from_json_str_via_value::<WanFailoverStateProbe>(&raw)
    {
        let side = if parsed.active_wan.eq_ignore_ascii_case("backup") {
            "backup".to_string()
        } else {
            "primary".to_string()
        };
        let iface = if parsed.active_interface.trim().is_empty() {
            if side == "backup" {
                settings.wan_failover_backup.trim().to_string()
            } else {
                settings.wan_failover_primary.trim().to_string()
            }
        } else {
            parsed.active_interface.trim().to_string()
        };
        return (side, iface);
    }
    (
        "primary".to_string(),
        settings.wan_failover_primary.trim().to_string(),
    )
}

pub fn resolve_active_uplink_context(settings: &GlobalSettings) -> ActiveUplinkContext {
    let mwan3 = detect_mwan3_status();
    let route_dev = if !mwan3.active_device.is_empty() {
        mwan3.active_device.clone()
    } else {
        detect_default_route_device()
    };
    let primary_cfg = if settings.wan_failover_primary.trim().is_empty() {
        "wan"
    } else {
        settings.wan_failover_primary.trim()
    };
    let (wf_side, wf_iface) = read_wan_failover_runtime_active(settings);

    let (active_iface, is_on_backup, source) = if settings.wan_failover_enabled {
        let on_bak = wf_side == "backup";
        let eff_iface = if wf_iface.is_empty() {
            route_dev.clone()
        } else {
            wf_iface
        };
        (eff_iface, on_bak, "wan_failover".to_string())
    } else if mwan3.running && !mwan3.active_iface.is_empty() {
        let primary_offline = mwan3
            .offline_ifaces
            .iter()
            .any(|i| i.eq_ignore_ascii_case(primary_cfg));
        let switched_away = !mwan3.active_iface.eq_ignore_ascii_case(primary_cfg);
        (
            mwan3.active_iface.clone(),
            primary_offline || switched_away,
            "mwan3".to_string(),
        )
    } else if let Ok((hint_action, hint_iface, hint_recent)) = PROFILE_RUNTIME.lock().map(|g| {
        let recent = g
            .mwan3_event_at
            .is_some_and(|t| t.elapsed() <= Duration::from_secs(300));
        (
            g.mwan3_event_action.clone(),
            g.mwan3_event_iface.clone(),
            recent,
        )
    }) && hint_recent
        && !hint_iface.is_empty()
    {
        let on_bak = if hint_iface.eq_ignore_ascii_case(primary_cfg) {
            hint_action == "disconnected" || hint_action == "ifdown"
        } else {
            hint_action == "connected" || hint_action == "ifup"
        };
        (hint_iface, on_bak, "mwan3_event".to_string())
    } else {
        (
            route_dev.clone(),
            false,
            if route_dev.is_empty() {
                "default".to_string()
            } else {
                "route".to_string()
            },
        )
    };

    ActiveUplinkContext {
        active_iface,
        active_device: route_dev,
        wan_failover_active: wf_side,
        is_on_backup,
        source,
        mwan3,
        whitelist_probe_active_ids: active_whitelist_probe_ids(),
    }
}

pub fn active_whitelist_probe_ids() -> Vec<String> {
    PROFILE_RUNTIME
        .lock()
        .map(|g| {
            g.whitelist_probes
                .iter()
                .filter(|(_, st)| st.active)
                .map(|(id, _)| id.clone())
                .collect()
        })
        .unwrap_or_default()
}

pub fn snapshot_whitelist_probe_states() -> HashMap<String, WhitelistProbeProfileState> {
    PROFILE_RUNTIME
        .lock()
        .map(|g| g.whitelist_probes.clone())
        .unwrap_or_default()
}

/// Parse a user-provided control target (`ip:port`, `[ipv6]:port`, `host:port`,
/// `https://host/path`, `http://host/path`, or bare host/IP) into `host:port` for direct TCP probe.
pub fn normalize_probe_target_host_port(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (default_port, rest) = if let Some(after) = trimmed.strip_prefix("https://") {
        (443u16, after)
    } else if let Some(after) = trimmed.strip_prefix("http://") {
        (80u16, after)
    } else {
        (443u16, trimmed)
    };
    let authority = rest.split(['/', '?', '#']).next()?.trim();
    if authority.is_empty() {
        return None;
    }
    if authority.parse::<std::net::SocketAddr>().is_ok() {
        return Some(authority.to_string());
    }
    if let Ok(ip) = authority.parse::<std::net::IpAddr>() {
        return Some(match ip {
            std::net::IpAddr::V4(v4) => format!("{v4}:{default_port}"),
            std::net::IpAddr::V6(v6) => format!("[{v6}]:{default_port}"),
        });
    }
    if authority.starts_with('[') {
        if authority.contains("]:") {
            return Some(authority.to_string());
        }
        if authority.ends_with(']') {
            return Some(format!("{authority}:{default_port}"));
        }
        return None;
    }
    if let Some((host, port_str)) = authority.rsplit_once(':')
        && !host.is_empty()
        && port_str.parse::<u16>().is_ok()
    {
        return Some(format!("{host}:{port_str}"));
    }
    Some(format!("{authority}:{default_port}"))
}

/// Pure state transition for single-WAN whitelist detection (#849).
///
/// - If baseline targets fail (`!baseline_ok`), WAN itself looks down -> uncertain state,
///   never auto-activates whitelist mode.
/// - If baseline responds and ALL independent restricted targets fail -> increment activation
///   streak; activate once `activate_threshold` consecutive checks confirm (and tunnel is OK
///   when `check_tunnel` is enabled).
/// - If baseline responds and at least one restricted target responds -> normal access;
///   increment recovery streak and return to primary profile after `recover_threshold` checks.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_whitelist_probe_step(
    state: &mut WhitelistProbeProfileState,
    baseline_ok: bool,
    restricted_ok_count: usize,
    restricted_total: usize,
    tunnel_ok: Option<bool>,
    activate_threshold: u32,
    recover_threshold: u32,
    check_tunnel: bool,
    now: i64,
) -> bool {
    let act_req = activate_threshold.max(1);
    let rec_req = recover_threshold.max(1);
    let prev_active = state.active;
    state.baseline_ok = Some(baseline_ok);
    state.restricted_ok_count = restricted_ok_count;
    state.restricted_total = restricted_total;
    state.tunnel_ok = tunnel_ok;
    state.checked_at = now;

    if !baseline_ok || restricted_total == 0 {
        state.activate_streak = 0;
        state.recover_streak = 0;
        state.status = "wan_down_uncertain".to_string();
        return false;
    }

    if restricted_ok_count == 0 {
        state.recover_streak = 0;
        state.activate_streak = state.activate_streak.saturating_add(1);
        if !state.active {
            if state.activate_streak >= act_req {
                if !check_tunnel || tunnel_ok == Some(true) {
                    state.active = true;
                    state.status = "active".to_string();
                } else {
                    state.status = "tunnel_unavailable".to_string();
                }
            } else {
                state.status = "suspect".to_string();
            }
        } else {
            state.status = "active".to_string();
        }
    } else {
        state.activate_streak = 0;
        state.recover_streak = state.recover_streak.saturating_add(1);
        if state.active {
            if state.recover_streak >= rec_req {
                state.active = false;
                state.status = "normal".to_string();
            } else {
                state.status = "recovering".to_string();
            }
        } else {
            state.status = "normal".to_string();
        }
    }

    state.active != prev_active
}

async fn probe_single_direct_target(target: String, timeout: Duration) -> bool {
    let Some(host_port) = normalize_probe_target_host_port(&target) else {
        return false;
    };
    matches!(
        tokio::time::timeout(
            timeout,
            crate::net_stack::connect_tcp_bypass_host(&host_port)
        )
        .await,
        Ok(Ok(_))
    )
}

async fn probe_direct_target_group(targets: &[String], timeout: Duration) -> (usize, usize) {
    let normalized: Vec<String> = targets
        .iter()
        .filter_map(|t| normalize_probe_target_host_port(t))
        .take(8)
        .collect();
    let total = normalized.len();
    if total == 0 {
        return (0, 0);
    }
    let mut set = tokio::task::JoinSet::new();
    for t in normalized {
        set.spawn(probe_single_direct_target(t, timeout));
    }
    let mut ok_count = 0usize;
    while let Some(res) = set.join_next().await {
        if matches!(res, Ok(true)) {
            ok_count += 1;
        }
    }
    (ok_count, total)
}

async fn probe_profile_tunnel_health(
    core: &CoreManager,
    store: &RouterStoreData,
    prof: &RoutingProfile,
    timeout: Duration,
) -> bool {
    let core_running = { core.state.live.read().await.core_running };
    if !core_running {
        return false;
    }
    let target_sec_id = if !prof.default_tunnel_section.trim().is_empty() {
        prof.default_tunnel_section.trim().to_string()
    } else {
        store
            .sections
            .iter()
            .find(|s| {
                s.enabled
                    && !matches!(
                        s.action.trim().to_ascii_lowercase().as_str(),
                        "direct" | "bypass" | "hosts" | "block" | "reject" | "dns"
                    )
            })
            .map(|s| s.id.clone())
            .unwrap_or_default()
    };
    if target_sec_id.is_empty() {
        return false;
    }
    let candidates = [
        format!("sel-{target_sec_id}"),
        format!("{target_sec_id}-out"),
        target_sec_id,
    ];
    let timeout_ms = timeout.as_millis().clamp(1000, 10_000);
    for tag in candidates {
        let encoded = crate::store::url_encode_component(&tag);
        let path = format!(
            "/proxies/{encoded}/delay?url=https%3A%2F%2Fwww.gstatic.com%2Fgenerate_204&timeout={timeout_ms}"
        );
        if let Ok(val) = core.clash_request("GET", &path, None).await
            && val
                .get("delay")
                .and_then(Value::as_u64)
                .is_some_and(|d| d > 0)
        {
            return true;
        }
    }
    false
}

async fn run_whitelist_probes_if_due(
    core: &CoreManager,
    store: &RouterStoreData,
    now: i64,
    force: bool,
) {
    if store
        .settings
        .routing_profile_mode
        .eq_ignore_ascii_case("manual")
    {
        return;
    }
    let profiles = normalize_routing_profiles(store.settings.routing_profiles.clone());
    let probe_profiles: Vec<RoutingProfile> = profiles
        .into_iter()
        .filter(|p| p.enabled && p.trigger_mode == "whitelist_probe")
        .collect();

    if let Ok(mut g) = PROFILE_RUNTIME.lock() {
        let valid_ids: HashSet<String> = probe_profiles.iter().map(|p| p.id.clone()).collect();
        g.whitelist_probes.retain(|id, _| valid_ids.contains(id));
    }

    for prof in probe_profiles {
        let prev = PROFILE_RUNTIME
            .lock()
            .ok()
            .and_then(|g| g.whitelist_probes.get(&prof.id).cloned())
            .unwrap_or_default();
        if !force
            && prev.checked_at > 0
            && now.saturating_sub(prev.checked_at) < i64::from(prof.probe_interval_secs)
        {
            continue;
        }
        let timeout = Duration::from_millis(u64::from(prof.probe_timeout_ms));
        let ((base_ok_cnt, base_tot), (rest_ok_cnt, rest_tot)) = tokio::join!(
            probe_direct_target_group(&prof.probe_baseline_targets, timeout),
            probe_direct_target_group(&prof.probe_restricted_targets, timeout),
        );
        let baseline_ok = base_tot > 0 && base_ok_cnt > 0;
        let would_activate = !prev.active
            && baseline_ok
            && rest_tot > 0
            && rest_ok_cnt == 0
            && prev.activate_streak.saturating_add(1) >= prof.probe_activate_count.max(1);
        let tunnel_ok = if prof.probe_check_tunnel && would_activate {
            Some(probe_profile_tunnel_health(core, store, &prof, timeout).await)
        } else {
            prev.tunnel_ok
        };
        let mut next = prev;
        evaluate_whitelist_probe_step(
            &mut next,
            baseline_ok,
            rest_ok_cnt,
            rest_tot,
            tunnel_ok,
            prof.probe_activate_count,
            prof.probe_recover_count,
            prof.probe_check_tunnel,
            now,
        );
        if let Ok(mut g) = PROFILE_RUNTIME.lock() {
            g.whitelist_probes.insert(prof.id.clone(), next);
        }
    }
}

/// Pure profile resolver from current settings + active uplink context.
/// Returns `(target_slug, human_reason)`.
pub fn select_auto_profile(
    settings: &GlobalSettings,
    ctx: &ActiveUplinkContext,
) -> (String, String) {
    let profiles = normalize_routing_profiles(settings.routing_profiles.clone());
    if settings.routing_profile_mode.eq_ignore_ascii_case("manual") {
        let active = normalize_profile_slug(&settings.active_routing_profile)
            .filter(|slug| {
                *slug == "rule"
                    || profiles
                        .iter()
                        .any(|p| p.enabled && p.id.eq_ignore_ascii_case(slug))
            })
            .unwrap_or_else(|| "rule".to_string());
        return (active, "manual".to_string());
    }

    let mut enabled: Vec<&RoutingProfile> = profiles.iter().filter(|p| p.enabled).collect();
    enabled.sort_by(|a, b| b.priority.cmp(&a.priority).then_with(|| a.id.cmp(&b.id)));

    for prof in enabled {
        match prof.trigger_mode.as_str() {
            "wan_backup" => {
                if ctx.is_on_backup {
                    let via = if !ctx.active_iface.is_empty() {
                        format!("{}: {}", ctx.source, ctx.active_iface)
                    } else {
                        format!("{}: backup", ctx.source)
                    };
                    return (prof.id.clone(), via);
                }
            }
            "wan_primary" => {
                if !ctx.is_on_backup {
                    let via = if !ctx.active_iface.is_empty() {
                        format!("{}: {}", ctx.source, ctx.active_iface)
                    } else {
                        format!("{}: primary", ctx.source)
                    };
                    return (prof.id.clone(), via);
                }
            }
            "wan_iface" => {
                let matched = prof.trigger_ifaces.iter().find(|cand| {
                    (!ctx.active_iface.is_empty() && cand.eq_ignore_ascii_case(&ctx.active_iface))
                        || (!ctx.active_device.is_empty()
                            && cand.eq_ignore_ascii_case(&ctx.active_device))
                });
                if let Some(iface) = matched {
                    return (prof.id.clone(), format!("{}: {}", ctx.source, iface));
                }
            }
            "whitelist_probe"
                if ctx
                    .whitelist_probe_active_ids
                    .iter()
                    .any(|id| id.eq_ignore_ascii_case(&prof.id)) =>
            {
                return (prof.id.clone(), format!("whitelist_probe: {}", prof.id));
            }
            _ => {}
        }
    }

    (
        "rule".to_string(),
        if !ctx.active_iface.is_empty() {
            format!("{}: {}", ctx.source, ctx.active_iface)
        } else {
            "default".to_string()
        },
    )
}

fn effective_slug_for_store(slug: &str) -> String {
    normalize_profile_slug(slug).unwrap_or_else(|| "rule".to_string())
}

fn find_kick_mode_for_slug(settings: &GlobalSettings, slug: &str) -> String {
    if slug == "rule" {
        return "affected".to_string();
    }
    settings
        .routing_profiles
        .iter()
        .find(|p| p.id.eq_ignore_ascii_case(slug))
        .map(|p| {
            let m = p.kick_connections.trim().to_ascii_lowercase();
            if m == "all" || m == "none" {
                m
            } else {
                "affected".to_string()
            }
        })
        .unwrap_or_else(|| "affected".to_string())
}

fn collect_affected_outbound_tags(store: &RouterStoreData) -> HashSet<String> {
    let mut tags = HashSet::new();
    for sec in &store.sections {
        if !sec.enabled {
            continue;
        }
        if !sec.mode_overrides.is_empty() || !sec.clash_modes.is_empty() {
            tags.insert(format!("sel-{}", sec.id));
            tags.insert(format!("{}-out", sec.id));
            tags.insert(sec.id.clone());
            for ov in &sec.mode_overrides {
                if !ov.target_section_id.trim().is_empty() {
                    let target = ov.target_section_id.trim();
                    tags.insert(format!("sel-{target}"));
                    tags.insert(format!("{target}-out"));
                    tags.insert(target.to_string());
                }
                if !ov.target_outbound.trim().is_empty() {
                    tags.insert(ov.target_outbound.trim().to_string());
                }
            }
        }
    }
    tags
}

async fn kick_stale_connections(
    core: &CoreManager,
    kick_mode: &str,
    affected_tags: &HashSet<String>,
) {
    if kick_mode == "none" {
        return;
    }
    let core_running = { core.state.live.read().await.core_running };
    if !core_running {
        return;
    }
    if kick_mode == "all" {
        let _ = core.clash_request("DELETE", "/connections", None).await;
        return;
    }

    let Ok(conns_val) = core.clash_request("GET", "/connections", None).await else {
        return;
    };
    let Some(arr) = conns_val.get("connections").and_then(Value::as_array) else {
        return;
    };
    let mut closed = 0usize;
    for conn in arr {
        if closed >= 256 {
            break;
        }
        let Some(id) = conn.get("id").and_then(Value::as_str) else {
            continue;
        };
        let chains_match = conn
            .get("chains")
            .and_then(Value::as_array)
            .is_some_and(|chains| {
                chains.iter().filter_map(Value::as_str).any(|c| {
                    affected_tags.contains(c) || affected_tags.iter().any(|t| c.starts_with(t))
                })
            });
        if chains_match || affected_tags.is_empty() {
            let path = format!("/connections/{}", crate::store::url_encode_component(id));
            let _ = core.clash_request("DELETE", &path, None).await;
            closed += 1;
        }
    }
}

pub async fn apply_routing_profile(
    core: &CoreManager,
    target_slug: &str,
    mode_override: Option<&str>,
    reason: &str,
    manual_trigger: bool,
) -> anyhow::Result<Value> {
    let target = effective_slug_for_store(target_slug);
    let now_inst = Instant::now();

    let (
        prev_active,
        prev_strategy,
        prev_default_sec,
        next_strategy,
        next_default_sec,
        kick_mode,
        affected_tags,
        changed,
        mode_changed,
    ) = {
        let mut d = core.state.data.write().await;
        let prev_active = effective_slug_for_store(&d.settings.active_routing_profile);
        let prev_mode = d.settings.routing_profile_mode.clone();
        let prev_strategy = effective_routing_strategy(&d);
        let prev_default_sec = effective_default_tunnel_section(&d);

        if let Some(m) = mode_override {
            d.settings.routing_profile_mode = if m.eq_ignore_ascii_case("manual") {
                "manual".to_string()
            } else {
                "auto".to_string()
            };
        }
        d.settings.active_routing_profile = if target == "rule" {
            String::new()
        } else {
            target.clone()
        };
        d.settings.clash_mode = target.clone();

        let next_strategy = effective_routing_strategy(&d);
        let next_default_sec = effective_default_tunnel_section(&d);
        let kick_mode = if prev_strategy != next_strategy || prev_default_sec != next_default_sec {
            "all".to_string()
        } else {
            find_kick_mode_for_slug(&d.settings, &target)
        };
        let affected_tags = collect_affected_outbound_tags(&d);
        let changed = prev_active != target;
        let mode_changed = prev_mode != d.settings.routing_profile_mode;
        (
            prev_active,
            prev_strategy,
            prev_default_sec,
            next_strategy,
            next_default_sec,
            kick_mode,
            affected_tags,
            changed,
            mode_changed,
        )
    };

    let needs_deep_reload = prev_strategy != next_strategy || prev_default_sec != next_default_sec;

    if !manual_trigger
        && changed
        && let Ok(g) = PROFILE_RUNTIME.lock()
    {
        if needs_deep_reload {
            if g.last_auto_level_b_at
                .is_some_and(|t| now_inst.duration_since(t) < Duration::from_secs(15))
            {
                return Ok(json!({
                    "ok": true,
                    "skipped": "cooldown_level_b",
                    "active_profile": prev_active
                }));
            }
        } else if g
            .last_auto_level_a_at
            .is_some_and(|t| now_inst.duration_since(t) < Duration::from_secs(5))
        {
            return Ok(json!({
                "ok": true,
                "skipped": "cooldown_level_a",
                "active_profile": prev_active
            }));
        }
    }

    if changed || mode_changed {
        let _ = core.state.save().await;
        let snapshot = core.state.data.read().await.clone();
        ubus_bridge::sync_from_store_to_json_and_cache(&snapshot);
    }

    let tier = if needs_deep_reload {
        core.apply_or_reload().await?;
        let _ = core.set_clash_mode(&target).await;
        "deep_reload"
    } else if changed {
        core.set_clash_mode(&target).await?;
        "instant_mode"
    } else {
        "noop"
    };

    if changed {
        kick_stale_connections(core, &kick_mode, &affected_tags).await;
        let _ = Box::pin(core.sync_network_state("routing_profile")).await;
        if let Ok(mut g) = PROFILE_RUNTIME.lock() {
            g.last_reason = reason.to_string();
            if needs_deep_reload {
                g.last_auto_level_b_at = Some(Instant::now());
            } else {
                g.last_auto_level_a_at = Some(Instant::now());
            }
        }
        let prof_name = {
            let d = core.state.data.read().await;
            if target == "rule" {
                "Основной".to_string()
            } else {
                d.settings
                    .routing_profiles
                    .iter()
                    .find(|p| p.id.eq_ignore_ascii_case(&target))
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| target.clone())
            }
        };
        core.state.live.write().await.push_event(
            "info",
            "routing_profile",
            &format!("Сценарий маршрутизации: {prev_active} -> {prof_name} ({reason})"),
        );
    } else if !reason.trim().is_empty()
        && let Ok(mut g) = PROFILE_RUNTIME.lock()
    {
        g.last_reason = reason.to_string();
    }

    Ok(json!({
        "ok": true,
        "active_profile": target,
        "changed": changed,
        "tier": tier,
        "reason": reason,
    }))
}

pub async fn evaluate_and_apply_auto_profile(
    core: &CoreManager,
    trigger_reason: &str,
    event_action: Option<&str>,
    event_iface: Option<&str>,
) -> Value {
    if let (Some(act), Some(iface)) = (event_action, event_iface) {
        record_mwan3_event_hint(act, iface);
    }
    let store_snap = { core.state.data.read().await.clone() };
    let now = crate::store::unix_now_secs();
    let force_probe = trigger_reason == "manual_probe";
    run_whitelist_probes_if_due(core, &store_snap, now, force_probe).await;
    let settings = &store_snap.settings;
    let ctx = resolve_active_uplink_context(settings);
    let (target_slug, computed_reason) = select_auto_profile(settings, &ctx);
    let active_now = effective_slug_for_store(&settings.active_routing_profile);
    if target_slug == active_now {
        if let Ok(mut g) = PROFILE_RUNTIME.lock() {
            g.last_reason = computed_reason.clone();
        }
        return json!({
            "ok": true,
            "changed": false,
            "active_profile": active_now,
            "reason": computed_reason,
        });
    }
    let full_reason = if trigger_reason.trim().is_empty() {
        computed_reason
    } else if computed_reason == "manual" {
        "manual".to_string()
    } else {
        format!("{trigger_reason}: {computed_reason}")
    };
    match apply_routing_profile(core, &target_slug, None, &full_reason, false).await {
        Ok(res) => res,
        Err(e) => json!({
            "ok": false,
            "error": e.to_string(),
        }),
    }
}

pub async fn build_routing_profiles_overview(core: &CoreManager) -> Value {
    let d = core.state.data.read().await.clone();
    let profiles = normalize_routing_profiles(d.settings.routing_profiles.clone());
    let uplink = resolve_active_uplink_context(&d.settings);
    let active = effective_slug_for_store(&d.settings.active_routing_profile);
    let (_, computed_reason) = select_auto_profile(&d.settings, &uplink);
    let last_reason = get_last_switch_reason();
    let reason = if last_reason.is_empty() {
        computed_reason
    } else {
        last_reason
    };
    let sections: Vec<Value> = d
        .sections
        .iter()
        .filter(|s| {
            s.action != "hosts"
                && s.connection_type != "hosts"
                && s.action != "dns"
                && s.connection_type != "dns"
        })
        .map(|s| {
            json!({
                "id": s.id,
                "label": if s.label.trim().is_empty() { s.id.as_str() } else { s.label.trim() },
                "enabled": s.enabled,
                "action": s.action,
                "connection_type": s.connection_type,
            })
        })
        .collect();
    json!({
        "ok": true,
        "active_profile": active,
        "mode": if d.settings.routing_profile_mode.eq_ignore_ascii_case("manual") { "manual" } else { "auto" },
        "reason": reason,
        "effective_routing_strategy": effective_routing_strategy(&d),
        "profiles": profiles,
        "whitelist_probe_states": snapshot_whitelist_probe_states(),
        "uplink": uplink,
        "mwan3": uplink.mwan3,
        "sections": sections,
    })
}

pub async fn save_routing_profiles_payload(
    core: &CoreManager,
    body: &[u8],
) -> Result<Value, String> {
    let val: Value = serde_json::from_slice(body).map_err(|_| "Некорректный JSON".to_string())?;
    let profiles_val = val.get("profiles").cloned().unwrap_or_else(|| json!([]));
    let parsed_profiles: Vec<RoutingProfile> = serde_json::from_value(profiles_val)
        .map_err(|e| format!("Ошибка в списке сценариев: {e}"))?;
    let clean_profiles = normalize_routing_profiles(parsed_profiles);

    let mode_opt = val.get("mode").and_then(Value::as_str).map(|s| {
        if s.trim().eq_ignore_ascii_case("manual") {
            "manual".to_string()
        } else {
            "auto".to_string()
        }
    });

    {
        let mut d = core.state.data.write().await;
        d.settings.routing_profiles = clean_profiles.clone();
        if let Some(m) = mode_opt {
            d.settings.routing_profile_mode = m;
        }
        let active = effective_slug_for_store(&d.settings.active_routing_profile);
        if active != "rule"
            && !clean_profiles
                .iter()
                .any(|p| p.enabled && p.id.eq_ignore_ascii_case(&active))
        {
            d.settings.active_routing_profile.clear();
            d.settings.clash_mode = "rule".to_string();
        }
    }

    core.state.save().await.map_err(|e| e.to_string())?;
    {
        let snapshot = core.state.data.read().await.clone();
        ubus_bridge::sync_from_store_to_json_and_cache(&snapshot);
    }
    let _ = core.apply_or_reload().await;
    let _ = evaluate_and_apply_auto_profile(core, "save", None, None).await;
    Ok(build_routing_profiles_overview(core).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_patch_mwan3_user_content_roundtrip() {
        let base = "#!/bin/sh\nlogger -t mwan3 \"custom hook\"\n";
        let with_hook = patch_mwan3_user_content(base, true);
        assert!(has_mwan3_hook(&with_hook));
        assert!(with_hook.contains("custom hook"));
        assert!(with_hook.contains("tachyon profile mwan3-event"));

        // Installing twice must stay idempotent.
        let second = patch_mwan3_user_content(&with_hook, true);
        assert_eq!(with_hook, second);

        // Removing must restore user content cleanly.
        let removed = patch_mwan3_user_content(&second, false);
        assert!(!has_mwan3_hook(&removed));
        assert!(removed.contains("custom hook"));
    }

    #[test]
    fn test_parse_mwan3_status_and_metrics() {
        let uci = r#"
config interface 'wan'
    option enabled '1'
config interface 'wanb'
    option enabled '1'
config member 'wan_m1_w1'
    option interface 'wan'
    option metric '1'
config member 'wanb_m2_w1'
    option interface 'wanb'
    option metric '2'
"#;
        let metrics = parse_mwan3_uci_metrics(uci);
        assert_eq!(metrics.get("wan"), Some(&1));
        assert_eq!(metrics.get("wanb"), Some(&2));

        let ubus_json = r#"{
            "interfaces": {
                "wan": { "status": "offline", "enabled": true },
                "wanb": { "status": "online", "enabled": true }
            }
        }"#;
        let (on, off, active) = parse_mwan3_ubus_status(ubus_json, &metrics).unwrap();
        assert_eq!(on, vec!["wanb".to_string()]);
        assert_eq!(off, vec!["wan".to_string()]);
        assert_eq!(active, "wanb");
    }

    #[test]
    fn test_select_auto_profile_priority_and_manual_lock() {
        let mut settings = GlobalSettings {
            routing_profiles: vec![
                RoutingProfile {
                    id: "backup".to_string(),
                    name: "Резерв".to_string(),
                    enabled: true,
                    trigger_mode: "wan_backup".to_string(),
                    priority: 100,
                    ..Default::default()
                },
                RoutingProfile {
                    id: "lte".to_string(),
                    name: "LTE Модем".to_string(),
                    enabled: true,
                    trigger_mode: "wan_iface".to_string(),
                    trigger_ifaces: vec!["wwan0".to_string()],
                    priority: 200,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        let ctx_primary = ActiveUplinkContext {
            active_iface: "wan".to_string(),
            is_on_backup: false,
            source: "mwan3".to_string(),
            ..Default::default()
        };
        assert_eq!(select_auto_profile(&settings, &ctx_primary).0, "rule");

        let ctx_backup = ActiveUplinkContext {
            active_iface: "wanb".to_string(),
            is_on_backup: true,
            source: "mwan3".to_string(),
            ..Default::default()
        };
        assert_eq!(select_auto_profile(&settings, &ctx_backup).0, "backup");

        let ctx_lte = ActiveUplinkContext {
            active_iface: "wwan0".to_string(),
            is_on_backup: true,
            source: "mwan3".to_string(),
            ..Default::default()
        };
        assert_eq!(select_auto_profile(&settings, &ctx_lte).0, "lte");

        // Manual lock suppresses automatic switches.
        settings.routing_profile_mode = "manual".to_string();
        settings.active_routing_profile = "backup".to_string();
        let (slug, reason) = select_auto_profile(&settings, &ctx_primary);
        assert_eq!(slug, "backup");
        assert_eq!(reason, "manual");
    }

    #[test]
    fn test_normalize_probe_target_host_port_formats() {
        assert_eq!(
            normalize_probe_target_host_port("1.1.1.1:443").as_deref(),
            Some("1.1.1.1:443")
        );
        assert_eq!(
            normalize_probe_target_host_port("8.8.8.8").as_deref(),
            Some("8.8.8.8:443")
        );
        assert_eq!(
            normalize_probe_target_host_port("https://vk.com/feed?a=1").as_deref(),
            Some("vk.com:443")
        );
        assert_eq!(
            normalize_probe_target_host_port("http://example.org/test").as_deref(),
            Some("example.org:80")
        );
        assert_eq!(
            normalize_probe_target_host_port("2606:4700:4700::1111").as_deref(),
            Some("[2606:4700:4700::1111]:443")
        );
        assert_eq!(normalize_probe_target_host_port("   "), None);
    }

    #[test]
    fn test_whitelist_probe_hysteresis_wan_down_uncertain_tunnel_gate_and_recovery_issue_849() {
        let mut st = WhitelistProbeProfileState::default();

        // Both groups fail -> WAN down / uncertain; must NOT activate or increment streak.
        assert!(!evaluate_whitelist_probe_step(
            &mut st, false, 0, 3, None, 3, 2, true, 10
        ));
        assert!(!st.active);
        assert_eq!(st.status, "wan_down_uncertain");
        assert_eq!(st.activate_streak, 0);

        // Baseline OK, all 3 restricted fail -> streak 1, 2 (suspect), 3 with dead tunnel -> blocked.
        assert!(!evaluate_whitelist_probe_step(
            &mut st, true, 0, 3, None, 3, 2, true, 40
        ));
        assert_eq!(st.status, "suspect");
        assert_eq!(st.activate_streak, 1);

        assert!(!evaluate_whitelist_probe_step(
            &mut st, true, 0, 3, None, 3, 2, true, 70
        ));
        assert_eq!(st.status, "suspect");
        assert_eq!(st.activate_streak, 2);

        // 3rd consecutive detection, but tunnel check failed -> do NOT activate.
        assert!(!evaluate_whitelist_probe_step(
            &mut st,
            true,
            0,
            3,
            Some(false),
            3,
            2,
            true,
            100
        ));
        assert!(!st.active);
        assert_eq!(st.status, "tunnel_unavailable");

        // Next check with healthy tunnel -> activates!
        assert!(evaluate_whitelist_probe_step(
            &mut st,
            true,
            0,
            3,
            Some(true),
            3,
            2,
            true,
            130
        ));
        assert!(st.active);
        assert_eq!(st.status, "active");

        // Single normal check -> recovering (needs recover_threshold = 2).
        assert!(!evaluate_whitelist_probe_step(
            &mut st, true, 2, 3, None, 3, 2, true, 160
        ));
        assert!(st.active);
        assert_eq!(st.status, "recovering");
        assert_eq!(st.recover_streak, 1);

        // Second consecutive normal check -> returns to normal!
        assert!(evaluate_whitelist_probe_step(
            &mut st, true, 3, 3, None, 3, 2, true, 190
        ));
        assert!(!st.active);
        assert_eq!(st.status, "normal");

        // Verify select_auto_profile routes to whitelist_probe when active and back to rule otherwise.
        let settings = GlobalSettings {
            routing_profiles: vec![RoutingProfile {
                id: "whitelist".to_string(),
                name: "Белые списки".to_string(),
                enabled: true,
                trigger_mode: "whitelist_probe".to_string(),
                routing_strategy_override: "full_tunnel".to_string(),
                priority: 200,
                ..Default::default()
            }],
            ..Default::default()
        };
        let ctx_normal = ActiveUplinkContext {
            active_iface: "usb0".to_string(),
            source: "route".to_string(),
            whitelist_probe_active_ids: Vec::new(),
            ..Default::default()
        };
        assert_eq!(select_auto_profile(&settings, &ctx_normal).0, "rule");

        let ctx_wl = ActiveUplinkContext {
            active_iface: "usb0".to_string(),
            source: "route".to_string(),
            whitelist_probe_active_ids: vec!["whitelist".to_string()],
            ..Default::default()
        };
        let (picked, reason) = select_auto_profile(&settings, &ctx_wl);
        assert_eq!(picked, "whitelist");
        assert_eq!(reason, "whitelist_probe: whitelist");
    }
}
