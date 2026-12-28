//! Runtime bridge for `tachyon` CLI, telemetry/conntrack/log helpers, section-cache snapshots,
//! and OpenWrt LuCI launcher synchronization (`launcher.js`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::{Duration, UNIX_EPOCH};

use serde_json::{Map, Value, json};
use tokio::process::Command;

use crate::config_gen;
use crate::core_mgr::CoreManager;
use crate::crypto_gen;
use crate::diagnostics;
use crate::net_stack;
use crate::store::{AppState, PortableAtomicU64};
use crate::sys_info;
use crate::transaction;

mod conntrack;
mod exit_country;
mod launcher;
mod logs;
mod service_probes;
mod telemetry_tags;
#[cfg(test)]
mod tests;

#[allow(unused_imports)]
use conntrack::*;
#[allow(unused_imports)]
pub(crate) use conntrack::{
    collect_infra_outbound_endpoints, filter_core_connections_array,
    filter_core_connections_for_state, read_filtered_conntrack_for_state,
    read_pure_rust_conntrack_connections_with_infra,
};
#[allow(unused_imports)]
use exit_country::*;
#[allow(unused_imports)]
pub use exit_country::{get_exit_country, parse_cloudflare_trace, parse_ipwhois_json};
#[allow(unused_imports)]
use launcher::*;
#[allow(unused_imports)]
pub use launcher::{ensure_luci_launcher_installed_in, sync_router_luci_launcher};
#[allow(unused_imports)]
use logs::*;
#[allow(unused_imports)]
pub(crate) use logs::{
    core_log_file_path, panel_log_file_path, read_log_tail, read_syslog_tachyon_lines,
};
#[allow(unused_imports)]
use service_probes::*;
#[allow(unused_imports)]
use telemetry_tags::*;
#[allow(unused_imports)]
pub(crate) use telemetry_tags::{
    build_telemetry_tag_display_map, enrich_core_memory_fallback,
    resolve_telemetry_tag_display_name, resolve_telemetry_tags_batch,
};

#[cfg_attr(not(feature = "full"), allow(dead_code))]
static PURE_UCI_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
static JSON_SECTIONS_STORE: OnceLock<RwLock<Map<String, Value>>> = OnceLock::new();
static LAST_UCI_MTIME_NS: PortableAtomicU64 = PortableAtomicU64::new(0);
static LAST_SYNCED_STORE_GEN: PortableAtomicU64 = PortableAtomicU64::new(0);
static DAEMON_MODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static PENDING_CORE_RELOAD: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static PENDING_SUB_REFRESH_IDS: OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
    OnceLock::new();
static JOB_SEQ: PortableAtomicU64 = PortableAtomicU64::new(1);

fn pending_sub_refresh_ids() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    PENDING_SUB_REFRESH_IDS.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
}

fn queue_pending_sub_refresh_ids(ids: &[String]) {
    if ids.is_empty() {
        return;
    }
    if let Ok(mut guard) = pending_sub_refresh_ids().lock() {
        for id in ids {
            guard.insert(id.clone());
        }
    }
}

fn drain_pending_sub_refresh_ids() -> Vec<String> {
    if let Ok(mut guard) = pending_sub_refresh_ids().lock() {
        guard.drain().collect()
    } else {
        Vec::new()
    }
}

fn collect_changed_subscription_ids(
    prev_subs: &std::collections::HashMap<String, crate::store::OutboundSource>,
    candidate: &crate::store::RouterStoreData,
) -> Vec<String> {
    candidate
        .outbound_sources
        .iter()
        .filter(|cur| {
            let is_sub = cur.source_type == "subscription" && !cur.subscription_urls.is_empty();
            let is_amz =
                cur.source_type == "amnezia_premium" && !cur.amnezia_premium_key.trim().is_empty();
            cur.enabled
                && (is_sub || is_amz)
                && prev_subs.get(&cur.id).is_some_and(|prev| {
                    crate::store::subscription_fetch_settings_changed(prev, cur)
                })
        })
        .map(|cur| cur.id.clone())
        .collect()
}

fn collect_subscription_refresh_ids(
    store: &crate::store::RouterStoreData,
    extra_ids: Vec<String>,
) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for src in &store.outbound_sources {
        let is_empty_due = src.enabled
            && ((src.source_type == "subscription" && !src.subscription_urls.is_empty())
                || (src.source_type == "amnezia_premium"
                    && !src.amnezia_premium_key.trim().is_empty()))
            && src.cached_nodes.is_empty();
        if is_empty_due && seen.insert(src.id.clone()) {
            ids.push(src.id.clone());
        }
    }
    for id in extra_ids {
        let valid = store.outbound_sources.iter().any(|s| {
            s.id == id
                && s.enabled
                && ((s.source_type == "subscription" && !s.subscription_urls.is_empty())
                    || (s.source_type == "amnezia_premium"
                        && !s.amnezia_premium_key.trim().is_empty()))
        });
        if valid && seen.insert(id.clone()) {
            ids.push(id);
        }
    }
    ids
}

pub fn mark_daemon_mode() {
    DAEMON_MODE.store(true, std::sync::atomic::Ordering::Release);
}

pub fn is_daemon_mode() -> bool {
    DAEMON_MODE.load(std::sync::atomic::Ordering::Acquire)
}

fn next_job_seq() -> u64 {
    JOB_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

fn sanitize_job_slug(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "main".to_string()
    } else {
        cleaned
    }
}
fn file_mtime_ns(path: &Path) -> u64 {
    std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

#[cfg_attr(not(feature = "full"), allow(dead_code))]
fn uci_mutex() -> &'static tokio::sync::Mutex<()> {
    PURE_UCI_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

#[cfg(test)]
pub(crate) fn test_uci_snapshot_lock() -> &'static Arc<tokio::sync::Mutex<()>> {
    static TEST_UCI_SNAPSHOT_LOCK: OnceLock<Arc<tokio::sync::Mutex<()>>> = OnceLock::new();
    TEST_UCI_SNAPSHOT_LOCK.get_or_init(|| Arc::new(tokio::sync::Mutex::new(())))
}

fn next_section_index(store: &Map<String, Value>) -> usize {
    store
        .values()
        .filter_map(|v| v.get(".index").and_then(Value::as_u64))
        .map(|i| (i as usize).saturating_add(1))
        .max()
        .unwrap_or(0)
}

pub fn normalize_entware_dns_mode(raw: &str) -> &'static str {
    if raw.trim().eq_ignore_ascii_case("override") {
        "override"
    } else {
        "redirect"
    }
}

fn json_sections_path() -> PathBuf {
    if let Ok(env_dir) = std::env::var("TACHYON_DATA_DIR") {
        let trimmed = env_dir.trim();
        if !trimmed.is_empty() {
            return Path::new(trimmed).join("config_sections.json");
        }
    }
    crate::platform::paths()
        .data_dir
        .join("config_sections.json")
}

fn is_yaml_store_active() -> bool {
    json_sections_path()
        .with_file_name("tachyon.yaml")
        .is_file()
}

fn json_sections_store() -> &'static RwLock<Map<String, Value>> {
    let is_entware = crate::platform::is_entware();
    let lock = JSON_SECTIONS_STORE.get_or_init(|| {
        let path = json_sections_path();
        let legacy_path = Path::new("/etc/config/tachyon");
        let backup_path = Path::new(crate::store::LEGACY_UCI_BACKUP_PATH);
        if !is_entware && legacy_path.exists() {
            LAST_UCI_MTIME_NS.store(
                file_mtime_ns(legacy_path),
                std::sync::atomic::Ordering::Relaxed,
            );
        }
        if let Ok(raw) = std::fs::read_to_string(&path)
            && let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw)
            && !map.is_empty()
        {
            return RwLock::new(map);
        }
        let uci_raw = if is_entware {
            None
        } else {
            match std::fs::read_to_string(legacy_path) {
                Ok(s) if !s.trim().is_empty() => Some(s),
                _ => match std::fs::read_to_string(backup_path) {
                    Ok(s) if !s.trim().is_empty() => Some(s),
                    _ => None,
                },
            }
        };
        let initial_map = if let Some(raw) = uci_raw {
            crate::store::parse_uci_text_to_json_sections(&raw)
        } else {
            let mut m = Map::new();
            m.insert(
                "settings".to_string(),
                json!({
                    ".anonymous": false,
                    ".type": "settings",
                    ".name": "settings",
                    ".index": 0,
                    "proxy_mode": "tproxy",
                    "dns_type": "doh",
                    "entware_dns_mode": "redirect",
                    "entware_dns_port": "1053"
                }),
            );
            m
        };
        if !is_yaml_store_active() {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = crypto_gen::write_json_if_changed(&path, &Value::Object(initial_map.clone()));
        }
        RwLock::new(initial_map)
    });
    if !is_entware && !is_yaml_store_active() {
        let legacy_path = Path::new("/etc/config/tachyon");
        if legacy_path.exists() {
            let cur_mtime = file_mtime_ns(legacy_path);
            let prev_mtime = LAST_UCI_MTIME_NS.load(std::sync::atomic::Ordering::Relaxed);
            if cur_mtime > 0
                && cur_mtime != prev_mtime
                && let Ok(raw) = std::fs::read_to_string(legacy_path)
            {
                let parsed = crate::store::parse_uci_text_to_json_sections(&raw);
                if !parsed.is_empty()
                    && let Ok(mut guard) = lock.write()
                {
                    *guard = parsed.clone();
                    LAST_UCI_MTIME_NS.store(cur_mtime, std::sync::atomic::Ordering::Relaxed);
                    if !is_yaml_store_active() {
                        let path = json_sections_path();
                        let _ = crypto_gen::write_json_if_changed(&path, &Value::Object(parsed));
                    }
                }
            }
        }
    }
    lock
}

fn persist_json_sections(map: &Map<String, Value>) {
    sync_legacy_uci_mirror_if_exists(map);
    if is_yaml_store_active() {
        return;
    }
    let path = json_sections_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = crypto_gen::write_json_if_changed(&path, &Value::Object(map.clone()));
}

fn sync_legacy_uci_mirror_if_exists(map: &Map<String, Value>) {
    if cfg!(target_os = "linux")
        && !crate::platform::is_entware()
        && Path::new("/etc/config").exists()
    {
        let legacy_path = Path::new("/etc/config/tachyon");
        if is_yaml_store_active() && !legacy_path.exists() {
            return;
        }
        let uci_text = serialize_json_sections_to_uci(map);
        let _ = crypto_gen::write_file_if_changed(legacy_path, uci_text.as_bytes());
        LAST_UCI_MTIME_NS.store(
            file_mtime_ns(legacy_path),
            std::sync::atomic::Ordering::Relaxed,
        );
    }
}

pub fn get_json_sections_snapshot() -> Map<String, Value> {
    json_sections_store()
        .read()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub fn set_json_sections_snapshot(map: Map<String, Value>) {
    if let Ok(mut store) = json_sections_store().write() {
        *store = map;
        persist_json_sections(&store);
    }
}

#[cfg(feature = "tg-bot")]
fn apply_telegram_config_to_sections_map(
    store: &mut Map<String, Value>,
    tg: &crate::store::TgBotConfig,
) -> bool {
    let next_idx = next_section_index(store);
    let existed = store.contains_key("telegram");
    let entry = store.entry("telegram".to_string()).or_insert_with(|| {
        json!({
            ".anonymous": false,
            ".type": "telegram",
            ".name": "telegram",
            ".index": next_idx
        })
    });
    let Some(sec) = entry.as_object_mut() else {
        return false;
    };
    let mut changed = !existed;
    if sec.get(".type").and_then(Value::as_str) != Some("telegram") {
        sec.insert(".type".to_string(), json!("telegram"));
        changed = true;
    }
    if sec.get(".name").and_then(Value::as_str) != Some("telegram") {
        sec.insert(".name".to_string(), json!("telegram"));
        changed = true;
    }
    if sec.get(".anonymous").and_then(Value::as_bool) != Some(false) {
        sec.insert(".anonymous".to_string(), json!(false));
        changed = true;
    }

    let admins_csv = tg
        .admin_ids
        .iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let b = |v: bool| if v { "1" } else { "0" };
    let poll_str = tg.poll_interval.to_string();
    let report_hour_str = tg.daily_report_hour.min(23).to_string();
    let cooldown_str = tg.alert_cooldown_secs.to_string();
    let pairs: [(&str, &str); 33] = [
        ("enabled", b(tg.enabled)),
        ("bot_token", tg.bot_token.as_str()),
        ("admin_ids", admins_csv.as_str()),
        ("router_name", tg.router_name.as_str()),
        ("poll_interval", poll_str.as_str()),
        ("bot_proxy_section", tg.bot_proxy_section.as_str()),
        ("bot_direct_fallback", b(tg.bot_direct_fallback)),
        ("fallback_socks", tg.fallback_socks.as_str()),
        ("daily_report_enabled", b(tg.daily_report_enabled)),
        ("daily_report_hour", report_hour_str.as_str()),
        ("alert_cooldown_secs", cooldown_str.as_str()),
        (
            "quiet_hours_critical_bypass",
            b(tg.quiet_hours_critical_bypass),
        ),
        ("language", tg.language.as_str()),
        ("marker_style", tg.marker_style.as_str()),
        ("notify_crash", b(tg.notify_crash)),
        ("notify_restart", b(tg.notify_restart)),
        ("notify_server_switch", b(tg.notify_server_switch)),
        ("notify_subscription", b(tg.notify_subscription)),
        ("notify_dns_leak", b(tg.notify_dns_leak)),
        ("notify_cert", b(tg.notify_cert)),
        ("notify_auto_update", b(tg.notify_auto_update)),
        ("notify_honeypot", b(tg.notify_honeypot)),
        ("notify_parental", b(tg.notify_parental)),
        ("notify_smart_detect", b(tg.notify_smart_detect)),
        ("notify_failover", b(tg.notify_failover)),
        ("notify_wan", b(tg.notify_wan)),
        ("notify_update_available", b(tg.notify_update_available)),
        ("notify_route_alert", b(tg.notify_route_alert)),
        ("notify_fleet", b(tg.notify_fleet)),
        ("quiet_hours_enabled", b(tg.quiet_hours_enabled)),
        ("quiet_hours_start", tg.quiet_hours_start.as_str()),
        ("quiet_hours_end", tg.quiet_hours_end.as_str()),
        ("webhook_secret", tg.webhook_secret.as_str()),
    ];
    for (k, v) in pairs {
        let new_val = Value::String(v.to_string());
        if sec.get(k) != Some(&new_val) {
            sec.insert(k.to_string(), new_val);
            changed = true;
        }
    }
    for legacy_k in ["allowed_chat_ids", "admin_id", "polling_interval"] {
        if sec.remove(legacy_k).is_some() {
            changed = true;
        }
    }
    changed
}

/// Synchronize `TgBotConfig` back into `json_sections_store()["telegram"]` without unnecessary flash writes.
#[cfg(feature = "tg-bot")]
pub fn sync_telegram_section_to_json(tg: &crate::store::TgBotConfig) {
    if let Ok(mut store) = json_sections_store().write()
        && apply_telegram_config_to_sections_map(&mut store, tg)
    {
        persist_json_sections(&store);
    }
}

#[cfg(feature = "smart-detect")]
fn apply_user_domains_to_json_obj(
    obj: &mut serde_json::Map<String, Value>,
    domains: &[String],
) -> bool {
    if domains.is_empty() {
        obj.remove("user_domains").is_some()
    } else {
        let dom_val = Value::Array(domains.iter().cloned().map(Value::String).collect());
        if obj.get("user_domains") != Some(&dom_val) {
            obj.insert("user_domains".to_string(), dom_val);
            true
        } else {
            false
        }
    }
}

/// Synchronize a section's (and optionally its linked condition's) `user_domains` back into `config_sections.json`.
#[cfg(feature = "smart-detect")]
pub fn sync_section_user_domains_to_json(
    section_id: &str,
    domains: &[String],
    linked_condition_id: Option<&str>,
    cond_domains: Option<&[String]>,
) {
    if let Ok(mut store) = json_sections_store().write() {
        let mut changed = false;
        if let Some(sec_obj) = store.get_mut(section_id).and_then(Value::as_object_mut) {
            changed |= apply_user_domains_to_json_obj(sec_obj, domains);
        }
        if let (Some(cid), Some(cdoms)) = (linked_condition_id, cond_domains)
            && let Some(cond_obj) = store.get_mut(cid).and_then(Value::as_object_mut)
        {
            changed |= apply_user_domains_to_json_obj(cond_obj, cdoms);
        }
        if changed {
            persist_json_sections(&store);
        }
    }
}

/// Synchronize `settings.smart_detect_exclude` back into `config_sections.json`.
#[cfg(feature = "smart-detect")]
pub fn sync_smart_detect_exclude_to_json(excludes: &[String]) {
    if let Ok(mut store) = json_sections_store().write()
        && let Some(set_obj) = store.get_mut("settings").and_then(Value::as_object_mut)
    {
        let val = Value::Array(excludes.iter().cloned().map(Value::String).collect());
        if set_obj.get("smart_detect_exclude") != Some(&val) {
            set_obj.insert("smart_detect_exclude".to_string(), val);
            persist_json_sections(&store);
        }
    }
}

fn serialize_json_sections_to_uci(map: &Map<String, Value>) -> String {
    let mut ordered: Vec<(usize, &String, &Value)> = map
        .iter()
        .map(|(k, v)| {
            let idx = v
                .get(".index")
                .and_then(Value::as_u64)
                .map(|n| n as usize)
                .unwrap_or(usize::MAX);
            (idx, k, v)
        })
        .collect();
    ordered.sort_by_key(|(idx, _, _)| *idx);

    let esc = |s: &str| s.replace('\'', "'\\''");
    let mut out = String::with_capacity(4096);
    for (_, sec_key, sec_val) in ordered {
        let Some(obj) = sec_val.as_object() else {
            continue;
        };
        let stype = obj
            .get(".type")
            .and_then(Value::as_str)
            .unwrap_or(sec_key.as_str());
        let anon = obj
            .get(".anonymous")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if anon {
            out.push_str(&format!("config {stype}\n"));
        } else {
            out.push_str(&format!("config {stype} '{}'\n", esc(sec_key)));
        }
        for (k, v) in obj {
            if k.starts_with('.') {
                continue;
            }
            match v {
                Value::String(s) => {
                    out.push_str(&format!("\toption {k} '{}'\n", esc(s)));
                }
                Value::Number(n) => {
                    out.push_str(&format!("\toption {k} '{n}'\n"));
                }
                Value::Bool(b) => {
                    out.push_str(&format!("\toption {k} '{}'\n", if *b { "1" } else { "0" }));
                }
                Value::Array(arr) => {
                    for item in arr {
                        let s = item
                            .as_str()
                            .map(String::from)
                            .unwrap_or_else(|| item.to_string());
                        out.push_str(&format!("\tlist {k} '{}'\n", esc(&s)));
                    }
                }
                _ => {}
            }
        }
        out.push('\n');
    }
    out
}

/// Tachyon SVG favicon matching the topbar mark (blue ring + lightning bolt).
pub const TACHYON_FAVICON_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#0a84ff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><path d="m8 12 4-8 1 6h3l-4 8-1-6z"/></svg>"##;

fn virtual_sub_cache_dir() -> std::path::PathBuf {
    #[cfg(target_os = "linux")]
    {
        Path::new("/tmp/tachyon-core/subscriptions").to_path_buf()
    }
    #[cfg(not(target_os = "linux"))]
    {
        std::env::temp_dir()
            .join("tachyon-core")
            .join("subscriptions")
    }
}

pub(crate) fn is_safe_abs_path(p: &str) -> bool {
    p.starts_with('/')
        && !p.contains('\0')
        && !p.contains("//")
        && !p.split('/').any(|seg| seg == ".." || seg == ".")
}

fn path_starts_with_dir(p: &str, dir: &Path) -> bool {
    let base = dir.to_string_lossy();
    let trimmed = base.trim_end_matches('/');
    !trimmed.is_empty()
        && p.strip_prefix(trimmed)
            .is_some_and(|rest| rest.starts_with('/'))
}

pub(crate) fn is_allowed_bridge_read_path(p: &str) -> bool {
    if !is_safe_abs_path(p) {
        return false;
    }
    let plat = crate::platform::paths();
    matches!(
        p,
        "/proc/sys/kernel/hostname"
            | "/etc/config/tachyon"
            | "/var/run/tachyon/section-errors.json"
            | "/var/run/tachyon/rule-conflicts.json"
            | "/tmp/tachyon-snapshot-export.json"
            | "/var/run/tachyon/ui-state/snapshot-export.json"
    ) || p.starts_with("/var/run/tachyon/")
        || p.starts_with("/tmp/run/tachyon/")
        || p.starts_with("/tmp/tachyon")
        || p.starts_with("/etc/tachyon/rulesets/")
        || p.starts_with("/etc/tachyon/subscription-cache/")
        || p.starts_with("/etc/tachyon/hosts-lists/")
        || p.starts_with("/etc/tachyon/custom-lists/")
        || p.starts_with("/etc/tachyon/custom/")
        || p.starts_with("/usr/share/tachyon/rulesets/")
        || path_starts_with_dir(p, &plat.runtime_tmpfs_dir)
        || path_starts_with_dir(p, &plat.rulesets_dir)
        || path_starts_with_dir(p, &plat.data_dir.join("subscription-cache"))
        || path_starts_with_dir(p, &plat.data_dir.join("hosts-lists"))
        || path_starts_with_dir(p, &plat.data_dir.join("custom-lists"))
        || path_starts_with_dir(p, &plat.data_dir.join("custom"))
        || path_starts_with_dir(p, &plat.share_dir.join("rulesets"))
}

pub(crate) fn is_configured_local_ruleset_path(
    p: &str,
    store: &crate::store::RouterStoreData,
) -> bool {
    if !is_safe_abs_path(p) {
        return false;
    }
    if matches!(p, "/etc/shadow" | "/etc/passwd" | "/etc/config/tachyon") {
        return false;
    }
    let lower = p.to_ascii_lowercase();
    if lower.ends_with("/tachyon.yaml") || lower.ends_with("/tachyon.json") {
        return false;
    }
    const ALLOWED_EXTS: &[&str] = &[".trs", ".srs", ".json", ".lst", ".txt"];
    if !ALLOWED_EXTS.iter().any(|ext| lower.ends_with(ext)) {
        return false;
    }
    let matches_entry = |raw: &str| {
        let entry = raw.trim();
        if entry == p {
            return true;
        }
        if entry.len() > 4 && entry[entry.len() - 4..].eq_ignore_ascii_case(".srs") {
            let sibling_json = format!("{}.json", &entry[..entry.len() - 4]);
            if sibling_json == p {
                return true;
            }
        }
        false
    };
    store.sections.iter().any(|sec| {
        sec.rule_set_urls.iter().any(|e| matches_entry(e))
            || sec.rule_set_with_subnets.iter().any(|e| matches_entry(e))
            || sec.domain_ip_lists.iter().any(|e| matches_entry(e))
    }) || store.conditions.iter().any(|cond| {
        cond.rule_set.iter().any(|e| matches_entry(e))
            || cond.rule_set_with_subnets.iter().any(|e| matches_entry(e))
            || cond.domain_ip_lists.iter().any(|e| matches_entry(e))
    })
}

fn format_uptime_pretty(secs: u64) -> String {
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3_600;
    let mins = (secs % 3_600) / 60;
    if days > 0 {
        format!("{days}d {hours}h {mins}m")
    } else if hours > 0 {
        format!("{hours}h {mins}m")
    } else {
        format!("{mins}m")
    }
}

type CliExecOutput = (i32, String, String);
type BoxedCliFuture<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

#[inline(never)]
fn try_fast_pure_rust_method_boxed<'a>(
    method: &'a str,
    rest: &'a [String],
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> BoxedCliFuture<'a, Option<CliExecOutput>> {
    Box::pin(try_fast_pure_rust_method(method, rest, state, core))
}

#[inline(never)]
fn execute_pure_rust_tachyon_cli_boxed<'a>(
    method: &'a str,
    rest: &'a [String],
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> BoxedCliFuture<'a, CliExecOutput> {
    Box::pin(execute_pure_rust_tachyon_cli(method, rest, state, core))
}

pub fn cli_help_text() -> &'static str {
    concat!(
        "Tachyon Control Plane CLI\n\n",
        "Usage: tachyon <command> [args...]\n\n",
        "Service & Engine:\n",
        "  daemon | serve               Start control plane daemon and panel server\n",
        "  start | stop                 Start or stop tachyon-core\n",
        "  reload | restart             Reload tachyon.yaml / tachyon.json and apply to core\n",
        "  --overlay <path>             Merge user YAML/JSON overlay over generated core config\n",
        "  engine_status                Show tachyon-core runtime status and digest state\n",
        "  engine_apply | engine_reload Sync store and apply configuration to tachyon-core\n\n",
        "Configuration & Validation:\n",
        "  config_import [path]         Import & validate YAML/JSON store and apply\n",
        "  config_validate              Validate store plan and compiled core config\n",
        "  config_plan                  Print dry-run execution plan\n",
        "  get_keenetic_policies [refresh]  Inspect local policies and access status\n",
        "  keenetic-token [--generate]     Configure RCI in the local terminal\n",
        "  core_reload_plan             Query core zero-downtime reload-plan dry-run\n",
        "  compile_config               Print compiled tachyon-core JSON config\n",
        "  compile_nft                  Print compiled nftables ruleset\n",
        "  rollback                     Roll back to last known_good snapshot\n\n",
        "Diagnostics & Telemetry:\n",
        "  status | diagnose_json       Run doctor diagnostics and output JSON report\n",
        "  explain <host> [client_ip]   Explain routing decision with engine simulation\n",
        "  route_explain <ip> <host>    Trace packet route rule by rule\n",
        "  probe-tls <host[:port]>      Probe TLS/HTTP node or donor via tachyon-core probe-tls\n",
        "  subscription benchmark <id>  Benchmark subscription nodes via tachyon-core\n",
        "  core_metrics                 Print Prometheus metrics from tachyon-core (/metrics)\n",
        "  get_clash_mode / set_clash_mode <slug>  Inspect or switch active clash_mode\n",
        "  get_proxy_link <tag>         Fetch live share URI from core (/proxies/{name}/link)\n",
        "  tailscale_ping <ep> <ip>     Ping Tailscale peer via core (/tailscale/{name}/ping)\n",
        "  dns_block_stats [period]     Show blocked domain/IP stats (1h|24h|7d|all)\n",
        "  dns_block_stats_clear        Clear accumulated blocked domain/IP stats\n",
        "  fuzzer_start <engine> <target>  Start strategy check (e.g. desync youtube_suite)\n",
        "  fuzzer_status | fuzzer_stop  Inspect or stop running strategy check\n",
        "  version | --help             Print version or this help\n"
    )
}

/// Execute `/usr/bin/tachyon <method> [args...]` with sub-millisecond Pure-Rust handlers
/// for all hot paths (`get_ui_state`, `get_system_info`, `get_outbound_metadata`, `clash_api`, etc.).
pub async fn execute_tachyon_cli(
    params: &[String],
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> (i32, String, String) {
    let Some(raw_method) = params.first().map(|s| s.trim()) else {
        return (0, String::new(), String::new());
    };
    if matches!(raw_method, "-h" | "--help" | "help") {
        return (0, cli_help_text().to_string(), String::new());
    }
    let normalized = if raw_method.starts_with('-') {
        raw_method.to_string()
    } else {
        raw_method.replace('-', "_")
    };
    let method = normalized.as_str();
    let rest = &params[1..];

    // 1. Sub-millisecond Pure-Rust handlers for all frequent UI / telemetry / metadata / crypto methods
    if let Some(fast) = try_fast_pure_rust_method_boxed(method, rest, state, core).await {
        return fast;
    }

    // 1b. Thin boxed dispatcher for engine / config / doctor CLI commands (keeps stack < 512 KiB)
    if let Some(eng) = execute_cli_engine_commands_boxed(method, rest, state, core).await {
        return eng;
    }

    // 2. All remaining CLI / RPC methods are handled 100% in pure Rust without ucode
    execute_pure_rust_tachyon_cli_boxed(method, rest, state, core).await
}

const MAX_RULESET_EXTRACT_BYTES: usize = 16 * 1024 * 1024;
const RULESET_EXTRACT_CACHE_DIR: &str = "/tmp/tachyon-core/rulesets";
const RULESET_EXTRACT_TTL_SECS: u64 = 300;

fn is_valid_ruleset_file_for_ext(path: &Path, ext: &str) -> bool {
    let lower = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| format!(".{}", s.to_ascii_lowercase()))
        .unwrap_or_else(|| ext.to_string());
    if lower == ".trs" {
        CoreManager::file_has_valid_trs_magic(path)
    } else if lower == ".srs" {
        std::fs::read(path).is_ok_and(|b| b.len() >= 4 && b.starts_with(b"SRS"))
    } else {
        std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0)
    }
}

fn is_valid_ruleset_bytes_for_ext(bytes: &[u8], ext: &str) -> bool {
    if bytes.is_empty() || bytes.len() > MAX_RULESET_EXTRACT_BYTES {
        return false;
    }
    if ext == ".trs" {
        CoreManager::bytes_have_valid_trs_magic(bytes)
    } else if ext == ".srs" {
        bytes.len() >= 4 && bytes.starts_with(b"SRS")
    } else {
        true
    }
}

fn find_cached_ruleset_by_name_in_roots(clean_name: &str, roots: &[&Path]) -> Option<PathBuf> {
    let candidates = [
        format!("{clean_name}.trs"),
        format!("community-{clean_name}.trs"),
        format!("{clean_name}.srs"),
        format!("community-{clean_name}.srs"),
        format!("{clean_name}.json"),
        format!("community-{clean_name}.json"),
    ];
    for root in roots {
        for name in &candidates {
            let candidate = root.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn extract_safe_url_ruleset_filename(url: &str) -> Option<String> {
    let fname = url
        .split(['?', '#'])
        .next()
        .and_then(|u| u.rsplit('/').next())
        .map(str::trim)?;
    if fname.is_empty()
        || fname == "."
        || fname == ".."
        || fname.contains("..")
        || !fname
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return None;
    }
    let lower = fname.to_ascii_lowercase();
    if lower.ends_with(".trs") || lower.ends_with(".srs") || lower.ends_with(".json") {
        Some(fname.to_string())
    } else {
        None
    }
}

fn ruleset_ext_from_url(url: &str) -> &'static str {
    let path_part = url.split(['?', '#']).next().unwrap_or("");
    let lower = path_part.to_ascii_lowercase();
    if lower.ends_with(".json") {
        ".json"
    } else if lower.ends_with(".srs") {
        ".srs"
    } else {
        ".trs"
    }
}

fn is_fresh_non_empty_file(path: &Path, max_age_secs: u64) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() || meta.len() == 0 {
        return false;
    }
    meta.modified()
        .ok()
        .and_then(|m| std::time::SystemTime::now().duration_since(m).ok())
        .is_some_and(|age| age.as_secs() < max_age_secs)
}

async fn fetch_ruleset_candidates_bytes(
    core: &CoreManager,
    candidates: &[String],
    ext: &str,
    primary_proxy: Option<&str>,
    fallback_proxy: Option<&str>,
    label: &str,
) -> Result<Vec<u8>, String> {
    let mut dead_hosts: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut last_err: Option<String> = None;
    for cand in candidates {
        let host = crate::updater::extract_url_host(cand);
        if !host.is_empty() && dead_hosts.contains(&host) {
            continue;
        }
        match Box::pin(core.curl_fetch_detailed(
            cand,
            false,
            6,
            primary_proxy,
            fallback_proxy,
            None,
            &[],
            false,
        ))
        .await
        {
            Ok(res) if res.status_code < 400 => {
                if is_valid_ruleset_bytes_for_ext(&res.raw, ext) {
                    return Ok(res.raw);
                }
                last_err = Some(format!(
                    "downloaded ruleset payload invalid for {label} from {cand}"
                ));
            }
            Ok(res) => {
                if !host.is_empty() && res.status_code >= 500 {
                    dead_hosts.insert(host);
                }
                last_err = Some(format!("HTTP {} for {cand}", res.status_code));
            }
            Err(e) => {
                if !host.is_empty() {
                    dead_hosts.insert(host);
                }
                last_err = Some(e.message);
            }
        }
    }
    Err(last_err.unwrap_or_else(|| format!("all sources unreachable for {label}")))
}

async fn resolve_and_extract_ruleset(raw_ref: &str, core: &CoreManager) -> Result<String, String> {
    let trimmed = raw_ref.trim();
    if trimmed.is_empty() {
        return Err("empty ruleset reference".to_string());
    }

    if trimmed.starts_with('/') {
        let permitted = is_safe_abs_path(trimmed)
            && (is_allowed_bridge_read_path(trimmed) || {
                let d = core.state.data.read().await;
                is_configured_local_ruleset_path(trimmed, &d)
            });
        if !permitted {
            return Err("ruleset path is not permitted".to_string());
        }
        let p = Path::new(trimmed);
        if !p.is_file() {
            return Err(format!("ruleset file not found: {trimmed}"));
        }
        return Ok(trimmed.to_string());
    }

    let (eff_rulesets_dir, github_mirror, primary_proxy, fallback_proxy) = {
        let d = core.state.data.read().await;
        (
            crate::diagnostics::effective_rulesets_dir(&d.settings),
            d.settings.github_mirror.clone(),
            CoreManager::resolve_lists_download_proxy_url(&core.state, &d),
            CoreManager::resolve_fallback_local_proxy_url(&core.state, &d),
        )
    };
    let plat = crate::platform::paths();
    let share_rulesets = plat.share_dir.join("rulesets");
    let roots = [
        eff_rulesets_dir.as_path(),
        plat.rulesets_dir.as_path(),
        Path::new("/etc/tachyon/rulesets"),
        Path::new(RULESET_EXTRACT_CACHE_DIR),
        Path::new("/tmp/tachyon-rulesets"),
        share_rulesets.as_path(),
        Path::new("/usr/share/tachyon/rulesets"),
    ];

    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let ext = ruleset_ext_from_url(trimmed);
        let url_hash = crypto_gen::sha256_bytes_hex(trimmed.as_bytes());
        let cache_dir = Path::new(RULESET_EXTRACT_CACHE_DIR);
        let cache_path = cache_dir.join(format!("url-{url_hash}{ext}"));
        if is_fresh_non_empty_file(&cache_path, RULESET_EXTRACT_TTL_SECS)
            && is_valid_ruleset_file_for_ext(&cache_path, ext)
        {
            return Ok(cache_path.to_string_lossy().into_owned());
        }
        if let Some(fname) = extract_safe_url_ruleset_filename(trimmed) {
            let mut local_names = vec![fname.clone()];
            if !fname.starts_with("community-") {
                local_names.push(format!("community-{fname}"));
            }
            for root in roots {
                for name in &local_names {
                    let local_p = root.join(name);
                    if local_p.is_file() && is_valid_ruleset_file_for_ext(&local_p, ext) {
                        return Ok(local_p.to_string_lossy().into_owned());
                    }
                }
            }
        }
        let candidates = crate::updater::build_ruleset_fetch_candidates(trimmed, &github_mirror);
        let bytes = match fetch_ruleset_candidates_bytes(
            core,
            &candidates,
            ext,
            primary_proxy.as_deref(),
            fallback_proxy.as_deref(),
            trimmed,
        )
        .await
        {
            Ok(b) => b,
            Err(err) => {
                if cache_path.is_file() && is_valid_ruleset_file_for_ext(&cache_path, ext) {
                    return Ok(cache_path.to_string_lossy().into_owned());
                }
                return Err(format!("failed to fetch remote ruleset: {err}"));
            }
        };
        std::fs::create_dir_all(cache_dir)
            .map_err(|e| format!("failed to create ruleset cache dir: {e}"))?;
        crypto_gen::write_file_if_changed(&cache_path, &bytes)
            .map_err(|e| format!("failed to write cached ruleset: {e}"))?;
        return Ok(cache_path.to_string_lossy().into_owned());
    }

    let alias = trimmed
        .strip_prefix("community:")
        .unwrap_or(trimmed)
        .strip_prefix("local:")
        .unwrap_or_else(|| trimmed.strip_prefix("community:").unwrap_or(trimmed))
        .trim();
    if alias.is_empty()
        || alias == "."
        || alias == ".."
        || alias.contains("..")
        || !alias
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(format!("invalid ruleset reference: {trimmed}"));
    }

    if let Some(found) = find_cached_ruleset_by_name_in_roots(alias, &roots) {
        return Ok(found.to_string_lossy().into_owned());
    }

    let cache_dir = Path::new(RULESET_EXTRACT_CACHE_DIR);
    let clean_name = alias
        .strip_prefix("community-")
        .unwrap_or(alias)
        .trim_end_matches(".trs")
        .trim_end_matches(".srs")
        .trim_end_matches(".json");
    let dest = cache_dir.join(format!("{clean_name}.trs"));
    if is_fresh_non_empty_file(&dest, RULESET_EXTRACT_TTL_SECS)
        && CoreManager::file_has_valid_trs_magic(&dest)
    {
        return Ok(dest.to_string_lossy().into_owned());
    }

    let primary_url = format!(
        "https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/release/tachyon/{clean_name}.trs"
    );
    let candidates = crate::updater::build_ruleset_fetch_candidates(&primary_url, &github_mirror);
    let bytes = match fetch_ruleset_candidates_bytes(
        core,
        &candidates,
        ".trs",
        primary_proxy.as_deref(),
        fallback_proxy.as_deref(),
        alias,
    )
    .await
    {
        Ok(b) => b,
        Err(err) => {
            if dest.is_file() && CoreManager::file_has_valid_trs_magic(&dest) {
                return Ok(dest.to_string_lossy().into_owned());
            }
            return Err(format!("failed to resolve ruleset '{alias}': {err}"));
        }
    };
    std::fs::create_dir_all(cache_dir)
        .map_err(|e| format!("failed to create ruleset cache dir: {e}"))?;
    crypto_gen::write_file_if_changed(&dest, &bytes)
        .map_err(|e| format!("failed to write cached ruleset: {e}"))?;
    Ok(dest.to_string_lossy().into_owned())
}

/// Fast pure-Rust implementations of hot RPC methods (`<1 ms` latency, zero process forks).
async fn try_fast_pure_rust_method(
    method: &str,
    rest: &[String],
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> Option<(i32, String, String)> {
    if let Some(res) = try_fast_ui_and_settings_boxed(method, rest, state, core).await {
        return Some(res);
    }
    if let Some(res) = try_fast_core_and_crypto_boxed(method, rest, state, core).await {
        return Some(res);
    }
    if let Some(res) = try_fast_core_extended_boxed(method, rest, state, core).await {
        return Some(res);
    }
    try_fast_diag_and_ruleset_boxed(method, rest, state, core).await
}

#[inline(never)]
fn try_fast_ui_and_settings_boxed<'a>(
    method: &'a str,
    rest: &'a [String],
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> BoxedCliFuture<'a, Option<CliExecOutput>> {
    Box::pin(try_fast_ui_and_settings(method, rest, state, core))
}

#[inline(never)]
fn try_fast_core_and_crypto_boxed<'a>(
    method: &'a str,
    rest: &'a [String],
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> BoxedCliFuture<'a, Option<CliExecOutput>> {
    Box::pin(try_fast_core_and_crypto(method, rest, state, core))
}

#[inline(never)]
fn try_fast_core_extended_boxed<'a>(
    method: &'a str,
    rest: &'a [String],
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> BoxedCliFuture<'a, Option<CliExecOutput>> {
    Box::pin(try_fast_core_extended(method, rest, state, core))
}

#[inline(never)]
fn try_fast_diag_and_ruleset_boxed<'a>(
    method: &'a str,
    rest: &'a [String],
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> BoxedCliFuture<'a, Option<CliExecOutput>> {
    Box::pin(try_fast_diag_and_ruleset(method, rest, state, core))
}

/// Build the `platform_info` JSON object from explicit platform, firewall, storage, and DNS settings.
pub fn build_platform_info_from(
    platform: crate::platform::PlatformKind,
    fw: crate::platform::FirewallKind,
    storage: &crate::platform::StorageInfo,
    runtime_tmpfs_ok: bool,
    entware_dns_mode: &str,
    entware_dns_port: u16,
) -> Value {
    let dns_port = if entware_dns_port == 0 {
        1053
    } else {
        entware_dns_port
    };
    json!({
        "platform": platform.as_str(),
        "display_name": platform.display_name(),
        "is_entware": platform.is_entware(),
        "is_keenetic": platform.is_keenetic(),
        "firewall": fw.as_str(),
        "storage_kind": storage.kind.as_str(),
        "storage_fs": storage.fs_type,
        "storage_mount": storage.mount_point,
        "storage_posix": storage.is_posix,
        "runtime_tmpfs_ok": runtime_tmpfs_ok,
        "entware_dns_mode": normalize_entware_dns_mode(entware_dns_mode),
        "entware_dns_port": dns_port,
    })
}

/// Collect host platform, storage, firewall, and Entware DNS metadata for status responses.
pub fn build_platform_info_json(d: &crate::store::RouterStoreData) -> Value {
    let platform = crate::platform::detect_platform();
    let fw = crate::platform::firewall_kind();
    let p = crate::platform::paths();
    let storage = crate::platform::detect_storage_info(&p.data_dir);
    let runtime_dir = crate::platform::resolve_ram_tmpfs_dir();
    let runtime_str = runtime_dir.to_string_lossy();
    let runtime_tmpfs_ok = if cfg!(target_os = "linux") {
        let rt_storage = crate::platform::detect_storage_info(&runtime_dir);
        !runtime_str.starts_with("/opt")
            && (rt_storage.kind == crate::platform::StorageKind::TmpfsOnly
                || rt_storage.fs_type.eq_ignore_ascii_case("tmpfs"))
    } else {
        !runtime_str.starts_with("/opt")
    };
    build_platform_info_from(
        platform,
        fw,
        &storage,
        runtime_tmpfs_ok,
        &d.settings.entware_dns_mode,
        d.settings.entware_dns_port,
    )
}

/// Build the unified router/core status payload used by `get_status` and `GET /api/status`.
pub async fn build_status_json(state: &Arc<AppState>) -> Value {
    let sys = sys_info::collect_host_info();
    let (core_running, core_version, core_edition) = {
        let live = state.live.read().await;
        (
            live.core_running,
            live.core_version.clone(),
            live.core_edition.clone(),
        )
    };
    let (lite_mode, platform_info) = {
        let d = state.data.read().await;
        (d.settings.lite_mode, build_platform_info_json(&d))
    };
    let daemon_uptime = sys_info::daemon_uptime_secs();
    let cpu_pct = sys_info::sample_cpu_load_percent();
    let panel_mb = ((sys.panel_rss_bytes + 512 * 1024) / (1024 * 1024)).max(1);
    let dnsmasq_json = if crate::platform::is_entware() {
        Value::Null
    } else {
        let dnsmasq = sys_info::collect_dnsmasq_status();
        json!({
            "running": i32::from(dnsmasq.running),
            "pid": dnsmasq.pid,
            "memory_rss_mb": dnsmasq.memory_rss_mb,
            "uptime_seconds": dnsmasq.uptime_secs,
            "uptime_pretty": if dnsmasq.running { format_uptime_pretty(dnsmasq.uptime_secs) } else { String::new() },
            "local_cache_enabled": i32::from(dnsmasq.local_cache_enabled),
            "cache_size": dnsmasq.cache_size
        })
    };
    json!({
        "ok": true,
        "running": i32::from(core_running),
        "enabled": 1,
        "status": if core_running { "running & enabled" } else { "stopped" },
        "dns_configured": 1,
        "lite_mode": i32::from(lite_mode),
        "pid": std::process::id(),
        "memory_rss_mb": panel_mb,
        "uptime_seconds": daemon_uptime,
        "uptime_pretty": format_uptime_pretty(daemon_uptime),
        "cpu_load_percent": cpu_pct,
        "cpu_temp_c": if sys.cpu_temp_c > 0.0 { json!(sys.cpu_temp_c) } else { Value::Null },
        "dnsmasq": dnsmasq_json,
        "engine_variant": "tachyon-core",
        "engine_version": core_version,
        "tachyon_edition": crate::store::TACHYON_EDITION,
        "core_edition": core_edition,
        "capabilities": crate::store::edition_capabilities_json(),
        "platform_info": platform_info,
    })
}

fn parse_exit_country_cli_args(rest: &[String]) -> (bool, Option<String>) {
    let mut refresh = false;
    let mut node: Option<String> = None;
    let mut i = 0;
    while i < rest.len() {
        let arg = rest[i].trim();
        if arg.starts_with('{')
            && let Ok(val) = serde_json::from_str::<Value>(arg)
        {
            if let Some(r) = val.get("refresh") {
                refresh = r.as_bool().unwrap_or_else(|| {
                    r.as_i64().is_some_and(|n| n != 0)
                        || r.as_str().is_some_and(|s| {
                            matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes")
                        })
                });
            }
            if let Some(n) = val
                .get("node")
                .or_else(|| val.get("active_node"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                node = Some(n.to_string());
            }
            i += 1;
            continue;
        }
        if matches!(arg, "--refresh" | "-r" | "refresh" | "1" | "true") {
            refresh = true;
        } else if let Some(val) = arg
            .strip_prefix("refresh=")
            .or_else(|| arg.strip_prefix("--refresh="))
        {
            refresh = matches!(
                val.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            );
        } else if let Some(val) = arg
            .strip_prefix("node=")
            .or_else(|| arg.strip_prefix("--node="))
            .or_else(|| arg.strip_prefix("active_node="))
        {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                node = Some(trimmed.to_string());
            }
        } else if matches!(arg, "--node" | "-n") {
            if let Some(next) = rest.get(i + 1).map(|s| s.trim()).filter(|s| !s.is_empty()) {
                node = Some(next.to_string());
                i += 1;
            }
        } else if !arg.is_empty() && !matches!(arg, "0" | "false") && node.is_none() {
            node = Some(arg.to_string());
        }
        i += 1;
    }
    (refresh, node)
}

async fn try_fast_ui_and_settings(
    method: &str,
    rest: &[String],
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> Option<(i32, String, String)> {
    match method {
        "show_version" => Some((
            0,
            format!("{}\n", crate::store::TACHYON_VERSION),
            String::new(),
        )),
        "show_sing_box_version" | "show_tachyon_core_version" => {
            let live = state.live.read().await;
            Some((0, format!("{}\n", live.core_version), String::new()))
        }
        "get_ui_state" => {
            state.touch_telemetry_access();
            if state.live.read().await.core_edition.is_empty() {
                let _ = core.detect_core_edition().await;
            }
            let val = Box::pin(build_pure_rust_ui_state(state)).await;
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "get_keenetic_policies" => {
            let settings = state.data.read().await.settings.clone();
            let result = crate::keenetic_policy::diagnostics(
                &settings,
                rest.first().is_some_and(|s| s == "refresh"),
            )
            .await;
            Some((0, format!("{result}\n"), String::new()))
        }
        "get_system_info" => {
            state.touch_telemetry_access();
            if state.live.read().await.core_edition.is_empty() {
                let _ = core.detect_core_edition().await;
            }
            let val = Box::pin(build_pure_rust_system_info(state)).await;
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "get_status" => {
            state.touch_telemetry_access();
            if state.live.read().await.core_edition.is_empty() {
                let _ = core.detect_core_edition().await;
            }
            let val = Box::pin(build_status_json(state)).await;
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "get_exit_country" => {
            let (refresh, node) = parse_exit_country_cli_args(rest);
            let val = Box::pin(get_exit_country(state, core, refresh, node.as_deref())).await;
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "get_sing_box_status" | "get_tachyon_core_status" | "get_engine_status" => {
            state.touch_telemetry_access();
            let d = state.data.read().await;
            let live = state.live.read().await;
            let mut val = build_core_service_json(&live);
            if let Some(obj) = val.as_object_mut() {
                obj.insert("dns_configured".to_string(), json!(1));
                obj.insert(
                    "lite_mode".to_string(),
                    json!(i32::from(d.settings.lite_mode)),
                );
            }
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "check_sing_box" | "check_tachyon_core" | "check_core" => {
            let wan6_cache = tokio::task::spawn_blocking(crate::store::probe_wan6_runtime_state)
                .await
                .unwrap_or_default();
            let d = state.data.read().await;
            let live = state.live.read().await;
            let ipv6_active =
                crate::store::resolve_effective_ipv6_state(&d.settings, wan6_cache.wan6_available)
                    .is_active();
            let val = build_core_health_check_payload(&d, &live, ipv6_active);
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "get_ui_capabilities" | "get_server_capabilities" => {
            let d = state.data.read().await;
            let ui_prefs = read_uci_ui_prefs();
            let val = build_capabilities_json(&d, ui_prefs);
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "get_ui_prefs" => {
            let prefs = read_uci_ui_prefs();
            let s = serde_json::to_string(&prefs).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "set_ui_prefs" => {
            if let Some(patch_str) = rest.first()
                && let Ok(patch) = serde_json::from_str::<Value>(patch_str)
            {
                let merged = write_uci_ui_prefs(&patch);
                {
                    let mut d = state.data.write().await;
                    apply_ui_prefs_to_settings(&mut d.settings, &merged);
                }
                if let Err(e) = state.save().await {
                    let s = serde_json::to_string(
                        &json!({ "success": false, "error": format!("{e:#}") }),
                    )
                    .unwrap_or_else(|_| "{\"success\":false}".to_string());
                    return Some((1, format!("{s}\n"), format!("{e:#}\n")));
                }
                let s = serde_json::to_string(&json!({ "success": true, "ui_prefs": merged }))
                    .unwrap_or_else(|_| "{}".to_string());
                {
                    let d_updated = state.data.read().await;
                    sync_from_store_to_json_and_cache(&d_updated);
                }
                return Some((0, format!("{s}\n"), String::new()));
            }
            Some((0, "{\"success\":true}\n".to_string(), String::new()))
        }
        "get_lite_mode" => {
            let d = state.data.read().await;
            let s = serde_json::to_string(&json!({
                "success": true,
                "lite_mode": i32::from(d.settings.lite_mode)
            }))
            .unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "set_lite_mode" => {
            let en = rest
                .first()
                .map(|v| v == "1" || v == "true")
                .unwrap_or(false);
            let old_en = {
                let mut d = state.data.write().await;
                let prev = d.settings.lite_mode;
                d.settings.lite_mode = en;
                prev
            };
            if let Ok(mut store) = json_sections_store().write() {
                let next_idx = next_section_index(&store);
                let sec = store.entry("settings".to_string()).or_insert_with(|| {
                    json!({
                        ".anonymous": false,
                        ".type": "settings",
                        ".name": "settings",
                        ".index": next_idx
                    })
                });
                if let Some(sec_obj) = sec.as_object_mut() {
                    sec_obj.insert("lite_mode".to_string(), json!(if en { "1" } else { "0" }));
                }
                persist_json_sections(&store);
            }
            if let Err(e) = state.save().await {
                let s =
                    serde_json::to_string(&json!({ "success": false, "error": format!("{e:#}") }))
                        .unwrap_or_else(|_| "{\"success\":false}".to_string());
                return Some((1, format!("{s}\n"), format!("{e:#}\n")));
            }
            if old_en != en {
                let core_clone = Arc::clone(core);
                tokio::spawn(async move {
                    let _ = core_clone.apply_or_reload().await;
                });
            }
            let s = serde_json::to_string(&json!({
                "success": true,
                "lite_mode": i32::from(en)
            }))
            .unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "get_outbound_metadata" => {
            let sec = rest.first().map(String::as_str).unwrap_or("all");
            let json_line = get_outbound_metadata_cached_json(state, sec).await;
            Some((0, json_line.to_string(), String::new()))
        }
        "get_subscription_metadata" => {
            let sec = rest.first().map(String::as_str).unwrap_or("");
            let json_line = get_subscription_metadata_cached_json(state, sec).await;
            Some((0, json_line.to_string(), String::new()))
        }
        "component_update_check_cache" => {
            let core_ver = state.live.read().await.core_version.clone();
            let update_channel = state
                .data
                .read()
                .await
                .settings
                .component_update_channel
                .clone();
            let val = read_pure_rust_component_update_cache(Some(&core_ver), &update_channel);
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        _ => None,
    }
}

async fn try_fast_core_extended(
    method: &str,
    rest: &[String],
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> Option<(i32, String, String)> {
    match method {
        "core_reload_plan" => {
            let snap = Box::new(state.data.read().await.clone());
            let val = Box::pin(core.preview_reload_plan_for_store(&snap)).await;
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "core_metrics" => {
            let val = match Box::pin(core.get_core_metrics()).await {
                Ok(metrics) => json!({ "success": true, "ok": true, "metrics": metrics }),
                Err(e) => json!({ "success": false, "ok": false, "error": e.to_string() }),
            };
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "get_clash_mode" => {
            let mut val = Box::pin(core.get_clash_mode_info()).await;
            if let Some(obj) = val.as_object_mut() {
                obj.insert("success".into(), json!(true));
            }
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "set_clash_mode" => {
            let mode = rest.first().map(String::as_str).unwrap_or("");
            let val = match Box::pin(core.set_clash_mode(mode)).await {
                Ok(mut v) => {
                    if let Some(obj) = v.as_object_mut() {
                        obj.insert("success".into(), json!(true));
                    }
                    v
                }
                Err(e) => json!({ "success": false, "ok": false, "error": e.to_string() }),
            };
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "get_proxy_link" => {
            let tag = rest.first().map(String::as_str).unwrap_or("");
            let val = match Box::pin(core.get_proxy_link(tag)).await {
                Ok(mut v) => {
                    if let Some(obj) = v.as_object_mut() {
                        obj.insert("success".into(), json!(true));
                        obj.insert("ok".into(), json!(true));
                    }
                    v
                }
                Err(e) => json!({ "success": false, "ok": false, "error": e.to_string() }),
            };
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "tailscale_ping" => {
            let (endpoint, address, timeout_ms) =
                if rest.len() >= 2 && !rest[1].chars().all(|c| c.is_ascii_digit()) {
                    let to = rest
                        .get(2)
                        .and_then(|s| s.parse::<u64>().ok())
                        .unwrap_or(5000);
                    (rest[0].as_str(), rest[1].as_str(), to)
                } else {
                    let to = rest
                        .get(1)
                        .and_then(|s| s.parse::<u64>().ok())
                        .unwrap_or(5000);
                    ("", rest.first().map(String::as_str).unwrap_or(""), to)
                };
            let val = match Box::pin(core.ping_tailscale_peer(endpoint, address, timeout_ms)).await
            {
                Ok(mut v) => {
                    if let Some(obj) = v.as_object_mut() {
                        obj.insert("success".into(), json!(true));
                    }
                    v
                }
                Err(e) => json!({ "success": false, "ok": false, "error": e.to_string() }),
            };
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "probe_tls" => {
            let first = rest.first().map(String::as_str).unwrap_or("");
            let val = if first.trim_start().starts_with('{')
                && let Ok(parsed) = serde_json::from_str::<Value>(first)
            {
                let target = parsed
                    .get("target")
                    .or_else(|| parsed.get("host"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let ip = parsed.get("ip").and_then(Value::as_str);
                let sni = parsed.get("sni").and_then(Value::as_str);
                let port = parsed.get("port").and_then(Value::as_u64).map(|p| p as u16);
                let fp = parsed.get("fingerprint").and_then(Value::as_str);
                let http_get = parsed.get("http_get").and_then(Value::as_str);
                let mark = parsed.get("routing_mark").and_then(Value::as_str);
                let timeout_ms = parsed.get("timeout_ms").and_then(Value::as_u64);
                Box::pin(diagnostics::run_probe_tls_with_core(
                    core, target, ip, sni, port, fp, http_get, mark, timeout_ms,
                ))
                .await
            } else {
                let sni = rest.get(1).map(String::as_str).filter(|s| !s.is_empty());
                let fp = rest.get(2).map(String::as_str).filter(|s| !s.is_empty());
                let http_get = rest.get(3).map(String::as_str).filter(|s| !s.is_empty());
                let mark = rest.get(4).map(String::as_str).filter(|s| !s.is_empty());
                let timeout_ms = rest.get(5).and_then(|s| s.parse::<u64>().ok());
                Box::pin(diagnostics::run_probe_tls_with_core(
                    core, first, None, sni, None, fp, http_get, mark, timeout_ms,
                ))
                .await
            };
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "subscription_benchmark" => {
            let first = rest.first().map(String::as_str).unwrap_or("");
            let (
                target,
                probe_url,
                rounds,
                timeout_ms,
                concurrency,
                download_url,
                download_bytes,
                top,
            ) = if first.trim_start().starts_with('{')
                && let Ok(v) = serde_json::from_str::<Value>(first)
            {
                (
                    v.get("id")
                        .or_else(|| v.get("url"))
                        .or_else(|| v.get("target"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    v.get("probe_url").and_then(Value::as_str).map(String::from),
                    v.get("rounds").and_then(Value::as_u64).map(|n| n as u32),
                    v.get("timeout_ms").and_then(Value::as_u64),
                    v.get("concurrency")
                        .and_then(Value::as_u64)
                        .map(|n| n as u32),
                    v.get("download_url")
                        .and_then(Value::as_str)
                        .map(String::from),
                    v.get("download_bytes").and_then(Value::as_u64),
                    v.get("top").and_then(Value::as_u64).map(|n| n as u32),
                )
            } else {
                (
                    first.to_string(),
                    rest.get(1)
                        .map(String::as_str)
                        .filter(|s| !s.is_empty())
                        .map(String::from),
                    rest.get(2).and_then(|s| s.parse::<u32>().ok()),
                    rest.get(3).and_then(|s| s.parse::<u64>().ok()),
                    rest.get(4).and_then(|s| s.parse::<u32>().ok()),
                    rest.get(5)
                        .map(String::as_str)
                        .filter(|s| !s.is_empty())
                        .map(String::from),
                    rest.get(6).and_then(|s| s.parse::<u64>().ok()),
                    rest.get(7).and_then(|s| s.parse::<u32>().ok()),
                )
            };
            let val = match Box::pin(core.benchmark_subscription_cli_json(
                &target,
                probe_url.as_deref(),
                rounds,
                timeout_ms,
                concurrency,
                download_url.as_deref(),
                download_bytes,
                top,
            ))
            .await
            {
                Ok(mut v) => {
                    if let Some(obj) = v.as_object_mut() {
                        obj.insert("success".into(), json!(true));
                    }
                    v
                }
                Err(e) => json!({ "success": false, "ok": false, "error": e.to_string() }),
            };
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        _ => None,
    }
}

async fn try_fast_core_and_crypto(
    method: &str,
    rest: &[String],
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> Option<(i32, String, String)> {
    match method {
        "clash_api" => Box::pin(handle_pure_rust_clash_api(rest, state, core)).await,
        "core_telemetry_snapshot" => {
            state.touch_telemetry_access();
            let val = Box::pin(build_pure_rust_core_telemetry(state, core)).await;
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "core_memory_trim" => {
            let out = match core
                .clash_request("POST", "/tachyon/memory/trim", Some("{}"))
                .await
            {
                Ok(mut val) => {
                    if let Some(obj) = val.as_object_mut() {
                        obj.insert("success".to_string(), json!(true));
                    }
                    val
                }
                Err(e) => json!({ "success": false, "error": e.to_string() }),
            };
            let s = serde_json::to_string(&out).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "core_route_recheck" => {
            let out = match core
                .clash_request("POST", "/tachyon/route-recheck", Some("{}"))
                .await
            {
                Ok(mut val) => {
                    if let Some(obj) = val.as_object_mut() {
                        obj.insert("success".to_string(), json!(true));
                    }
                    val
                }
                Err(e) => json!({ "success": false, "error": e.to_string() }),
            };
            let s = serde_json::to_string(&out).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "core_failover_restore" => {
            let mut out = core.restore_core_failover("").await;
            if let Some(obj) = out.as_object_mut() {
                obj.insert("success".to_string(), json!(true));
                let any_backup =
                    crate::diagnostics::has_true_failover_backup(Some(&Value::Object(obj.clone())));
                obj.insert("any_on_backup".to_string(), json!(any_backup));
            }
            let s = serde_json::to_string(&out).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "core_flight_clear" => {
            let out = match core.clash_request("DELETE", "/tachyon/flight", None).await {
                Ok(mut val) => {
                    if let Some(obj) = val.as_object_mut() {
                        obj.insert("success".to_string(), json!(true));
                    }
                    val
                }
                Err(e) => json!({ "success": false, "error": e.to_string() }),
            };
            let s = serde_json::to_string(&out).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "dns_block_stats" => {
            #[cfg(not(feature = "adguard-hosts"))]
            {
                let _ = rest;
                let s = serde_json::to_string(&requires_full_json())
                    .unwrap_or_else(|_| "{}".to_string());
                Some((0, format!("{s}\n"), String::new()))
            }
            #[cfg(feature = "adguard-hosts")]
            {
                let period = rest.first().map(String::as_str).unwrap_or("24h");
                let val = match Box::pin(crate::adguard_hosts::query_dns_block_stats_for_state(
                    state, core, period,
                ))
                .await
                {
                    Ok(stats) => {
                        serde_json::to_value(&stats).unwrap_or_else(|_| json!({ "ok": false }))
                    }
                    Err(e) => json!({ "ok": false, "error": e.to_string() }),
                };
                let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
                Some((0, format!("{s}\n"), String::new()))
            }
        }
        "dns_block_stats_clear" => {
            #[cfg(not(feature = "adguard-hosts"))]
            {
                let s = serde_json::to_string(&requires_full_json())
                    .unwrap_or_else(|_| "{}".to_string());
                Some((0, format!("{s}\n"), String::new()))
            }
            #[cfg(feature = "adguard-hosts")]
            {
                let val = match crate::adguard_hosts::clear_dns_block_stats() {
                    Ok(()) => json!({ "ok": true }),
                    Err(e) => json!({ "ok": false, "error": e.to_string() }),
                };
                let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
                Some((0, format!("{s}\n"), String::new()))
            }
        }
        "lan_clients" => {
            state.touch_telemetry_access();
            let d = state.data.read().await;
            let clients: Vec<Value> = sys_info::discover_lan_devices()
                .into_iter()
                .map(|c| {
                    let bypassed = d
                        .conditions
                        .iter()
                        .any(|cond| cond.exclude_client_ips.iter().any(|ip| ip == &c.ip));
                    json!({
                        "ip": c.ip,
                        "mac": c.mac,
                        "hostname": c.hostname,
                        "is_online": c.reachable,
                        "mode": if bypassed { "direct" } else { "proxied" }
                    })
                })
                .collect();
            let total = clients.len();
            let val = json!({
                "success": true,
                "clients": clients,
                "total": total,
            });
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "show_config" => {
            let want_raw = rest.iter().any(|a| a == "raw" || a == "--raw");
            let want_json = rest.iter().any(|a| a == "json" || a == "--json");
            let s = if want_json {
                Box::pin(build_show_config_payload(state, want_raw)).await
            } else {
                Box::pin(build_show_config_yaml_payload(state, want_raw)).await
            };
            Some((0, format!("{s}\n"), String::new()))
        }
        "show_sing_box_config" | "show_tachyon_core_config" => {
            let want_raw = rest.iter().any(|a| a == "raw" || a == "--raw");
            let want_json = rest.iter().any(|a| a == "json" || a == "--json");
            let (cfg_path, yaml_store) = {
                let d = state.data.read().await;
                (
                    crate::core_mgr::CoreManager::effective_core_config_path_for(
                        state,
                        &d.settings,
                    ),
                    crate::store::is_yaml_store_path(&state.path),
                )
            };
            let raw_disk = std::fs::read_to_string(&cfg_path)
                .ok()
                .filter(|r| !r.trim().is_empty());
            let val = if let Some(ref raw) = raw_disk
                && let Some(parsed) = crate::yaml_codec::parse_json_or_yaml(raw)
            {
                parsed
            } else {
                let d = state.data.read().await;
                if yaml_store {
                    config_gen::compile_core_config_v1_yaml(&d).unwrap_or_else(|_| json!({}))
                } else {
                    config_gen::compile_core_config(&d).unwrap_or_else(|_| json!({}))
                }
            };
            let s = if want_json {
                let out_val = if want_raw {
                    val
                } else {
                    crypto_gen::redact_json_value(&val)
                };
                serde_json::to_string_pretty(&out_val).unwrap_or_else(|_| "{}".to_string())
            } else if want_raw {
                if let Some(raw) = raw_disk
                    && !raw.trim_start().starts_with('{')
                {
                    raw.trim_end().to_string()
                } else {
                    crate::yaml_codec::to_yaml_string(&val)
                        .trim_end()
                        .to_string()
                }
            } else {
                let masked = crypto_gen::redact_json_value_stars(&val);
                crate::yaml_codec::to_yaml_string(&masked)
                    .trim_end()
                    .to_string()
            };
            Some((0, format!("{s}\n"), String::new()))
        }
        "generate_reality_keypair" => {
            let kp = crypto_gen::generate_reality_keypair();
            let s = serde_json::to_string(&json!({
                "success": true,
                "private_key": kp.private_key,
                "public_key": kp.public_key,
                "short_id": crypto_gen::generate_short_id(4),
            }))
            .unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "generate_wg_keypair" => {
            let kp = crypto_gen::generate_wg_keypair();
            let out = format!(
                "PrivateKey: {}\nPublicKey: {}\n",
                kp.private_key, kp.public_key
            );
            Some((0, out, String::new()))
        }
        "generate_tls_keypair" => {
            let sec_id = rest.first().map(String::as_str).unwrap_or("server");
            let safe_id: String = sec_id
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            let sid = if safe_id.is_empty() {
                "server"
            } else {
                &safe_id
            };
            let cn_raw = rest
                .get(1)
                .map(String::as_str)
                .unwrap_or("tachyon.internal");
            let cn = crypto_gen::sanitize_tls_cn(cn_raw);
            let cert_dir = state
                .path
                .parent()
                .unwrap_or(crate::platform::paths().data_dir.as_path())
                .join("server-certs");
            let cert_path = cert_dir.join(format!("{sid}.crt"));
            let key_path = cert_dir.join(format!("{sid}.key"));
            let core_bin = { state.data.read().await.settings.core_bin_path.clone() };
            let core_bin_opt = (!core_bin.trim().is_empty()).then_some(core_bin.as_str());
            let payload = match Box::pin(crypto_gen::generate_tls_keypair_files(
                core_bin_opt,
                &cn,
                &cert_path,
                &key_path,
            ))
            .await
            {
                Ok(()) => {
                    let bytes = std::fs::read(&cert_path).unwrap_or_default();
                    let (sha256, md5) = crypto_gen::cert_fingerprints_sha256_md5(&bytes);
                    json!({
                        "success": true,
                        "section": sid,
                        "certificate_path": cert_path.to_string_lossy(),
                        "key_path": key_path.to_string_lossy(),
                        "sha256": sha256,
                        "md5": md5,
                    })
                }
                Err(e) => json!({
                    "success": false,
                    "section": sid,
                    "error": format!("{e:#}"),
                }),
            };
            let ok = payload
                .get("success")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let s = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string());
            Some((if ok { 0 } else { 1 }, format!("{s}\n"), String::new()))
        }
        "get_tls_certificate_sha256" => {
            let arg = rest.first().map(String::as_str).unwrap_or("server");
            let base_dir = state
                .path
                .parent()
                .unwrap_or(crate::platform::paths().data_dir.as_path());
            let cert_path = if arg.starts_with('/') && !arg.contains("..") {
                PathBuf::from(arg)
            } else {
                let safe_id: String = arg
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                    .collect();
                let sid = if safe_id.is_empty() {
                    "server"
                } else {
                    &safe_id
                };
                let preferred = base_dir.join("server-certs").join(format!("{sid}.crt"));
                if preferred.is_file() {
                    preferred
                } else {
                    base_dir.join("certs").join(format!("{sid}.crt"))
                }
            };
            if let Ok(bytes) = std::fs::read(&cert_path) {
                let (sha256, md5) = crypto_gen::cert_fingerprints_sha256_md5(&bytes);
                let s = serde_json::to_string(&json!({
                    "success": true,
                    "sha256": sha256,
                    "md5": md5,
                }))
                .unwrap_or_else(|_| "{}".to_string());
                Some((0, format!("{s}\n"), String::new()))
            } else {
                let s = serde_json::to_string(&json!({
                    "success": false,
                    "error": "Certificate not found",
                }))
                .unwrap_or_else(|_| "{}".to_string());
                Some((1, format!("{s}\n"), String::new()))
            }
        }
        "generate_warp" => match Box::pin(core.provision_warp_credentials()).await {
            Ok(payload) => {
                let s = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string());
                Some((0, format!("{s}\n"), String::new()))
            }
            Err(e) => {
                let msg = e.to_string();
                let s = serde_json::to_string(&json!({
                    "success": false,
                    "error": msg,
                }))
                .unwrap_or_else(|_| "{\"success\":false}".to_string());
                Some((1, format!("{s}\n"), format!("{msg}\n")))
            }
        },
        "warp_auto_status" => {
            #[cfg(not(feature = "warp-auto"))]
            {
                let s = serde_json::to_string(&requires_full_json())
                    .unwrap_or_else(|_| "{}".to_string());
                Some((0, format!("{s}\n"), String::new()))
            }
            #[cfg(feature = "warp-auto")]
            {
                let id_opt = rest.first().map(|s| s.trim()).filter(|s| !s.is_empty());
                let payload = crate::warp_auto::get_public_status(state, id_opt).await;
                let s = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string());
                Some((0, format!("{s}\n"), String::new()))
            }
        }
        "warp_auto_scan" => {
            #[cfg(not(feature = "warp-auto"))]
            {
                let s = serde_json::to_string(&requires_full_json())
                    .unwrap_or_else(|_| "{}".to_string());
                Some((0, format!("{s}\n"), String::new()))
            }
            #[cfg(feature = "warp-auto")]
            {
                let id = rest.first().map(|s| s.trim()).unwrap_or("");
                let force = rest.get(1).is_some_and(|v| {
                    matches!(
                        v.trim().to_ascii_lowercase().as_str(),
                        "1" | "true" | "yes" | "force"
                    )
                });
                let async_mode = rest.get(2).is_some_and(|v| {
                    matches!(
                        v.trim().to_ascii_lowercase().as_str(),
                        "1" | "true" | "yes" | "async"
                    )
                });
                if async_mode {
                    let payload =
                        crate::warp_auto::start_warp_auto_scan_async(core, id, force).await;
                    let s = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string());
                    let code = if payload.get("ok").and_then(Value::as_bool) == Some(true) {
                        0
                    } else {
                        1
                    };
                    return Some((code, format!("{s}\n"), String::new()));
                }
                match Box::pin(crate::warp_auto::run_warp_auto_scan_target(core, id, force)).await {
                    Ok(payload) => {
                        {
                            let d_now = state.data.read().await;
                            sync_section_cache(&d_now);
                        }
                        let s =
                            serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string());
                        Some((0, format!("{s}\n"), String::new()))
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        let s = serde_json::to_string(&json!({
                            "success": false,
                            "ok": false,
                            "error": msg,
                        }))
                        .unwrap_or_else(|_| "{\"success\":false}".to_string());
                        Some((1, format!("{s}\n"), format!("{msg}\n")))
                    }
                }
            }
        }
        "warp_auto_cancel" => {
            #[cfg(not(feature = "warp-auto"))]
            {
                let s = serde_json::to_string(&requires_full_json())
                    .unwrap_or_else(|_| "{}".to_string());
                Some((0, format!("{s}\n"), String::new()))
            }
            #[cfg(feature = "warp-auto")]
            {
                let id = rest.first().map(|s| s.trim()).unwrap_or("");
                let cancelled = crate::warp_auto::cancel_warp_auto_scan(id);
                let s = serde_json::to_string(&json!({
                    "success": true,
                    "ok": true,
                    "cancelled": cancelled,
                    "source_id": id,
                }))
                .unwrap_or_else(|_| "{\"ok\":true}".to_string());
                Some((0, format!("{s}\n"), String::new()))
            }
        }
        "warp_auto_reset" => {
            #[cfg(not(feature = "warp-auto"))]
            {
                let s = serde_json::to_string(&requires_full_json())
                    .unwrap_or_else(|_| "{}".to_string());
                Some((0, format!("{s}\n"), String::new()))
            }
            #[cfg(feature = "warp-auto")]
            {
                let id = rest.first().map(|s| s.trim()).unwrap_or("");
                match Box::pin(crate::warp_auto::reset_warp_auto_scan_results(core, id)).await {
                    Ok(payload) => {
                        let s =
                            serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string());
                        Some((0, format!("{s}\n"), String::new()))
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        let s = serde_json::to_string(&json!({
                            "success": false,
                            "ok": false,
                            "error": msg,
                        }))
                        .unwrap_or_else(|_| "{\"success\":false}".to_string());
                        Some((1, format!("{s}\n"), format!("{msg}\n")))
                    }
                }
            }
        }
        "warp_auto_pin_slot" => {
            #[cfg(not(feature = "warp-auto"))]
            {
                let s = serde_json::to_string(&requires_full_json())
                    .unwrap_or_else(|_| "{}".to_string());
                Some((0, format!("{s}\n"), String::new()))
            }
            #[cfg(feature = "warp-auto")]
            {
                let id = rest.first().map(|s| s.trim()).unwrap_or("");
                let slot: u8 = rest.get(1).and_then(|s| s.trim().parse().ok()).unwrap_or(0);
                let pinned = rest.get(2).is_none_or(|v| {
                    matches!(
                        v.trim().to_ascii_lowercase().as_str(),
                        "1" | "true" | "yes" | "on"
                    )
                });
                if id.is_empty() || slot == 0 {
                    let s = serde_json::to_string(&json!({
                        "success": false,
                        "ok": false,
                        "error": "Usage: warp_auto_pin_slot <source_id> <slot> [1|0]",
                    }))
                    .unwrap_or_else(|_| "{\"success\":false}".to_string());
                    Some((1, format!("{s}\n"), String::new()))
                } else {
                    match Box::pin(crate::warp_auto::set_slot_pinned(core, id, slot, pinned)).await
                    {
                        Ok(st) => {
                            {
                                let d_now = state.data.read().await;
                                sync_section_cache(&d_now);
                            }
                            let s = serde_json::to_string(&json!({
                                "success": true,
                                "ok": true,
                                "source": st,
                            }))
                            .unwrap_or_else(|_| "{}".to_string());
                            Some((0, format!("{s}\n"), String::new()))
                        }
                        Err(e) => {
                            let msg = e.to_string();
                            let s = serde_json::to_string(&json!({
                                "success": false,
                                "ok": false,
                                "error": msg,
                            }))
                            .unwrap_or_else(|_| "{\"success\":false}".to_string());
                            Some((1, format!("{s}\n"), format!("{msg}\n")))
                        }
                    }
                }
            }
        }
        "warp_auto_services" => {
            #[cfg(not(feature = "warp-auto"))]
            {
                let s = serde_json::to_string(&requires_full_json())
                    .unwrap_or_else(|_| "{}".to_string());
                Some((0, format!("{s}\n"), String::new()))
            }
            #[cfg(feature = "warp-auto")]
            {
                let refresh = rest.first().is_some_and(|v| {
                    matches!(
                        v.trim().to_ascii_lowercase().as_str(),
                        "1" | "true" | "yes" | "refresh"
                    )
                });
                let payload =
                    Box::pin(crate::warp_auto::get_services_catalog_json(state, refresh)).await;
                let s = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string());
                Some((0, format!("{s}\n"), String::new()))
            }
        }
        "warp_auto_deploy" => {
            #[cfg(not(feature = "warp-auto"))]
            {
                let s = serde_json::to_string(&requires_full_json())
                    .unwrap_or_else(|_| "{}".to_string());
                Some((0, format!("{s}\n"), String::new()))
            }
            #[cfg(feature = "warp-auto")]
            {
                let raw_json = rest.first().map(|s| s.trim()).unwrap_or("{}");
                let val = serde_json::from_str::<Value>(raw_json).unwrap_or_else(|_| json!({}));
                match Box::pin(crate::warp_auto::deploy_warp_auto_slots(core, &val)).await {
                    Ok(payload) => {
                        let s =
                            serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string());
                        Some((0, format!("{s}\n"), String::new()))
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        let s = serde_json::to_string(&json!({
                            "success": false,
                            "ok": false,
                            "error": msg,
                        }))
                        .unwrap_or_else(|_| "{\"success\":false}".to_string());
                        Some((1, format!("{s}\n"), format!("{msg}\n")))
                    }
                }
            }
        }
        "warp_auto_export" => {
            #[cfg(not(feature = "warp-auto"))]
            {
                let s = serde_json::to_string(&requires_full_json())
                    .unwrap_or_else(|_| "{}".to_string());
                Some((0, format!("{s}\n"), String::new()))
            }
            #[cfg(feature = "warp-auto")]
            {
                let id = rest.first().map(|s| s.trim()).unwrap_or("");
                match Box::pin(crate::warp_auto::export_warp_auto_source(state, id)).await {
                    Ok(payload) => {
                        let s =
                            serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string());
                        Some((0, format!("{s}\n"), String::new()))
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        let s = serde_json::to_string(&json!({
                            "success": false,
                            "ok": false,
                            "error": msg,
                        }))
                        .unwrap_or_else(|_| "{\"success\":false}".to_string());
                        Some((1, format!("{s}\n"), format!("{msg}\n")))
                    }
                }
            }
        }
        _ => None,
    }
}

async fn try_fast_diag_and_ruleset(
    method: &str,
    rest: &[String],
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> Option<(i32, String, String)> {
    match method {
        "extract_ruleset" => {
            let reference = rest.first().map(String::as_str).unwrap_or("");
            match resolve_and_extract_ruleset_boxed(reference, core).await {
                Ok(path) => Some((0, format!("{path}\n"), String::new())),
                Err(e) => Some((1, String::new(), format!("{e}\n"))),
            }
        }
        "get_router_network_env" => {
            let (ip_res, ip6_res, host_res, ports_res, ddns_res) = tokio::join!(
                tokio::task::spawn_blocking(sys_info::detect_router_ips),
                tokio::task::spawn_blocking(sys_info::detect_router_ipv6_ips),
                tokio::task::spawn_blocking(sys_info::read_router_hostname),
                tokio::task::spawn_blocking(detect_busy_listen_ports),
                tokio::task::spawn_blocking(detect_openwrt_ddns_domain),
            );
            let (lan_ip, wan_ip) = ip_res.unwrap_or_default();
            let (lan_ipv6, wan_ipv6, wan6_prefixes) = ip6_res.unwrap_or_default();
            let wan6_prefix = wan6_prefixes.first().cloned().unwrap_or_default();
            let (busy_tcp_ports, busy_udp_ports) = ports_res.unwrap_or_default();
            let ddns_domain = ddns_res.unwrap_or_default();
            let wan_ip_for_ext = wan_ip.clone();
            let cached_external_ip =
                tokio::task::spawn_blocking(move || detect_external_wan_ip_cached(&wan_ip_for_ext))
                    .await
                    .unwrap_or_default();
            let recommended_ports = choose_recommended_ports(&busy_tcp_ports, &busy_udp_ports);
            let mut wan_ips = Vec::new();
            if !wan_ip.is_empty() {
                wan_ips.push(wan_ip.clone());
            }
            if !wan_ipv6.is_empty() {
                wan_ips.push(wan_ipv6.clone());
            }
            let wan_v4_public = !wan_ip.is_empty() && is_public_routable_ip(&wan_ip);
            let wan_v6_public = !wan_ipv6.is_empty() && is_public_routable_ip(&wan_ipv6);
            let public_host = if !ddns_domain.is_empty() {
                ddns_domain.clone()
            } else if !cached_external_ip.is_empty() {
                cached_external_ip.clone()
            } else if wan_v4_public {
                wan_ip.clone()
            } else if wan_v6_public {
                wan_ipv6.clone()
            } else {
                wan_ip.clone()
            };
            let hostname = host_res.unwrap_or_default();
            let s = serde_json::to_string(&json!({
                "success": true,
                "wan_ip": wan_ip,
                "lan_ip": lan_ip,
                "wan_ipv6": wan_ipv6,
                "lan_ipv6": lan_ipv6,
                "wan6_prefix": wan6_prefix,
                "wan_ips": wan_ips,
                "has_ddns": !ddns_domain.is_empty(),
                "ddns_domain": ddns_domain,
                "cached_external_ip": cached_external_ip,
                "public_host": public_host,
                "public_ip": if !cached_external_ip.is_empty() { &cached_external_ip } else { &wan_ip },
                "hostname": hostname,
                "router_hostname": hostname,
                "busy_tcp_ports": busy_tcp_ports,
                "busy_udp_ports": busy_udp_ports,
                "recommended_ports": recommended_ports,
            }))
            .unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "doctor" => Some(Box::pin(handle_fast_diag_doctor(rest, state, core)).await),
        "route_explain" => {
            let (client_ip, target, port, proto) =
                parse_route_explain_cli_args("route_explain", rest);
            let d = Box::new(state.data.read().await.clone());
            let val = Box::pin(crate::diagnostics::explain_route_with_engine(
                core, &d, &client_ip, &target, port, &proto,
            ))
            .await;
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "config_plan" => {
            let d = Box::new(state.data.read().await.clone());
            let mut plan = transaction::analyze_config_plan(&d);
            crate::keenetic_policy::plan(&d, &mut plan).await;
            let s = serde_json::to_string(&plan).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "preview_section_reorder" => {
            let raw = rest.first().map(String::as_str).unwrap_or("[]");
            let moves: Vec<transaction::SectionMove> =
                serde_json::from_str::<Vec<transaction::SectionMove>>(raw)
                    .or_else(|_| {
                        serde_json::from_str::<Value>(raw).map(|v| {
                            v.get("moves")
                                .cloned()
                                .and_then(|m| serde_json::from_value(m).ok())
                                .unwrap_or_default()
                        })
                    })
                    .unwrap_or_default();
            let d = state.data.read().await;
            let plan = transaction::preview_section_reorder(&d, &moves);
            let s = serde_json::to_string(&json!({ "plan": plan }))
                .unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "support_bundle" => {
            let bundle = Box::pin(diagnostics::build_support_bundle_with_core(state, core)).await;
            let s = serde_json::to_string(&bundle).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "bug_report" | "bugreport" => {
            let yaml = Box::pin(diagnostics::build_bugreport_yaml(state, core)).await;
            Some((0, yaml, String::new()))
        }
        _ => None,
    }
}

#[inline(never)]
pub(crate) fn resolve_and_extract_ruleset_boxed<'a>(
    raw_ref: &'a str,
    core: &'a CoreManager,
) -> BoxedCliFuture<'a, Result<String, String>> {
    Box::pin(resolve_and_extract_ruleset(raw_ref, core))
}

#[derive(Clone)]
struct QuickFixJobEntry {
    running: bool,
    started_at: u64,
    result: Option<Value>,
}

const QUICK_FIX_JOB_TTL_SECS: u64 = 300;

fn quick_fix_jobs() -> &'static std::sync::Mutex<std::collections::HashMap<String, QuickFixJobEntry>>
{
    static JOBS: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, QuickFixJobEntry>>,
    > = std::sync::OnceLock::new();
    JOBS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn next_quick_fix_job_id(prefix: &str) -> String {
    static SEQ: PortableAtomicU64 = PortableAtomicU64::new(1);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{prefix}-{}-{seq}", crate::store::unix_now_u64())
}

fn prune_quick_fix_jobs(map: &mut std::collections::HashMap<String, QuickFixJobEntry>, now: u64) {
    map.retain(|_, v| now.saturating_sub(v.started_at) < QUICK_FIX_JOB_TTL_SECS || v.running);
}

fn quick_fix_result_json(res: &diagnostics::VerifiedFixResult) -> Value {
    json!({
        "success": res.ok,
        "ok": res.ok,
        "fix_id": res.fix_id,
        "label": res.label,
        "message": res.message,
        "risk_tier": res.risk_tier,
        "rolled_back": res.rolled_back,
        "cooldown_blocked": res.cooldown_blocked,
        "cooldown_remaining_secs": res.cooldown_remaining_secs,
        "target_resolved": res.target_resolved,
        "before_findings": res.before_findings,
        "after_findings": res.after_findings,
        "duration_ms": res.duration_ms,
        "new_critical_findings": res.new_critical_findings,
    })
}

async fn build_doctor_payload(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    do_fix: bool,
    allow_config: bool,
) -> Value {
    let mut fixed_count = 0usize;
    let mut fix_results: Vec<Value> = Vec::new();
    let mut fix_report_lines: Vec<String> = Vec::new();
    let mut skipped_needs_confirmation: Vec<Value> = Vec::new();
    let mut advisory_only: Vec<Value> = Vec::new();

    let doc = if do_fix {
        let mode = if allow_config {
            crate::remediation::DoctorPlanMode::AllApproved
        } else {
            crate::remediation::DoctorPlanMode::SafeOnly
        };
        let plan = Box::pin(crate::remediation::apply_doctor_plan(
            state, core, mode, "ui",
        ))
        .await;
        for r in &plan.fixed {
            fixed_count += 1;
            fix_report_lines.push(format!("- [OK] {}: {}", r.fix_id, r.message));
            fix_results.push(quick_fix_result_json(r));
        }
        for r in &plan.failed {
            let tag = if r.cooldown_blocked {
                "COOLDOWN"
            } else if r.rolled_back {
                "ROLLED_BACK"
            } else {
                "FAIL"
            };
            fix_report_lines.push(format!("- [{tag}] {}: {}", r.fix_id, r.message));
            fix_results.push(quick_fix_result_json(r));
        }
        skipped_needs_confirmation = plan
            .skipped_needs_confirmation
            .iter()
            .map(|s| json!(s))
            .collect();
        advisory_only = plan.advisory_only.iter().map(|a| json!(a)).collect();
        plan.final_report
    } else {
        let initial = Box::pin(diagnostics::run_local_doctor_with_core(state, core)).await;
        let is_entware = crate::platform::is_entware();
        let is_keenetic = crate::platform::is_keenetic();
        for c in crate::remediation::collect_plan_candidates(&initial) {
            let applicable = crate::remediation::lookup_fix(&c.fix_id)
                .map(|(spec, _)| {
                    crate::remediation::is_applicable_for_platform(spec, is_entware, is_keenetic)
                        && crate::remediation::is_applicable_for_edition(spec)
                })
                .unwrap_or(false);
            if c.risk_tier == crate::remediation::RiskTier::Advisory || !applicable {
                advisory_only.push(json!({
                    "finding_id": c.finding_id,
                    "severity": c.severity,
                    "title": c.finding_title,
                    "detail": c.label,
                }));
            } else if c.risk_tier == crate::remediation::RiskTier::ConfigChange {
                skipped_needs_confirmation.push(json!({
                    "fix_id": c.fix_id,
                    "label": c.label,
                    "risk_tier": c.risk_tier.as_str(),
                    "finding_id": c.finding_id,
                    "finding_title": c.finding_title,
                    "reason": "Требуется подтверждение изменения конфигурации",
                }));
            }
        }
        initial
    };

    let mut report_lines = vec![format!("=== {} ===", doc.summary)];
    for sub in &doc.subsystems {
        let name = sub.get("name").and_then(Value::as_str).unwrap_or("");
        let status = sub.get("status").and_then(Value::as_str).unwrap_or("ok");
        let detail = sub.get("detail").and_then(Value::as_str).unwrap_or("");
        let tag = if status == "ok" { "[OK]" } else { "[WARN]" };
        report_lines.push(format!("{tag} {name}: {detail}"));
    }
    #[cfg(feature = "monitoring-full")]
    if let Some(ref dp) = doc.dns_path {
        let local_cls = dp
            .local_probe
            .as_ref()
            .map(|p| p.classification.as_str())
            .unwrap_or("skipped");
        report_lines.push(format!(
            "[DNS] {} (verdict={}, probe={})",
            dp.verdict_summary_ru, dp.verdict, local_cls
        ));
    }
    if !fix_report_lines.is_empty() {
        report_lines.push("\nРезультаты восстановления:".to_string());
        report_lines.extend(fix_report_lines);
    }
    if !doc.findings.is_empty() {
        report_lines.push("\nОбнаруженные замечания:".to_string());
        for f in &doc.findings {
            report_lines.push(format!(
                "- [{}] {}: {} ({})",
                f.severity.to_uppercase(),
                f.title,
                f.detail,
                f.quick_fix_label
            ));
        }
    }
    let report_text = report_lines.join("\n");
    let (en, mode_str, enable_watchdog) = {
        let d = state.data.read().await;
        (
            d.settings.lang.eq_ignore_ascii_case("en"),
            d.settings.self_heal_mode.clone(),
            d.settings.enable_watchdog,
        )
    };
    let live = state.live.read().await.clone();
    let mut incidents = diagnostics::load_incidents();
    if incidents.len() > 20 {
        incidents = incidents.split_off(incidents.len() - 20);
    }
    let self_heal_status = json!({
        "enabled": enable_watchdog,
        "mode": mode_str,
        "watchdog_state": live.watchdog_state,
        "last_action": live.watchdog_last_action,
        "last_action_ts": live.watchdog_last_action_ts,
        "emergency_bypass_active": live.emergency_bypass_active,
        "emergency_bypass_since": live.emergency_bypass_since,
        "emergency_bypass_reason": live.emergency_bypass_reason,
        "flash_writes_1h": live.self_heal_flash_writes_1h,
        "actions_10m": live.self_heal_actions_10m,
    });
    let mut val = serde_json::to_value(&doc).unwrap_or_else(|_| json!({}));
    if let Some(obj) = val.as_object_mut() {
        obj.insert("report".to_string(), json!(report_text));
        obj.insert("issues".to_string(), json!(doc.findings.len()));
        obj.insert("fixed".to_string(), json!(fixed_count));
        obj.insert("fix_results".to_string(), json!(fix_results));
        obj.insert(
            "skipped_needs_confirmation".to_string(),
            json!(skipped_needs_confirmation),
        );
        obj.insert("advisory_only".to_string(), json!(advisory_only));
        obj.insert(
            "fixes_catalog".to_string(),
            json!(crate::remediation::catalog_json_for_current_host(en)),
        );
        obj.insert("self_heal_status".to_string(), self_heal_status);
        obj.insert("incidents".to_string(), json!(incidents));
    }
    val
}

async fn handle_fast_diag_doctor(
    rest: &[String],
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> CliExecOutput {
    if let Some(pos) = rest.iter().position(|a| a == "--status") {
        let job_id = rest.get(pos + 1).map(String::as_str).unwrap_or("");
        let now = crate::store::unix_now_u64();
        let val = if let Ok(mut map) = quick_fix_jobs().lock() {
            prune_quick_fix_jobs(&mut map, now);
            match map.get(job_id) {
                Some(entry) if entry.running => json!({
                    "success": true,
                    "running": true,
                    "job_id": job_id,
                }),
                Some(entry) => entry.result.clone().unwrap_or_else(|| {
                    json!({
                        "success": false,
                        "running": false,
                        "error": "empty job result",
                    })
                }),
                None => json!({
                    "success": false,
                    "running": false,
                    "error": "job not found",
                }),
            }
        } else {
            json!({ "success": false, "running": false, "error": "job lock poisoned" })
        };
        let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
        return (0, format!("{s}\n"), String::new());
    }

    let do_fix = rest.iter().any(|a| a == "--fix" || a == "fix");
    let allow_config = rest.iter().any(|a| a == "--allow-config");
    let is_async = rest.iter().any(|a| a == "--async");
    if is_async {
        let job_id = next_quick_fix_job_id("doc");
        let now = crate::store::unix_now_u64();
        if let Ok(mut map) = quick_fix_jobs().lock() {
            prune_quick_fix_jobs(&mut map, now);
            map.insert(
                job_id.clone(),
                QuickFixJobEntry {
                    running: true,
                    started_at: now,
                    result: None,
                },
            );
        }
        let st = Arc::clone(state);
        let cm = Arc::clone(core);
        let jid = job_id.clone();
        tokio::spawn(async move {
            let payload = Box::pin(build_doctor_payload(&st, &cm, do_fix, allow_config)).await;
            let mut wrapped = payload;
            if let Some(obj) = wrapped.as_object_mut() {
                obj.entry("success".to_string()).or_insert(json!(true));
                obj.insert("running".to_string(), json!(false));
                obj.insert("job_id".to_string(), json!(jid));
            }
            if let Ok(mut map) = quick_fix_jobs().lock()
                && let Some(entry) = map.get_mut(&jid)
            {
                entry.running = false;
                entry.result = Some(wrapped);
            }
        });
        let val = json!({
            "success": true,
            "async": true,
            "running": true,
            "job_id": job_id,
        });
        let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
        return (0, format!("{s}\n"), String::new());
    }

    let val = Box::pin(build_doctor_payload(state, core, do_fix, allow_config)).await;
    let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
    (0, format!("{s}\n"), String::new())
}

fn build_core_service_json(live: &crate::store::LiveTelemetry) -> Value {
    let core_uptime = live.core_uptime_secs.max(1);
    let core_mb = ((live.core_rss_bytes + 512 * 1024) / (1024 * 1024)).max(1);
    json!({
        "running": i32::from(live.core_running),
        "enabled": 1,
        "status": if live.core_running { "running & enabled" } else { "stopped" },
        "memory_rss_mb": if live.core_running { core_mb } else { 0 },
        "pid": live.core_pid.unwrap_or(0),
        "uptime_seconds": core_uptime,
        "uptime_pretty": format_uptime_pretty(core_uptime),
        "engine_variant": "tachyon-core",
        "engine_version": live.core_version,
    })
}

fn build_capabilities_json_from_parts(
    lang: &str,
    server_inbounds_enabled_count: usize,
    embedded_tailscale: bool,
    ui_prefs: Value,
) -> Value {
    let installed = i32::from(tachyon_core_binary_installed());
    let ext_tailscaled_running =
        embedded_tailscale && sys_info::find_running_process_by_name("tailscaled").is_some();
    let keenetic_policies = crate::platform::is_keenetic()
        && crate::platform::firewall_kind() == crate::platform::FirewallKind::Iptables;
    json!({
        "keenetic_policies": keenetic_policies,
        "keenetic_ebpf_supported": keenetic_policies.then(|| crate::net_stack::probe_ebpf_tc_support().supported),
        "tachyon_core_installed": installed,
        "tachyon_core_fptn": 0,
        "tachyon_core_tailscale": 1,
        "tachyon_core_cert_pin": 1,
        "tachyon_core_profile": "tachyon-core",
        "sing_box_tachyon_core": installed,
        "sing_box_extended": 0,
        "sing_box_tiny": 0,
        "sing_box_compressed": 0,
        "sing_box_lx": 0,
        "sing_box_fptn": 0,
        "sing_box_tailscale": 1,
        "tailscale_conflict": i32::from(ext_tailscaled_running),
        "sing_box_cert_pin": 1,
        "sing_box_profile": "tachyon-core",
        "i18n_ru_installed": 1,
        "luci_lang": lang,
        "ui_prefs": ui_prefs,
        "server_inbounds_enabled_count": server_inbounds_enabled_count,
        "tachyon_edition": crate::store::TACHYON_EDITION,
        "edition": crate::store::edition_capabilities_json(),
        "zapret_installed": 0,
        "zapret2_installed": 0,
        "byedpi_installed": 0,
        "wdtt_installed": 0,
        "olcrtc_installed": 0,
    })
}

fn build_capabilities_json(d: &crate::store::RouterStoreData, ui_prefs: Value) -> Value {
    let (_, enabled_servers) = d.preserved_servers_counts();
    let tailscale_enabled = net_stack::embedded_tailscale_enabled(d);
    build_capabilities_json_from_parts(
        &d.settings.lang,
        enabled_servers,
        tailscale_enabled,
        ui_prefs,
    )
}

fn entware_core_init_candidates(init_dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(init_dir) else {
        return Vec::new();
    };
    let mut scripts: Vec<_> = entries
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| {
            name.starts_with('S') && (name.contains("tachyon-core") || name.contains("sing-box"))
        })
        .collect();
    scripts.sort_unstable();
    scripts
}

fn build_core_health_check_payload(
    d: &crate::store::RouterStoreData,
    live: &crate::store::LiveTelemetry,
    ipv6_active: bool,
) -> Value {
    let plat = crate::platform::paths();
    let core_bin_path = plat
        .bin_dir
        .join("tachyon-core")
        .to_string_lossy()
        .into_owned();
    let core_init_path = if crate::platform::is_entware() {
        plat.init_script.to_string_lossy().into_owned()
    } else {
        "/etc/init.d/tachyon-core".to_string()
    };
    let installed = tachyon_core_binary_installed();
    let version_ok =
        installed && !live.core_version.is_empty() && live.core_version != "not installed";
    let service_exist = Path::new(&core_init_path).exists() || plat.init_script.exists();
    let mut missing_ports: Vec<String> = Vec::new();
    let mut active_ports: Vec<String> = Vec::new();
    let cfg_raw = std::env::var("TACHYON_CORE_CONFIG_PATH")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .into_iter()
        .chain(
            crate::core_mgr::CoreManager::candidate_runtime_core_config_paths(
                &d.settings.core_config_path,
            ),
        )
        .find_map(|p| {
            std::fs::read_to_string(p)
                .ok()
                .and_then(|s| crate::yaml_codec::parse_json_or_yaml(&s))
        });
    if let Some(inbounds) = cfg_raw
        .as_ref()
        .and_then(|v| v.get("inbounds").or_else(|| v.get("listeners")))
        .and_then(Value::as_array)
    {
        for ib in inbounds {
            let ib_type = ib.get("type").and_then(Value::as_str).unwrap_or("");
            let ib_tag = crate::yaml_codec::extract_inbound_tag(ib);
            let port = crate::yaml_codec::extract_inbound_port(ib).unwrap_or(0);
            if ib_type == "tun" || ib_tag == "tun-in" {
                let tun_if = ib
                    .get("interface_name")
                    .and_then(Value::as_str)
                    .unwrap_or("tun0");
                if cfg!(target_os = "linux")
                    && !Path::new(&format!("/sys/class/net/{tun_if}")).exists()
                {
                    missing_ports.push(tun_if.to_string());
                } else {
                    active_ports.push(tun_if.to_string());
                }
            } else if port > 0 && cfg!(target_os = "linux") {
                let listen = ib.get("listen").and_then(Value::as_str).unwrap_or("");
                let ok = if ib_tag == "dns-in" || port == 53 {
                    check_proc_port_listening("127.0.0.42", port, "udp") == 1
                        || check_proc_port_listening("0.0.0.0", port, "udp") == 1
                } else if listen.contains(':') {
                    check_proc_port_listening("::1", port, "tcp") == 1
                        || check_proc_port_listening("::", port, "tcp") == 1
                        || check_proc_port_listening("0.0.0.0", port, "tcp") == 1
                } else {
                    check_proc_port_listening("0.0.0.0", port, "tcp") == 1
                        || check_proc_port_listening("127.0.0.1", port, "tcp") == 1
                };
                if ok {
                    active_ports.push(port.to_string());
                } else if ib_tag == "tproxy6-in" {
                    if ipv6_active {
                        missing_ports.push(format!(":{port}"));
                    }
                } else if matches!(ib_tag, "dns-in" | "tproxy-in" | "client-mixed-in") {
                    missing_ports.push(format!(":{port}"));
                }
            }
        }
    } else if cfg!(target_os = "linux") {
        if check_proc_port_listening("127.0.0.42", 53, "udp") != 1
            && check_proc_port_listening("0.0.0.0", 53, "udp") != 1
        {
            missing_ports.push("127.0.0.42:53".to_string());
        } else {
            active_ports.push("53".to_string());
        }
        if d.settings.proxy_mode == "tun" {
            let tun_if = if d.settings.tun_interface.trim().is_empty() {
                "tun0"
            } else {
                d.settings.tun_interface.trim()
            };
            if !Path::new(&format!("/sys/class/net/{tun_if}")).exists() {
                missing_ports.push(tun_if.to_string());
            } else {
                active_ports.push(tun_if.to_string());
            }
        } else if check_proc_port_listening("0.0.0.0", 1602, "tcp") != 1 {
            missing_ports.push("0.0.0.0:1602".to_string());
        } else {
            active_ports.push("1602".to_string());
        }
    }
    let ports_listening = if cfg!(target_os = "linux") {
        missing_ports.is_empty()
    } else {
        live.core_running
    };
    let mut listen_ports_str = if active_ports.is_empty() {
        "53, 1602, 9090".to_string()
    } else {
        active_ports.join(", ")
    };
    if !missing_ports.is_empty() {
        listen_ports_str.push_str(&format!(" (missing: {})", missing_ports.join(", ")));
    }
    let mut init_candidates = Vec::new();
    let autostart_disabled = if crate::platform::is_entware() {
        init_candidates = plat
            .init_script
            .parent()
            .map(entware_core_init_candidates)
            .unwrap_or_default();
        init_candidates.is_empty()
    } else {
        !std::fs::read_dir("/etc/rc.d")
            .ok()
            .map(|rd| {
                rd.flatten()
                    .any(|e| e.file_name().to_string_lossy().ends_with("tachyon-core"))
            })
            .unwrap_or(false)
    };
    json!({
        "tachyon_core_installed": i32::from(installed),
        "tachyon_core_version_ok": i32::from(version_ok),
        "tachyon_core_service_exist": i32::from(service_exist),
        "tachyon_core_autostart_disabled": i32::from(autostart_disabled),
        "tachyon_core_init_candidates": init_candidates,
        "tachyon_core_process_running": i32::from(live.core_running),
        "tachyon_core_ports_listening": i32::from(ports_listening),
        "tachyon_core_tailscale": 1,
        "tachyon_core_fptn": 0,
        "tachyon_core_cert_pin": 1,
        "tachyon_core_version": live.core_version,
        "tachyon_core_bin_path": core_bin_path,
        "tachyon_core_init_path": core_init_path,
        "tachyon_core_listen_ports": listen_ports_str,
        "sing_box_installed": i32::from(installed),
        "sing_box_version_ok": i32::from(version_ok),
        "sing_box_service_exist": i32::from(service_exist),
        "sing_box_autostart_disabled": i32::from(autostart_disabled),
        "sing_box_process_running": i32::from(live.core_running),
        "sing_box_ports_listening": i32::from(ports_listening),
        "sing_box_tachyon_core": i32::from(installed),
        "sing_box_extended": 0,
        "sing_box_cert_pin": 1,
        "sing_box_version": live.core_version,
        "sing_box_bin_path": core_bin_path,
        "sing_box_init_path": core_init_path,
        "sing_box_listen_ports": listen_ports_str,
    })
}

fn collect_active_subscription_jobs_in_dir(jobs_dir: &Path, now_secs: u64) -> Vec<Value> {
    let mut jobs = Vec::new();
    let Ok(rd) = std::fs::read_dir(jobs_dir) else {
        return jobs;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let file_mtime = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let Ok(raw) = std::fs::read_to_string(&path) else {
            if file_mtime > 0 && now_secs.saturating_sub(file_mtime) > 3600 {
                let _ = std::fs::remove_file(&path);
            }
            continue;
        };
        let Ok(mut val) = serde_json::from_str::<Value>(&raw) else {
            if file_mtime > 0 && now_secs.saturating_sub(file_mtime) > 3600 {
                let _ = std::fs::remove_file(&path);
            }
            continue;
        };
        let started_at = val.get("started_at").and_then(Value::as_u64).unwrap_or(0);
        let ref_ts = if started_at > 0 {
            started_at
        } else {
            file_mtime
        };
        let age = if ref_ts > 0 {
            now_secs.saturating_sub(ref_ts)
        } else {
            0
        };
        if age > 3600 {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        if val.get("running").and_then(Value::as_bool) != Some(true) {
            continue;
        }
        if ref_ts > 0 && age > 900 {
            continue;
        }
        if let Some(obj) = val.as_object_mut() {
            let has_job_id = obj
                .get("job_id")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty());
            if !has_job_id && let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                obj.insert("job_id".to_string(), Value::String(stem.to_string()));
            }
        }
        jobs.push(val);
    }
    jobs.sort_by(|a, b| {
        let ja = a.get("job_id").and_then(Value::as_str).unwrap_or("");
        let jb = b.get("job_id").and_then(Value::as_str).unwrap_or("");
        ja.cmp(jb)
    });
    jobs
}

fn collect_active_subscription_jobs() -> Vec<Value> {
    let jobs_dir = crate::store::runtime_state_dir().join("subscription-jobs");
    collect_active_subscription_jobs_in_dir(&jobs_dir, crate::store::unix_now_u64())
}

fn build_preserved_full_config_json(d: &crate::store::RouterStoreData) -> Value {
    let (servers, enabled_servers) = d.preserved_servers_counts();
    let profiles = d.preserved_profiles_count();
    let schedules = d.preserved_schedules_count();
    let guest_mode_enabled = d.is_guest_mode_enabled();
    let telegram_enabled = d.is_telegram_enabled();
    let hosts_lists = d.settings.hosts_list_urls.len();
    let (warp_auto_sources, enabled_warp_auto_sources) = d.preserved_warp_auto_sources_counts();
    let total_items = servers
        + profiles
        + schedules
        + usize::from(guest_mode_enabled)
        + usize::from(telegram_enabled)
        + hosts_lists
        + warp_auto_sources;
    json!({
        "has_preserved": total_items > 0,
        "servers": servers,
        "enabled_servers": enabled_servers,
        "profiles": profiles,
        "schedules": schedules,
        "guest_mode_enabled": guest_mode_enabled,
        "telegram_enabled": telegram_enabled,
        "hosts_lists": hosts_lists,
        "warp_auto_sources": warp_auto_sources,
        "enabled_warp_auto_sources": enabled_warp_auto_sources,
    })
}

struct UiStateSnapshot {
    default_ui_mode: String,
    lite_mode: bool,
    watchdog_running: bool,
    lang: String,
    server_inbounds_enabled_count: usize,
    embedded_tailscale_enabled: bool,
    core_running: bool,
    core_edition: String,
    core_edition_mismatch: bool,
    preserved_full_config: Value,
    dns_healthy: bool,
    core_service: Value,
}

fn build_pure_rust_ui_state_blocking(snap: UiStateSnapshot) -> Value {
    let sys = sys_info::collect_host_info();
    let mut ui_prefs = read_uci_ui_prefs();
    let ui_mode = crate::store::normalize_ui_mode(
        ui_prefs
            .get("ui_mode")
            .and_then(Value::as_str)
            .unwrap_or(&snap.default_ui_mode),
    );
    let sidebar_pos = ui_prefs
        .get("sidebar_pos")
        .and_then(Value::as_str)
        .unwrap_or("left")
        .to_string();
    if let Some(obj) = ui_prefs.as_object_mut() {
        obj.insert("ui_mode".to_string(), Value::String(ui_mode));
        obj.entry("sidebar_pos".to_string())
            .or_insert_with(|| Value::String(sidebar_pos));
    }
    let daemon_uptime = sys_info::daemon_uptime_secs();
    let cpu_pct = sys_info::sample_cpu_load_percent();
    let is_entware = crate::platform::is_entware();
    let dnsmasq_json = if is_entware {
        Value::Null
    } else {
        let dnsmasq = sys_info::collect_dnsmasq_status();
        json!({
            "running": i32::from(dnsmasq.running),
            "pid": dnsmasq.pid,
            "memory_rss_mb": dnsmasq.memory_rss_mb,
            "uptime_seconds": dnsmasq.uptime_secs,
            "uptime_pretty": if dnsmasq.running { format_uptime_pretty(dnsmasq.uptime_secs) } else { String::new() },
            "local_cache_enabled": i32::from(dnsmasq.local_cache_enabled),
            "cache_size": dnsmasq.cache_size
        })
    };
    let panel_mb = ((sys.panel_rss_bytes + 512 * 1024) / (1024 * 1024)).max(1);
    let capabilities = build_capabilities_json_from_parts(
        &snap.lang,
        snap.server_inbounds_enabled_count,
        snap.embedded_tailscale_enabled,
        ui_prefs.clone(),
    );

    json!({
        "active_engine": "tachyon-core",
        "tachyon_edition": crate::store::TACHYON_EDITION,
        "core_edition": snap.core_edition,
        "core_edition_mismatch": snap.core_edition_mismatch,
        "preserved_full_config": snap.preserved_full_config,
        "service": {
            "tachyon": {
                "running": i32::from(snap.core_running),
                "enabled": 1,
                "status": if snap.core_running { "running & enabled" } else { "stopped" },
                "dns_configured": i32::from(snap.dns_healthy),
                "lite_mode": i32::from(snap.lite_mode),
                "pid": std::process::id(),
                "memory_rss_mb": panel_mb,
                "uptime_seconds": daemon_uptime,
                "uptime_pretty": format_uptime_pretty(daemon_uptime),
                "cpu_load_percent": cpu_pct,
                "cpu_temp_c": if sys.cpu_temp_c > 0.0 { json!(sys.cpu_temp_c) } else { Value::Null },
            },
            "tachyon_core": snap.core_service.clone(),
            "sing_box": snap.core_service,
            "dnsmasq": dnsmasq_json,
            "watchdog": {
                "running": i32::from(snap.watchdog_running),
                "pid": snap.watchdog_running.then(std::process::id),
            }
        },
        "capabilities": capabilities,
        "ui_prefs": ui_prefs,
        "actions": {
            "service": [],
            "latency": [],
            "component": crate::updater::active_component_jobs(),
            "subscription": collect_active_subscription_jobs()
        }
    })
}

async fn build_pure_rust_ui_state(state: &Arc<AppState>) -> Value {
    let manual_stop = crate::core_mgr::CoreManager::is_manual_stop_active(state);
    let snap = {
        // Canonical lock order (`data` -> `live`, matching `/api/bootstrap` and `check_core`)
        // yields a mutually consistent snapshot while holding both read guards only for microseconds.
        let d = state.data.read().await;
        let live = state.live.read().await;
        let (_, enabled_servers) = d.preserved_servers_counts();
        UiStateSnapshot {
            default_ui_mode: d.settings.ui_mode.clone(),
            lite_mode: d.settings.lite_mode,
            watchdog_running: d.settings.enable_watchdog && !manual_stop,
            lang: d.settings.lang.clone(),
            server_inbounds_enabled_count: enabled_servers,
            embedded_tailscale_enabled: net_stack::embedded_tailscale_enabled(&d),
            core_running: live.core_running,
            core_edition: if live.core_edition.is_empty() {
                "full".to_string()
            } else {
                live.core_edition.clone()
            },
            core_edition_mismatch: crate::store::HAS_SERVER_INBOUNDS
                && enabled_servers > 0
                && live.core_edition == "light",
            preserved_full_config: build_preserved_full_config_json(&d),
            dns_healthy: live.dns_healthy,
            core_service: build_core_service_json(&live),
        }
    };
    tokio::task::spawn_blocking(move || build_pure_rust_ui_state_blocking(snap))
        .await
        .unwrap_or_else(|_| json!({}))
}

fn is_binary_installed(bin: &str) -> bool {
    let trimmed = bin.trim();
    if trimmed.is_empty() {
        return false;
    }
    let p = Path::new(trimmed);
    if p.components().count() > 1 || trimmed.contains('/') || trimmed.contains('\\') {
        return p.is_file();
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            if dir.join(trimmed).is_file() {
                return true;
            }
        }
    }
    false
}

#[allow(dead_code)]
fn requires_full_json() -> Value {
    json!({
        "success": false,
        "ok": false,
        "error": "Feature requires tachyon full edition",
        "requires_full": true,
        "edition": crate::store::TACHYON_EDITION,
    })
}

fn tachyon_core_binary_installed() -> bool {
    if let Ok(env_bin) = std::env::var("TACHYON_CORE_BIN")
        && is_binary_installed(&env_bin)
    {
        return true;
    }
    let bin_name = if cfg!(windows) {
        "tachyon-core.exe"
    } else {
        "tachyon-core"
    };
    let plat_bin = crate::platform::paths()
        .bin_dir
        .join(bin_name)
        .to_string_lossy()
        .into_owned();
    is_binary_installed(&plat_bin)
        || is_binary_installed(&format!("/usr/bin/{bin_name}"))
        || is_binary_installed(&format!("data/bin/{bin_name}"))
        || is_binary_installed(&format!("../tachyon-core/target/release/{bin_name}"))
        || is_binary_installed(bin_name)
}

fn is_non_tunnel_ifname_proc(ifname: &str) -> bool {
    let lower = ifname.trim().to_ascii_lowercase();
    !lower.is_empty()
        && lower != "lo"
        && !lower.starts_with("tun")
        && !lower.starts_with("tap")
        && !lower.starts_with("tailscale")
        && !lower.starts_with("fptn")
        && !lower.starts_with("wg")
        && !lower.starts_with("awg")
        && !lower.starts_with("utun")
}

fn is_lan_ifname_proc(ifname: &str) -> bool {
    let lower = ifname.trim().to_ascii_lowercase();
    lower == "br-lan" || lower.starts_with("br-") || lower.starts_with("lan")
}

fn parse_wan6_iface_from_proc(rt6_raw: &str, if_inet6_raw: &str, wan_ipv6: &str) -> String {
    for line in rt6_raw.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() >= 10
            && cols[0] == "00000000000000000000000000000000"
            && cols[1] == "00"
            && is_non_tunnel_ifname_proc(cols[9])
        {
            return cols[9].to_string();
        }
    }
    let target_hex = wan_ipv6
        .trim()
        .parse::<std::net::Ipv6Addr>()
        .ok()
        .map(|ip| format!("{:032x}", u128::from(ip)));
    let mut fallback_global = String::new();
    for line in if_inet6_raw.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 6 || cols[0].len() != 32 {
            continue;
        }
        let ifname = cols[5];
        if !is_non_tunnel_ifname_proc(ifname) || is_lan_ifname_proc(ifname) {
            continue;
        }
        if let Some(ref hex) = target_hex
            && cols[0].eq_ignore_ascii_case(hex)
        {
            return ifname.to_string();
        }
        if fallback_global.is_empty()
            && cols[3] == "00"
            && let Ok(raw) = u128::from_str_radix(cols[0], 16)
        {
            let seg0 = (std::net::Ipv6Addr::from(raw)).segments()[0];
            if (seg0 & 0xe000) == 0x2000 {
                fallback_global = ifname.to_string();
            }
        }
    }
    fallback_global
}

async fn detect_wan6_iface(wan_ipv6: &str) -> String {
    if cfg!(windows) || cfg!(test) {
        return String::new();
    }
    let (rt6_res, if6_res) = tokio::join!(
        tokio::fs::read_to_string("/proc/net/ipv6_route"),
        tokio::fs::read_to_string("/proc/net/if_inet6"),
    );
    parse_wan6_iface_from_proc(
        &rt6_res.unwrap_or_default(),
        &if6_res.unwrap_or_default(),
        wan_ipv6,
    )
}

fn populate_system_info_network_fields(
    obj: &mut Map<String, Value>,
    d: &crate::store::RouterStoreData,
    wan_ip: &str,
    lan_ip: &str,
    wan6_cache: &crate::store::RuntimeIpv6Cache,
    wan6_iface: &str,
) {
    let lan_ipv6 = wan6_cache.lan_ipv6.first().cloned().unwrap_or_default();
    let wan_ipv6 = wan6_cache.wan_ipv6.first().cloned().unwrap_or_default();
    let wan6_prefixes = &wan6_cache.wan6_prefixes;
    let wan6_prefix = wan6_prefixes.first().cloned().unwrap_or_default();
    let wan6_available =
        wan6_cache.wan6_available || !wan_ipv6.is_empty() || !wan6_prefixes.is_empty();
    let ipv6_state = crate::store::resolve_effective_ipv6_state(&d.settings, wan6_available);
    let runtime_dns_strategy = crate::store::effective_dns_strategy(&d.settings, ipv6_state);
    let fakeip4 = if d.settings.fakeip_inet4_range.trim().is_empty() {
        "198.18.0.0/15"
    } else {
        d.settings.fakeip_inet4_range.trim()
    };
    let fakeip6 = if d.settings.fakeip_inet6_range.trim().is_empty() {
        crate::store::DEFAULT_FAKEIP_V6
    } else {
        d.settings.fakeip_inet6_range.trim()
    };

    obj.insert("wan_ip".to_string(), json!(wan_ip));
    obj.insert("lan_ip".to_string(), json!(lan_ip));
    obj.insert("wan_ipv6".to_string(), json!(wan_ipv6));
    obj.insert("lan_ipv6".to_string(), json!(lan_ipv6));
    obj.insert(
        "wan6_available".to_string(),
        json!(i32::from(wan6_available)),
    );
    obj.insert("wan6_iface".to_string(), json!(wan6_iface));
    obj.insert("wan6_prefix".to_string(), json!(wan6_prefix));
    obj.insert("wan6_pd".to_string(), json!(wan6_prefixes));
    obj.insert(
        "router_hostname".to_string(),
        json!(sys_info::read_router_hostname()),
    );
    obj.insert(
        "ipv6_effective_state".to_string(),
        json!(ipv6_state.as_str()),
    );
    obj.insert("ipv6_mode".to_string(), json!(d.settings.ipv6_mode));
    obj.insert(
        "ipv6_leak_guard".to_string(),
        json!(d.settings.ipv6_leak_guard),
    );
    obj.insert("dns_strategy".to_string(), json!(d.settings.dns_strategy));
    obj.insert(
        "runtime_dns_strategy".to_string(),
        json!(runtime_dns_strategy),
    );
    obj.insert(
        "fakeip_enabled".to_string(),
        json!(i32::from(d.settings.fakeip_enabled)),
    );
    obj.insert("fakeip_inet4_range".to_string(), json!(fakeip4));
    obj.insert("fakeip_inet6_range".to_string(), json!(fakeip6));
    obj.insert(
        "webrtc_leak_protect".to_string(),
        json!(i32::from(crate::store::effective_webrtc_leak_protect(d))),
    );
    let proxy_mode = d.settings.proxy_mode.trim();
    let inbound_mode = if proxy_mode.is_empty() {
        "tproxy"
    } else {
        proxy_mode
    };
    obj.insert("proxy_mode".to_string(), json!(inbound_mode));
    obj.insert("inbound_mode".to_string(), json!(inbound_mode));
    obj.insert("tun_stack".to_string(), json!(d.settings.tun_stack));
    obj.insert("tun_interface".to_string(), json!(d.settings.tun_interface));
    obj.insert("dns_type".to_string(), json!(d.settings.dns_type));
}

async fn build_pure_rust_system_info(state: &Arc<AppState>) -> Value {
    let sys = sys_info::collect_host_info();
    let (core_version, core_edition) = {
        let live = state.live.read().await;
        (
            live.core_version.clone(),
            if live.core_edition.is_empty() {
                "full".to_string()
            } else {
                live.core_edition.clone()
            },
        )
    };
    let core_installed = i32::from(tachyon_core_binary_installed());
    let (ip_res, wan6_res) = tokio::join!(
        tokio::task::spawn_blocking(sys_info::detect_router_ips),
        tokio::task::spawn_blocking(crate::store::probe_wan6_runtime_state),
    );
    let (lan_ip, wan_ip) = ip_res.unwrap_or_default();
    let wan6_cache = wan6_res.unwrap_or_default();
    let wan_ipv6 = wan6_cache
        .wan_ipv6
        .first()
        .map(String::as_str)
        .unwrap_or("");
    let wan6_iface = detect_wan6_iface(wan_ipv6).await;

    let sys_info_path = crate::store::runtime_state_dir().join("system-info.json");
    let mut base = if let Ok(raw) = tokio::fs::read_to_string(&sys_info_path)
        .await
        .or(tokio::fs::read_to_string("/var/run/tachyon/system-info.json").await)
        && let Ok(parsed) = serde_json::from_str::<Value>(&raw)
    {
        parsed
    } else {
        json!({
            "tachyon_version": crate::store::TACHYON_VERSION,
            "tachyon_core_version": core_version,
            "sing_box_version": core_version,
            "tachyon_core_version": core_version,
            "active_engine": "tachyon-core",
            "tachyon_core_installed": core_installed,
            "sing_box_tachyon_core": core_installed,
            "tachyon_core_installed": core_installed,
            "openwrt_version": sys.openwrt_release,
            "device_model": sys.router_model,
            "kernel_version": sys.os,
            "arch": sys.arch,
        })
    };

    let data_dir = crate::snapshots::data_dir_for_state(state);
    let tachyon_bak = crate::snapshots::read_backup_meta(&data_dir, "tachyon");
    let core_bak = crate::snapshots::read_backup_meta(&data_dir, "tachyon-core");
    let update_channel = {
        let ch = &state.data.read().await.settings.component_update_channel;
        crate::updater::normalize_update_channel(ch)
    };
    let check_cache = crate::updater::read_component_check_cache_for(
        crate::store::TACHYON_VERSION,
        crate::store::TACHYON_COMMIT_SHA,
        Some(&core_version),
        update_channel,
    );
    let cached_for = |comp: &str| -> Option<&Value> {
        check_cache
            .get("results")
            .and_then(Value::as_array)
            .and_then(|arr| {
                arr.iter()
                    .find(|r| r.get("component").and_then(Value::as_str) == Some(comp))
            })
    };
    let core_cached = cached_for("tachyon-core")
        .or_else(|| cached_for("tachyon_core"))
        .or_else(|| cached_for("sing_box"));
    let tachyon_cached = cached_for("tachyon");

    if let Some(obj) = base.as_object_mut() {
        let tachyon_ver = crate::store::TACHYON_VERSION;
        let tachyon_latest = tachyon_cached
            .and_then(|r| r.get("latest_version").and_then(Value::as_str))
            .filter(|s| !s.is_empty())
            .unwrap_or(tachyon_ver);
        let tachyon_upd = i32::from(
            tachyon_cached
                .and_then(|r| r.get("status").and_then(Value::as_str))
                .is_some_and(crate::updater::is_update_available_status),
        );
        obj.insert("tachyon_version".to_string(), json!(tachyon_ver));
        obj.insert(
            "tachyon_commit_sha".to_string(),
            json!(crate::store::TACHYON_COMMIT_SHA),
        );
        if let Some(latest_sha) = tachyon_cached
            .and_then(|r| r.get("latest_sha").and_then(Value::as_str))
            .filter(|s| !s.is_empty())
        {
            obj.insert("tachyon_latest_sha".to_string(), json!(latest_sha));
        }
        obj.insert("tachyon_latest_version".to_string(), json!(tachyon_latest));
        obj.insert("tachyon_update_available".to_string(), json!(tachyon_upd));
        obj.insert(
            "tachyon_release_url".to_string(),
            json!(
                tachyon_cached
                    .and_then(|r| r.get("release_url").and_then(Value::as_str))
                    .unwrap_or("")
            ),
        );
        obj.insert(
            "tachyon_backup_version".to_string(),
            json!(
                tachyon_bak
                    .as_ref()
                    .map(|m| m.version.as_str())
                    .unwrap_or("")
            ),
        );
        obj.insert(
            "tachyon_backup_time".to_string(),
            json!(tachyon_bak.as_ref().map(|m| m.backed_up_at).unwrap_or(0)),
        );
        let core_latest = core_cached
            .and_then(|r| r.get("latest_version").and_then(Value::as_str))
            .filter(|s| !s.is_empty())
            .unwrap_or(&core_version);
        let core_upd = i32::from(
            core_cached
                .and_then(|r| r.get("status").and_then(Value::as_str))
                .is_some_and(crate::updater::is_update_available_status),
        );
        let core_release_url = core_cached
            .and_then(|r| r.get("release_url").and_then(Value::as_str))
            .unwrap_or("https://github.com/Dushnilin/tachyon-core/releases");
        let core_backup_ver = core_bak.as_ref().map(|m| m.version.as_str()).unwrap_or("");
        let core_backup_time = core_bak.as_ref().map(|m| m.backed_up_at).unwrap_or(0);
        obj.insert("tachyon_core_version".to_string(), json!(core_version));
        obj.insert(
            "tachyon_core_latest_version".to_string(),
            json!(core_latest),
        );
        obj.insert("tachyon_core_update_available".to_string(), json!(core_upd));
        obj.insert(
            "tachyon_core_release_url".to_string(),
            json!(core_release_url),
        );
        obj.insert(
            "tachyon_core_repo_url".to_string(),
            json!("https://github.com/Dushnilin/tachyon-core"),
        );
        obj.insert(
            "tachyon_core_backup_version".to_string(),
            json!(core_backup_ver),
        );
        obj.insert(
            "tachyon_core_backup_time".to_string(),
            json!(core_backup_time),
        );
        obj.insert("tachyon_core_installed".to_string(), json!(core_installed));
        obj.insert("tachyon_core_fptn".to_string(), json!(0));
        obj.insert("tachyon_core_tailscale".to_string(), json!(1));
        obj.insert("tachyon_core_cert_pin".to_string(), json!(1));
        obj.insert("sing_box_version".to_string(), json!(core_version));
        obj.insert("sing_box_latest_version".to_string(), json!(core_latest));
        obj.insert("sing_box_update_available".to_string(), json!(core_upd));
        obj.insert("sing_box_release_url".to_string(), json!(core_release_url));
        obj.insert(
            "sing_box_repo_url".to_string(),
            json!("https://github.com/Dushnilin/tachyon-core"),
        );
        obj.insert(
            "sing_box_backup_version".to_string(),
            json!(core_backup_ver),
        );
        obj.insert("sing_box_backup_time".to_string(), json!(core_backup_time));
        obj.insert("active_engine".to_string(), json!("tachyon-core"));
        obj.insert("sing_box_tachyon_core".to_string(), json!(core_installed));
        obj.insert("tachyon_core_installed".to_string(), json!(core_installed));
        obj.insert("sing_box_extended".to_string(), json!(0));
        obj.insert("sing_box_tiny".to_string(), json!(0));
        obj.insert("sing_box_compressed".to_string(), json!(0));
        obj.insert("sing_box_lx".to_string(), json!(0));
        obj.insert("zapret_installed".to_string(), json!(0));
        obj.insert("zapret2_installed".to_string(), json!(0));
        obj.insert("byedpi_installed".to_string(), json!(0));
        obj.insert("wdtt_installed".to_string(), json!(0));
        obj.insert("olcrtc_installed".to_string(), json!(0));
        #[cfg(feature = "warp-auto")]
        {
            obj.insert("warp_scanner_installed".to_string(), json!(1));
            obj.insert(
                "warp_scanner_version".to_string(),
                json!(crate::store::TACHYON_VERSION),
            );
        }
        obj.insert("ram_total_mb".to_string(), json!(sys.memory_total_mb));
        obj.insert(
            "ram_free_mb".to_string(),
            json!(sys.memory_total_mb.saturating_sub(sys.memory_used_mb)),
        );
        {
            // Read-lock only for the sync field fill; the whole store is never cloned.
            let d = state.data.read().await;
            let (_, enabled_servers) = d.preserved_servers_counts();
            obj.insert(
                "tachyon_edition".to_string(),
                json!(crate::store::TACHYON_EDITION),
            );
            obj.insert(
                "router_name".to_string(),
                json!(d.effective_custom_router_name()),
            );
            obj.insert(
                "component_update_channel".to_string(),
                json!(update_channel),
            );
            obj.insert("core_edition".to_string(), json!(core_edition));
            obj.insert(
                "core_edition_mismatch".to_string(),
                json!(
                    crate::store::HAS_SERVER_INBOUNDS
                        && enabled_servers > 0
                        && core_edition == "light"
                ),
            );
            obj.insert(
                "preserved_full_config".to_string(),
                build_preserved_full_config_json(&d),
            );
            obj.insert(
                "capabilities".to_string(),
                crate::store::edition_capabilities_json(),
            );
            populate_system_info_network_fields(
                obj,
                &d,
                &wan_ip,
                &lan_ip,
                &wan6_cache,
                &wan6_iface,
            );
        }
        let quarantined_sections = crate::core_mgr::CoreManager::read_section_errors();
        obj.insert(
            "quarantined_sections_count".to_string(),
            json!(quarantined_sections.len()),
        );
        obj.insert(
            "quarantined_sections".to_string(),
            json!(quarantined_sections),
        );
        for removed in [
            "zapret",
            "zapret2",
            "byedpi",
            "wdtt",
            "olcrtc",
            "tailscale",
            "fptn",
        ] {
            obj.insert(format!("show_component_{removed}"), json!(0));
            obj.insert(format!("{removed}_installed"), json!(0));
        }
    }
    base
}

fn is_safe_sub_job_id(id: &str) -> bool {
    let trimmed = id.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 64
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

fn collect_section_sources_with_owner<'a>(
    store: &'a crate::store::RouterStoreData,
    section: &str,
) -> Vec<(String, &'a crate::store::OutboundSource, bool)> {
    let mut seen: std::collections::HashSet<(String, &str)> = std::collections::HashSet::new();
    let mut seen_global: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut result = Vec::new();
    let include_all = section.is_empty() || section == "all" || section == "_sources";

    let source_by_id: std::collections::HashMap<&str, &'a crate::store::OutboundSource> = store
        .outbound_sources
        .iter()
        .map(|s| (s.id.as_str(), s))
        .collect();
    let group_by_id: std::collections::HashMap<&str, &'a crate::store::OutboundGroup> = store
        .outbound_groups
        .iter()
        .map(|g| (g.id.as_str(), g))
        .collect();
    let bal_by_id: std::collections::HashMap<&str, &'a crate::store::BalancerConfig> =
        store.balancers.iter().map(|b| (b.id.as_str(), b)).collect();
    let sec_by_id: std::collections::HashMap<&str, &'a crate::store::RoutingSection> =
        store.sections.iter().map(|s| (s.id.as_str(), s)).collect();

    fn push_source<'a>(
        owner_sec: &str,
        src: &'a crate::store::OutboundSource,
        sec_hidden: bool,
        seen: &mut std::collections::HashSet<(String, &'a str)>,
        seen_global: &mut std::collections::HashSet<&'a str>,
        result: &mut Vec<(String, &'a crate::store::OutboundSource, bool)>,
    ) {
        if seen.insert((owner_sec.to_string(), src.id.as_str())) {
            seen_global.insert(src.id.as_str());
            result.push((owner_sec.to_string(), src, src.hidden || sec_hidden));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_group<'a>(
        owner_sec: &str,
        gref: &str,
        sec_hidden: bool,
        store: &'a crate::store::RouterStoreData,
        group_by_id: &std::collections::HashMap<&str, &'a crate::store::OutboundGroup>,
        source_by_id: &std::collections::HashMap<&str, &'a crate::store::OutboundSource>,
        seen: &mut std::collections::HashSet<(String, &'a str)>,
        seen_global: &mut std::collections::HashSet<&'a str>,
        result: &mut Vec<(String, &'a crate::store::OutboundSource, bool)>,
    ) {
        let Some(grp) = group_by_id.get(gref).copied() else {
            return;
        };
        if !grp.enabled {
            return;
        }
        let is_wildcard = grp.source_refs.iter().any(|r| r.trim() == "*")
            || (grp.source_refs.is_empty()
                && grp.primary_refs.is_empty()
                && grp.backup_refs.is_empty());
        if is_wildcard {
            for src in store.outbound_sources.iter().filter(|src| src.enabled) {
                push_source(owner_sec, src, sec_hidden, seen, seen_global, result);
            }
        }
        for sref in grp
            .source_refs
            .iter()
            .chain(grp.primary_refs.iter())
            .chain(grp.backup_refs.iter())
        {
            if let Some(src) = source_by_id.get(sref.as_str()).copied() {
                push_source(owner_sec, src, sec_hidden, seen, seen_global, result);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_sec<'a>(
        owner_sec: &str,
        sec: &'a crate::store::RoutingSection,
        depth: usize,
        visited: &mut std::collections::HashSet<&'a str>,
        store: &'a crate::store::RouterStoreData,
        source_by_id: &std::collections::HashMap<&str, &'a crate::store::OutboundSource>,
        group_by_id: &std::collections::HashMap<&str, &'a crate::store::OutboundGroup>,
        bal_by_id: &std::collections::HashMap<&str, &'a crate::store::BalancerConfig>,
        sec_by_id: &std::collections::HashMap<&str, &'a crate::store::RoutingSection>,
        seen: &mut std::collections::HashSet<(String, &'a str)>,
        seen_global: &mut std::collections::HashSet<&'a str>,
        result: &mut Vec<(String, &'a crate::store::OutboundSource, bool)>,
    ) {
        if depth > 8 || !visited.insert(sec.id.as_str()) {
            return;
        }
        let before = result.len();
        for sref in &sec.outbound_source_refs {
            if let Some(src) = source_by_id.get(sref.as_str()).copied() {
                push_source(owner_sec, src, sec.hidden, seen, seen_global, result);
            }
        }
        for gref in std::iter::once(&sec.outbound_group_ref)
            .chain(sec.outbound_group_refs.iter())
            .chain(sec.outbound_group_levels.iter())
        {
            if !gref.is_empty() {
                collect_group(
                    owner_sec,
                    gref.as_str(),
                    sec.hidden,
                    store,
                    group_by_id,
                    source_by_id,
                    seen,
                    seen_global,
                    result,
                );
                if let Some(src) = source_by_id.get(gref.as_str()).copied() {
                    push_source(owner_sec, src, sec.hidden, seen, seen_global, result);
                }
            }
        }
        for bref in &sec.balancer_refs {
            if let Some(bal) = bal_by_id.get(bref.as_str()).copied() {
                for tok in bal
                    .outbound_group_levels
                    .iter()
                    .chain(bal.balancer_pool.iter())
                {
                    let t = tok.trim();
                    if t.is_empty() {
                        continue;
                    }
                    collect_group(
                        owner_sec,
                        t,
                        sec.hidden,
                        store,
                        group_by_id,
                        source_by_id,
                        seen,
                        seen_global,
                        result,
                    );
                    if let Some(src) = source_by_id.get(t).copied() {
                        push_source(owner_sec, src, sec.hidden, seen, seen_global, result);
                    }
                }
            }
        }
        for sub_ref in &sec.section_refs {
            let trimmed = sub_ref.trim();
            if let Some(child_sec) = sec_by_id.get(trimmed).copied() {
                collect_sec(
                    owner_sec,
                    child_sec,
                    depth + 1,
                    visited,
                    store,
                    source_by_id,
                    group_by_id,
                    bal_by_id,
                    sec_by_id,
                    seen,
                    seen_global,
                    result,
                );
            } else if group_by_id.contains_key(trimmed) {
                collect_group(
                    owner_sec,
                    trimmed,
                    sec.hidden,
                    store,
                    group_by_id,
                    source_by_id,
                    seen,
                    seen_global,
                    result,
                );
            } else if let Some(src) = source_by_id.get(trimmed).copied() {
                push_source(owner_sec, src, sec.hidden, seen, seen_global, result);
            }
        }
        // Proxy/group section with no explicit refs falls back to the enabled source pool
        if depth == 0
            && result.len() == before
            && (matches!(
                sec.connection_type.as_str(),
                "proxy" | "group" | "auto" | "urltest" | "selector"
            ) || (sec.connection_type.is_empty()
                && matches!(sec.action.as_str(), "proxy" | "connection")))
            && sec.outbound_source_refs.is_empty()
            && sec.outbound_group_ref.is_empty()
            && sec.outbound_group_refs.is_empty()
            && sec.section_refs.is_empty()
        {
            for src in &store.outbound_sources {
                if src.enabled {
                    push_source(owner_sec, src, sec.hidden, seen, seen_global, result);
                }
            }
        }
    }

    let exact_match = !include_all && store.sections.iter().any(|s| s.id == section);
    for sec in &store.sections {
        let sec_matches = include_all
            || if exact_match {
                sec.id == section
            } else {
                sec.id.eq_ignore_ascii_case(section)
            };
        if !sec_matches {
            continue;
        }
        let mut visited = std::collections::HashSet::new();
        collect_sec(
            &sec.id,
            sec,
            0,
            &mut visited,
            store,
            &source_by_id,
            &group_by_id,
            &bal_by_id,
            &sec_by_id,
            &mut seen,
            &mut seen_global,
            &mut result,
        );
    }

    if include_all {
        let fallback_sec = store
            .sections
            .first()
            .map(|s| s.id.clone())
            .unwrap_or_else(|| "Main".to_string());
        for src in &store.outbound_sources {
            if seen_global.insert(src.id.as_str()) {
                result.push((fallback_sec.clone(), src, src.hidden));
            }
        }
    }
    result
}

fn parse_openwrt_network_interface_proto(network_uci: &str, iface_name: &str) -> Option<String> {
    let target = iface_name.trim();
    if target.is_empty() {
        return None;
    }

    let unquote = |s: &str| -> String {
        s.trim()
            .trim_matches(|c| c == '\'' || c == '"')
            .trim()
            .to_string()
    };
    let normalize_proto = |raw: &str| -> Option<String> {
        let lower = raw.trim().to_ascii_lowercase();
        if lower.is_empty() {
            return None;
        }
        if lower.contains("amnezia") || lower == "awg" {
            Some("amneziawg".to_string())
        } else if lower.contains("wireguard") || lower == "wg" {
            Some("wireguard".to_string())
        } else if lower.contains("openvpn") || lower == "ovpn" {
            Some("openvpn".to_string())
        } else if lower.contains("tailscale") {
            Some("tailscale".to_string())
        } else {
            None
        }
    };

    let mut cur_name = String::new();
    let mut cur_device = String::new();
    let mut cur_proto = String::new();

    let flush_stanza = |sec_name: &str, sec_dev: &str, sec_proto: &str| -> Option<String> {
        if sec_name.eq_ignore_ascii_case(target)
            || (!sec_dev.is_empty() && sec_dev.eq_ignore_ascii_case(target))
        {
            return normalize_proto(sec_proto);
        }
        None
    };

    for line in network_uci.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("config ") {
            if !cur_name.is_empty()
                && let Some(found) = flush_stanza(&cur_name, &cur_device, &cur_proto)
            {
                return Some(found);
            }
            cur_name.clear();
            cur_device.clear();
            cur_proto.clear();
            let rest_trimmed = rest.trim();
            if let Some(after_iface) = rest_trimmed.strip_prefix("interface") {
                cur_name = unquote(after_iface);
            }
            continue;
        }
        if cur_name.is_empty() {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("option ") {
            let mut parts = rest.trim().splitn(2, char::is_whitespace);
            let key = parts.next().unwrap_or("").trim();
            let val = unquote(parts.next().unwrap_or(""));
            if key == "proto" {
                cur_proto = val;
            } else if key == "device" || key == "ifname" {
                cur_device = val;
            }
        }
    }

    if !cur_name.is_empty() {
        return flush_stanza(&cur_name, &cur_device, &cur_proto);
    }
    None
}

fn detect_openwrt_interface_protocol(iface_name: &str) -> String {
    let trimmed = iface_name.trim();
    if !trimmed.is_empty()
        && !crate::platform::is_entware()
        && let Ok(net_cfg) = std::fs::read_to_string("/etc/config/network")
        && let Some(proto) = parse_openwrt_network_interface_proto(&net_cfg, trimmed)
    {
        return proto;
    }

    let lc = trimmed.to_ascii_lowercase();
    if lc == "tailscale0" || lc.starts_with("tailscale") {
        "tailscale".to_string()
    } else if lc.starts_with("awg") {
        "amneziawg".to_string()
    } else if lc.starts_with("wg") {
        "wireguard".to_string()
    } else if lc.starts_with("ovpn") {
        "openvpn".to_string()
    } else {
        "interface".to_string()
    }
}

fn compute_stability_event_counters(
    events: &[crate::store::EventRecord],
) -> (usize, usize, usize, usize, usize) {
    let mut watchdog_restarts = 0usize;
    let mut engine_crashes = 0usize;
    let mut wan_flaps = 0usize;
    let mut dns_failovers = 0usize;
    let mut config_rollbacks = 0usize;

    for e in events {
        let sub_lc = e.subsystem.to_ascii_lowercase();
        let lvl_lc = e.level.to_ascii_lowercase();
        let msg_lc = e.message.to_ascii_lowercase();

        if sub_lc == "watchdog" {
            let is_wan_msg = msg_lc.contains("wan unreachable")
                || msg_lc.contains("wan_down")
                || msg_lc.contains("wan flap");
            if is_wan_msg {
                wan_flaps += 1;
            }
            if !msg_lc.contains("suppressing")
                && !msg_lc.contains("rollback failed")
                && (msg_lc.contains("watchdog action executed:")
                    || msg_lc.contains("restart")
                    || msg_lc.contains("reload")
                    || msg_lc.contains("rollback"))
            {
                watchdog_restarts += 1;
            }
            if msg_lc.contains("dns_failover")
                || msg_lc.contains("dns failover")
                || msg_lc.contains("l1_dns")
            {
                dns_failovers += 1;
            }
        } else if sub_lc == "dns"
            && (msg_lc.contains("dns_failover") || msg_lc.contains("dns failover"))
        {
            dns_failovers += 1;
        }

        if lvl_lc == "error"
            && (sub_lc == "core" || sub_lc == "core_mgr" || msg_lc.contains("tachyon-core"))
        {
            engine_crashes += 1;
        }

        if sub_lc == "rollback"
            || (msg_lc.contains("rollback") && !msg_lc.contains("rollback failed"))
        {
            config_rollbacks += 1;
        }
    }

    (
        watchdog_restarts,
        engine_crashes,
        wan_flaps,
        dns_failovers,
        config_rollbacks,
    )
}

fn lookup_uri_by_tag<'a>(
    uri_by_tag: &'a std::collections::HashMap<String, String>,
    tag: &str,
) -> Option<&'a str> {
    if let Some(exact) = uri_by_tag.get(tag) {
        return Some(exact.as_str());
    }
    let mut cur = tag;
    while let Some((base, suffix)) = cur.rsplit_once('-') {
        if suffix.is_empty() || !suffix.bytes().all(|b| b.is_ascii_digit()) {
            break;
        }
        if let Some(found) = uri_by_tag.get(base) {
            return Some(found.as_str());
        }
        cur = base;
    }
    None
}

fn build_outbound_metadata_and_links(
    store: &crate::store::RouterStoreData,
    section: &str,
    include_links: bool,
) -> (Value, Map<String, Value>, Map<String, Value>) {
    let prepared = crate::config_gen::PreparedSources::build(store);
    build_outbound_metadata_and_links_with_prepared(store, section, include_links, &prepared)
}

/// Classify WireGuard-family outbounds into canonical protocol id and display label
/// without guessing AmneziaWG versions when none were configured or detected.
pub(crate) fn classify_wireguard_family_protocol(
    src: &crate::store::OutboundSource,
    out_val: &Value,
) -> (&'static str, String) {
    let has_v31 = out_val.get("random_trailers").and_then(Value::as_bool) == Some(true)
        || out_val.get("disable_cookies").and_then(Value::as_bool) == Some(true)
        || [
            "rekey_after_time",
            "rekey_timeout",
            "reject_after_time",
            "keepalive_timeout",
            "max_handshake_attempts",
        ]
        .iter()
        .any(|k| out_val.get(*k).is_some_and(|v| !v.is_null()));

    let has_v30 = out_val
        .get("header_protection_key")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty())
        || out_val
            .get("content_padding_addition")
            .is_some_and(|v| !v.is_null());

    let has_any_awg = has_v31
        || has_v30
        || [
            "jc", "jmin", "jmax", "s1", "s2", "s3", "s4", "h1", "h2", "h3", "h4", "i1", "i2", "i3",
            "i4", "i5", "j1", "j2", "j3", "itime",
        ]
        .iter()
        .any(|k| out_val.get(*k).is_some_and(|v| !v.is_null()));

    let st = src.source_type.trim().to_ascii_lowercase();
    if st == "warp" {
        let label = if has_any_awg {
            "WARP (AWG)".to_string()
        } else {
            "WARP".to_string()
        };
        return ("warp", label);
    }

    if st == "awg" {
        let ver = src.awg_version.trim();
        let label = if has_v31 || ver == "3.1" {
            "AmneziaWG 3.1".to_string()
        } else if has_v30 || ver == "3.0" {
            "AmneziaWG 3.0".to_string()
        } else if !ver.is_empty() {
            format!("AmneziaWG {ver}")
        } else {
            "AmneziaWG".to_string()
        };
        return ("amneziawg", label);
    }

    if has_v31 {
        ("amneziawg", "AmneziaWG 3.1".to_string())
    } else if has_v30 {
        ("amneziawg", "AmneziaWG 3.0".to_string())
    } else if has_any_awg {
        ("amneziawg", "AmneziaWG".to_string())
    } else {
        ("wireguard", "WireGuard".to_string())
    }
}

fn build_outbound_metadata_and_links_with_prepared(
    store: &crate::store::RouterStoreData,
    section: &str,
    include_links: bool,
    prepared: &crate::config_gen::PreparedSources,
) -> (Value, Map<String, Value>, Map<String, Value>) {
    let mut names = Map::new();
    let mut countries = Map::new();
    let mut transports = Map::new();
    let mut protocols = Map::new();
    let mut protocol_labels = Map::new();
    let mut securities = Map::new();
    let mut prefixes = Map::new();
    let mut ports = Map::new();
    let mut source_ids = Map::new();
    let mut source_names = Map::new();
    let mut sources = Map::new();
    let mut hidden = Map::new();
    let mut internal_hidden = Map::new();
    let mut links = Map::new();

    let all_built = &prepared.all_built;
    let include_all = section.is_empty() || section == "all" || section == "_sources";
    let mut sub_idx_by_sec: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    let allowed_tags = if !include_all {
        store
            .sections
            .iter()
            .find(|s| s.id == section)
            .and_then(|sec| {
                crate::config_gen::resolve_section_allowed_member_tags_with_prepared(
                    store, sec, prepared,
                )
            })
    } else {
        None
    };

    for (owner_sec, src, is_hidden) in collect_section_sources_with_owner(store, section) {
        let src_label = if src.name.trim().is_empty() {
            src.id.clone()
        } else {
            src.name.clone()
        };
        let source_group = if src.source_type == "subscription" {
            if include_all {
                src.id.clone()
            } else {
                let cnt = sub_idx_by_sec.entry(owner_sec).or_insert(0);
                *cnt += 1;
                format!("sub:{}", *cnt)
            }
        } else if src.source_type == "proxy_links" {
            "manual".to_string()
        } else {
            src.id.clone()
        };

        let mut uri_by_tag: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        if include_links {
            for node in &src.cached_nodes {
                if let Some(link) = crate::config_gen::effective_node_copy_uri(node) {
                    uri_by_tag.insert(node.tag.clone(), link.clone());
                    if !src.node_prefix.trim().is_empty() {
                        uri_by_tag.insert(format!("{}{}", src.node_prefix, node.tag), link);
                    }
                }
            }
            for (idx, raw) in src.proxy_links.iter().enumerate() {
                let trimmed = raw.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    continue;
                }
                if let Some(parsed) = crate::config_gen::parse_proxy_uri(trimmed, idx) {
                    uri_by_tag
                        .entry(parsed.tag.clone())
                        .or_insert_with(|| trimmed.to_string());
                    if !src.node_prefix.trim().is_empty() {
                        uri_by_tag
                            .entry(format!("{}{}", src.node_prefix, parsed.tag))
                            .or_insert_with(|| trimmed.to_string());
                    }
                }
            }
        }

        for (tag, out_val, visible_in_selector) in
            all_built.get(&src.id).map(Vec::as_slice).unwrap_or(&[])
        {
            if let Some(ref allowed) = allowed_tags
                && !allowed.contains(tag)
            {
                continue;
            }
            if src.source_type == "interface" {
                let sname = src.name.trim();
                let friendly = if !sname.is_empty() && !sname.starts_with("iface-") {
                    sname.to_string()
                } else if !src.interface_name.trim().is_empty() {
                    src.interface_name.trim().to_string()
                } else {
                    src_label.clone()
                };
                names.entry(tag.clone()).or_insert_with(|| json!(friendly));
            } else {
                names.entry(tag.clone()).or_insert_with(|| json!(tag));
            }
            let cached_match = if src.source_type == "warp_auto" {
                src.cached_nodes.iter().find(|n| {
                    n.tag == *tag
                        || (!src.node_prefix.trim().is_empty()
                            && format!("{}{}", src.node_prefix, n.tag) == *tag)
                })
            } else {
                None
            };
            let cc = cached_match
                .map(|n| n.country.trim().to_ascii_uppercase())
                .filter(|c| !c.is_empty())
                .unwrap_or_else(|| crate::config_gen::detect_country_code(tag));
            if !cc.is_empty() {
                countries.entry(tag.clone()).or_insert_with(|| json!(cc));
            }
            if src.source_type == "interface" {
                let detected_proto = detect_openwrt_interface_protocol(&src.interface_name);
                let label = match detected_proto.as_str() {
                    "amneziawg" => "AmneziaWG",
                    "wireguard" => "WireGuard",
                    other => other,
                };
                protocols
                    .entry(tag.clone())
                    .or_insert_with(|| json!(detected_proto));
                protocol_labels
                    .entry(tag.clone())
                    .or_insert_with(|| json!(label));
            } else if let Some(node) = cached_match
                && src.source_type == "warp_auto"
            {
                let proto_label = match node.protocol.as_str() {
                    "awg20" | "awg31" => "amneziawg",
                    "masque-h2" => "masque",
                    "wg" => "wireguard",
                    other if !other.is_empty() => other,
                    _ => out_val
                        .get("type")
                        .and_then(Value::as_str)
                        .unwrap_or("warp"),
                };
                protocols
                    .entry(tag.clone())
                    .or_insert_with(|| json!(proto_label));
            } else if let Some(proto) = out_val.get("type").and_then(Value::as_str) {
                if proto == "wireguard" {
                    let (canonical, label) = classify_wireguard_family_protocol(src, out_val);
                    protocols
                        .entry(tag.clone())
                        .or_insert_with(|| json!(canonical));
                    protocol_labels
                        .entry(tag.clone())
                        .or_insert_with(|| json!(label));
                } else {
                    protocols.entry(tag.clone()).or_insert_with(|| json!(proto));
                }
            }
            if let Some(tr) = out_val.pointer("/transport/type").and_then(Value::as_str)
                && !tr.is_empty()
            {
                transports.entry(tag.clone()).or_insert_with(|| json!(tr));
            }
            if out_val
                .pointer("/tls/reality/enabled")
                .and_then(Value::as_bool)
                == Some(true)
            {
                securities
                    .entry(tag.clone())
                    .or_insert_with(|| json!("reality"));
            } else if out_val.pointer("/tls/enabled").and_then(Value::as_bool) == Some(true) {
                securities
                    .entry(tag.clone())
                    .or_insert_with(|| json!("tls"));
            }
            if !src.node_prefix.trim().is_empty() {
                prefixes
                    .entry(tag.clone())
                    .or_insert_with(|| json!(src.node_prefix));
            }
            if let Some(port) = out_val.get("server_port").and_then(Value::as_u64) {
                ports.entry(tag.clone()).or_insert_with(|| json!(port));
            }
            if let Some(raw_uri) = lookup_uri_by_tag(&uri_by_tag, tag)
                .filter(|u| crate::config_gen::is_copyable_share_uri(u))
                .map(str::to_string)
                .or_else(|| {
                    crate::config_gen::synthesize_share_uri_from_outbound_json(tag, out_val)
                })
            {
                links.insert(tag.clone(), json!(raw_uri));
            }
            source_ids.insert(tag.clone(), json!(src.id));
            source_names.insert(tag.clone(), json!(src_label));
            sources.insert(tag.clone(), json!(source_group));
            if !*visible_in_selector {
                internal_hidden.insert(tag.clone(), json!(true));
                hidden.insert(tag.clone(), json!(true));
            } else if is_hidden {
                hidden.insert(tag.clone(), json!(true));
            }
        }
    }

    let meta = json!({
        "names": names,
        "countries": countries,
        "transports": transports,
        "protocols": protocols,
        "protocol_labels": protocol_labels,
        "securities": securities,
        "prefixes": prefixes,
        "ports": ports,
        "source_ids": source_ids,
        "source_names": source_names,
        "sources": sources,
        "hidden": hidden.clone(),
        "internal_hidden": internal_hidden,
    });
    (meta, links, hidden)
}

#[derive(Clone, Hash, PartialEq, Eq)]
struct MetadataCacheKey {
    state_id: usize,
    store_gen: u64,
    kind: u8,
    section: String,
    cache_mtime_ns: u64,
}

static METADATA_JSON_CACHE: OnceLock<
    RwLock<std::collections::HashMap<MetadataCacheKey, Arc<str>>>,
> = OnceLock::new();

#[cfg(test)]
static METADATA_CACHE_REBUILDS: PortableAtomicU64 = PortableAtomicU64::new(0);

fn metadata_section_cache_mtime_ns(section: &str) -> u64 {
    let cache_dir = crate::store::runtime_state_dir().join("section-cache");
    let target = if section.is_empty() || section == "all" || section == "_sources" {
        cache_dir
    } else if !section.contains("..") && !section.contains('/') {
        cache_dir.join(format!("{section}.json"))
    } else {
        return 0;
    };
    std::fs::metadata(target)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

async fn get_metadata_cached_json(state: &AppState, kind: u8, section: &str) -> Arc<str> {
    const MAX_METADATA_CACHE_ENTRIES: usize = 128;
    let state_id = std::ptr::from_ref(state) as usize;
    let store_gen = state.store_generation();
    let cache_mtime_ns = metadata_section_cache_mtime_ns(section);
    let key = MetadataCacheKey {
        state_id,
        store_gen,
        kind,
        section: section.to_string(),
        cache_mtime_ns,
    };
    let cache = METADATA_JSON_CACHE.get_or_init(|| RwLock::new(std::collections::HashMap::new()));
    if let Ok(guard) = cache.read()
        && let Some(hit) = guard.get(&key)
    {
        return Arc::clone(hit);
    }

    let (actual_gen, serialized): (u64, Arc<str>) = {
        let d = state.data.read().await;
        let gen_now = state.store_generation();
        #[cfg(test)]
        METADATA_CACHE_REBUILDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let s = if kind == 0 {
            let val = read_pure_rust_outbound_metadata(&d, section);
            serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string())
        } else {
            let val = read_pure_rust_subscription_metadata(&d, section);
            serde_json::to_string(&val).unwrap_or_else(|_| "[]".to_string())
        };
        (gen_now, Arc::from(format!("{s}\n")))
    };

    let insert_key = MetadataCacheKey {
        state_id,
        store_gen: actual_gen,
        kind,
        section: section.to_string(),
        cache_mtime_ns: metadata_section_cache_mtime_ns(section),
    };
    if let Ok(mut guard) = cache.write() {
        guard.retain(|k, _| !(k.state_id == state_id && k.store_gen != actual_gen));
        if guard.len() >= MAX_METADATA_CACHE_ENTRIES {
            guard.clear();
        }
        guard.insert(insert_key, Arc::clone(&serialized));
    }
    serialized
}

async fn get_outbound_metadata_cached_json(state: &AppState, section: &str) -> Arc<str> {
    get_metadata_cached_json(state, 0, section).await
}

async fn get_subscription_metadata_cached_json(state: &AppState, section: &str) -> Arc<str> {
    get_metadata_cached_json(state, 1, section).await
}

fn read_pure_rust_outbound_metadata(store: &crate::store::RouterStoreData, section: &str) -> Value {
    let (mut meta_val, _, _) = build_outbound_metadata_and_links(store, section, false);
    let has_any = meta_val
        .get("names")
        .and_then(Value::as_object)
        .is_some_and(|m| !m.is_empty());
    if !has_any {
        let cache_dir_buf = crate::store::runtime_state_dir().join("section-cache");
        let cache_dir = cache_dir_buf.as_path();
        let mut files = Vec::new();
        if section.is_empty() || section == "all" {
            let sources_cache = cache_dir.join("_sources.json");
            if sources_cache.is_file() {
                files.push(sources_cache);
            } else if let Ok(rd) = std::fs::read_dir(cache_dir) {
                for entry in rd.flatten() {
                    let p = entry.path();
                    if p.extension().and_then(|e| e.to_str()) == Some("json") {
                        files.push(p);
                    }
                }
            }
        } else if !section.contains("..") && !section.contains('/') {
            let p = cache_dir.join(format!("{section}.json"));
            if p.is_file() {
                files.push(p);
            }
        }
        if let Some(dest_meta) = meta_val.as_object_mut() {
            for file in files {
                let Ok(raw) = std::fs::read_to_string(&file) else {
                    continue;
                };
                let Ok(cache) = serde_json::from_str::<Value>(&raw) else {
                    continue;
                };
                let Some(src_meta) = cache.get("outboundMetadata").and_then(Value::as_object)
                else {
                    continue;
                };
                for (field, dest_val) in dest_meta.iter_mut() {
                    if let (Some(src_map), Some(dst_map)) = (
                        src_meta.get(field).and_then(Value::as_object),
                        dest_val.as_object_mut(),
                    ) {
                        for (k, v) in src_map {
                            dst_map.insert(k.clone(), v.clone());
                        }
                    }
                }
            }
        }
    }
    meta_val
}

/// Resolve enabled routing section IDs referencing `source_id` directly or through merged subscriptions.
#[cfg(feature = "monitoring-full")]
pub(crate) fn collect_impacted_sections_for_source(
    store: &crate::store::RouterStoreData,
    source_id: &str,
) -> Vec<String> {
    if source_id.trim().is_empty() {
        return Vec::new();
    }
    let mut matching_source_ids: std::collections::HashSet<&str> =
        std::collections::HashSet::from([source_id]);
    loop {
        let mut added = false;
        for src in &store.outbound_sources {
            if !matching_source_ids.contains(src.id.as_str())
                && src
                    .merged_subscription_ids
                    .iter()
                    .any(|dep| matching_source_ids.contains(dep.as_str()))
            {
                matching_source_ids.insert(src.id.as_str());
                added = true;
            }
        }
        if !added {
            break;
        }
    }

    let mut impacted = Vec::new();
    for sec in &store.sections {
        if !sec.enabled {
            continue;
        }
        let used = collect_section_sources_with_owner(store, &sec.id)
            .into_iter()
            .any(|(_, src, _)| matching_source_ids.contains(src.id.as_str()));
        if used {
            impacted.push(sec.id.clone());
        }
    }
    impacted
}

fn append_subscription_guard_fields(
    obj: &mut Map<String, Value>,
    src: &crate::store::OutboundSource,
) {
    if !src.sub_last_error.is_empty() {
        obj.insert("lastError".into(), json!(src.sub_last_error));
    }
    if !src.sub_guard_status.is_empty() {
        obj.insert("guardStatus".into(), json!(src.sub_guard_status));
    }
    if !src.sub_guard_reason.is_empty() {
        obj.insert("guardReason".into(), json!(src.sub_guard_reason));
    }
    #[cfg(feature = "monitoring-full")]
    if !src.sub_impacted_sections.is_empty() {
        obj.insert("impactedSections".into(), json!(src.sub_impacted_sections));
    }
}

fn read_pure_rust_subscription_metadata(
    store: &crate::store::RouterStoreData,
    section: &str,
) -> Value {
    read_pure_rust_subscription_metadata_with_prepared(store, section, None)
}

fn read_pure_rust_subscription_metadata_with_prepared(
    store: &crate::store::RouterStoreData,
    section: &str,
    prepared: Option<&crate::config_gen::PreparedSources>,
) -> Value {
    if section.contains("..") || section.contains('/') {
        return json!([]);
    }

    let owned_prepared = if prepared.is_none()
        && store
            .outbound_sources
            .iter()
            .any(|s| !s.merged_subscription_ids.is_empty())
    {
        Some(crate::config_gen::PreparedSources::build(store))
    } else {
        None
    };
    let effective_prepared = prepared.or(owned_prepared.as_ref());

    let mut items: Vec<Value> = Vec::new();
    let mut sub_idx_by_sec: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    for (owner_sec, src, is_hidden) in collect_section_sources_with_owner(store, section) {
        if src.source_type != "subscription" {
            continue;
        }
        let sec_label = if section.is_empty() || section == "all" {
            owner_sec.as_str()
        } else {
            section
        };
        let cnt = sub_idx_by_sec.entry(sec_label.to_string()).or_insert(0);
        *cnt += 1;
        let sub_idx = *cnt;
        let used = src.sub_upload_bytes.saturating_add(src.sub_download_bytes);
        let total = src.sub_total_bytes;
        let remaining = total.saturating_sub(used);
        let title = if !src.sub_title.trim().is_empty() {
            crate::store::decode_sub_header_value(&src.sub_title)
        } else if !src.name.trim().is_empty() {
            crate::store::decode_sub_header_value(&src.name)
        } else {
            src.id.clone()
        };
        let mut obj = Map::new();
        obj.insert("sourceId".into(), json!(src.id));
        obj.insert(
            "sourceSection".into(),
            json!(format!("{sec_label}-subscription-{sub_idx}")),
        );
        obj.insert("sourceIndex".into(), json!(sub_idx));
        obj.insert("title".into(), json!(title));
        if let Some(u) = src.subscription_urls.first() {
            obj.insert("url".into(), json!(u));
        }
        obj.insert("urls".into(), json!(src.subscription_urls));
        let owned_built;
        let built = if let Some(prep) = effective_prepared
            && let Some(cached) = prep.all_built.get(&src.id)
        {
            cached.as_slice()
        } else {
            owned_built = crate::config_gen::build_source_outbounds(src);
            owned_built.as_slice()
        };
        let visible_count = built.iter().filter(|(_, _, vis)| *vis).count();
        let (effective_node_count, hidden_count, total_count) =
            if !src.enabled && built.is_empty() && !src.cached_nodes.is_empty() {
                let total = src.cached_nodes.len();
                (total, 0, total)
            } else {
                let total = built.len();
                (visible_count, total.saturating_sub(visible_count), total)
            };
        obj.insert("nodeCount".into(), json!(effective_node_count));
        obj.insert("hiddenCount".into(), json!(hidden_count));
        obj.insert("totalCount".into(), json!(total_count));
        if src.last_updated_unix > 0 {
            obj.insert("updatedAt".into(), json!(src.last_updated_unix));
        }
        if src.sub_expire_unix > 0 {
            obj.insert("expire".into(), json!(src.sub_expire_unix));
        }
        obj.insert(
            "traffic".into(),
            json!({
                "upload": src.sub_upload_bytes,
                "download": src.sub_download_bytes,
                "used": used,
                "total": total,
                "remaining": remaining,
                "isUnlimited": total == 0,
            }),
        );
        if !src.sub_web_page_url.is_empty() {
            obj.insert("webPageUrl".into(), json!(src.sub_web_page_url));
        }
        if !src.sub_support_url.is_empty() {
            obj.insert("supportUrl".into(), json!(src.sub_support_url));
        }
        if !src.sub_announce.is_empty() {
            obj.insert(
                "announce".into(),
                json!(crate::store::decode_sub_header_value(&src.sub_announce)),
            );
        }
        append_subscription_guard_fields(&mut obj, src);
        if is_hidden {
            obj.insert("hidden".into(), json!(true));
        }
        items.push(Value::Object(obj));
    }

    if !items.is_empty() {
        return Value::Array(items);
    }

    if !section.is_empty() && section != "all" {
        let cache_path = crate::store::runtime_state_dir()
            .join("section-cache")
            .join(format!("{section}.json"));
        if let Ok(raw) = std::fs::read_to_string(&cache_path)
            && let Ok(cache) = serde_json::from_str::<Value>(&raw)
            && let Some(arr) = cache.get("subscriptionMetadata").and_then(Value::as_array)
            && !arr.is_empty()
        {
            return Value::Array(arr.clone());
        }
    }
    json!([])
}

/// Synchronize per-section runtime cache files in `<runtime_state_dir>/section-cache/*.json`
/// and virtual tmpfs subscription cache files in `/tmp/tachyon-core/subscriptions/Pool_<sid>-subscription-1.*`.
pub fn sync_section_cache(store: &crate::store::RouterStoreData) {
    let cache_dir = crate::store::runtime_state_dir().join("section-cache");
    let _ = std::fs::create_dir_all(&cache_dir);
    let prepared = crate::config_gen::PreparedSources::build(store);
    let mut balancer_caches =
        crate::config_gen::build_all_section_balancer_caches_with_prepared(store, &prepared);

    let mut active_files = std::collections::HashSet::new();
    for sec in &store.sections {
        if sec.id.is_empty() || sec.id.contains("..") || sec.id.contains('/') {
            continue;
        }
        let fname = format!("{}.json", sec.id);
        active_files.insert(fname.clone());
        let (outbound_meta, links, hidden) =
            build_outbound_metadata_and_links_with_prepared(store, &sec.id, true, &prepared);
        let sub_meta =
            read_pure_rust_subscription_metadata_with_prepared(store, &sec.id, Some(&prepared));
        let (urltest_groups, priority_groups) = balancer_caches
            .remove(&sec.id)
            .unwrap_or_else(|| (json!({}), json!({})));
        let payload = json!({
            "section": sec.id,
            "outboundMetadata": outbound_meta,
            "subscriptionMetadata": sub_meta,
            "links": links,
            "hiddenOutboundTags": hidden,
            "urltestGroups": urltest_groups,
            "priorityGroups": priority_groups,
        });
        let _ = crypto_gen::write_json_if_changed(cache_dir.join(fname), &payload);
    }

    // Aggregate all sources (including unassigned subscriptions/nodes) in `_sources.json`
    active_files.insert("_sources.json".to_string());
    let (all_outbound_meta, all_links, all_hidden) =
        build_outbound_metadata_and_links_with_prepared(store, "_sources", true, &prepared);
    let all_sub_meta =
        read_pure_rust_subscription_metadata_with_prepared(store, "_sources", Some(&prepared));
    let sources_payload = json!({
        "section": "_sources",
        "outboundMetadata": all_outbound_meta,
        "subscriptionMetadata": all_sub_meta,
        "links": all_links,
        "hiddenOutboundTags": all_hidden,
        "urltestGroups": json!({}),
        "priorityGroups": json!({}),
    });
    let _ = crypto_gen::write_json_if_changed(cache_dir.join("_sources.json"), &sources_payload);

    if let Ok(rd) = std::fs::read_dir(&cache_dir) {
        for entry in rd.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("json")
                && let Some(name) = path.file_name().and_then(|n| n.to_str())
                && !active_files.contains(name)
            {
                let _ = std::fs::remove_file(&path);
            }
        }
    }

    // Materialize tmpfs Pool_<sid>-subscription-1.* files for UI views without touching flash
    let all_built = &prepared.all_built;
    let sub_dir = virtual_sub_cache_dir();
    let _ = std::fs::create_dir_all(&sub_dir);
    let mut active_pool_files = std::collections::HashSet::new();
    for src in &store.outbound_sources {
        if src.source_type != "subscription"
            || src.id.is_empty()
            || src.id.contains('/')
            || src.id.contains("..")
        {
            continue;
        }
        let base = format!("Pool_{}-subscription-1", src.id);
        let mut outbounds_arr: Vec<Value> = Vec::new();
        let mut raw_links: Vec<String> = Vec::new();
        let mut link_by_tag: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        for node in &src.cached_nodes {
            if let Some(link) = crate::config_gen::effective_node_copy_uri(node) {
                raw_links.push(link.clone());
                link_by_tag.insert(node.tag.clone(), link.clone());
                if !src.node_prefix.trim().is_empty() {
                    link_by_tag.insert(format!("{}{}", src.node_prefix, node.tag), link);
                }
            }
        }
        for (idx, raw) in src.proxy_links.iter().enumerate() {
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if !raw_links.iter().any(|l| l == trimmed) {
                raw_links.push(trimmed.to_string());
            }
            if let Some(parsed) = crate::config_gen::parse_proxy_uri(trimmed, idx) {
                link_by_tag
                    .entry(parsed.tag)
                    .or_insert_with(|| trimmed.to_string());
            }
        }
        let built_slice = all_built.get(&src.id).map(Vec::as_slice).unwrap_or(&[]);
        for (tag, ob_val, visible) in built_slice {
            if !*visible {
                continue;
            }
            let mut ob_val = ob_val.clone();
            let resolved_link = lookup_uri_by_tag(&link_by_tag, tag)
                .filter(|u| crate::config_gen::is_copyable_share_uri(u))
                .map(str::to_string)
                .or_else(|| {
                    crate::config_gen::synthesize_share_uri_from_outbound_json(tag, &ob_val)
                });
            if let Some(obj) = ob_val.as_object_mut() {
                obj.entry("tag").or_insert_with(|| json!(tag));
                if let Some(lnk) = resolved_link {
                    obj.insert("share_link".into(), json!(lnk));
                }
            }
            outbounds_arr.push(ob_val);
        }
        // Preserve disabled-source preview from cached_nodes if enabled=false produced 0 outbounds
        if !src.enabled && outbounds_arr.is_empty() {
            for node in &src.cached_nodes {
                let mut ob = node.outbound_json.clone();
                let copy_uri = crate::config_gen::effective_node_copy_uri(node);
                if let Some(obj) = ob.as_object_mut() {
                    obj.entry("tag").or_insert_with(|| json!(node.tag));
                    if let Some(lnk) = copy_uri {
                        obj.insert("share_link".into(), json!(lnk));
                    } else {
                        obj.remove("share_link");
                        obj.remove("link");
                    }
                }
                outbounds_arr.push(ob);
            }
        }
        let json_name = format!("{base}.json");
        let links_name = format!("{base}.links");
        let meta_name = format!("{base}.metadata.json");
        let url_name = format!("{base}.url");

        let _ = crypto_gen::write_json_if_changed(
            sub_dir.join(&json_name),
            &json!({ "outbounds": outbounds_arr }),
        );
        active_pool_files.insert(json_name);

        let links_text = if raw_links.is_empty() {
            String::new()
        } else {
            format!("{}\n", raw_links.join("\n"))
        };
        let _ = crypto_gen::write_file_if_changed(sub_dir.join(&links_name), links_text.as_bytes());
        active_pool_files.insert(links_name);

        if let Some(first_url) = src.subscription_urls.first()
            && !first_url.trim().is_empty()
        {
            let _ = crypto_gen::write_file_if_changed(
                sub_dir.join(&url_name),
                first_url.trim().as_bytes(),
            );
            active_pool_files.insert(url_name);
        }

        let used = src.sub_upload_bytes.saturating_add(src.sub_download_bytes);
        let total = src.sub_total_bytes;
        let title = if !src.sub_title.trim().is_empty() {
            crate::store::decode_sub_header_value(&src.sub_title)
        } else if !src.name.trim().is_empty() {
            crate::store::decode_sub_header_value(&src.name)
        } else {
            src.id.clone()
        };
        let mut meta_obj = Map::new();
        meta_obj.insert("sourceId".into(), json!(src.id));
        meta_obj.insert("sourceSection".into(), json!(base));
        meta_obj.insert("title".into(), json!(title));
        if let Some(u) = src.subscription_urls.first() {
            meta_obj.insert("url".into(), json!(u));
        }
        meta_obj.insert("urls".into(), json!(src.subscription_urls));
        let visible_count = outbounds_arr.len();
        let (total_count, hidden_count) =
            if !src.enabled && built_slice.is_empty() && !src.cached_nodes.is_empty() {
                (visible_count, 0)
            } else {
                let total = built_slice.len().max(visible_count);
                (total, total.saturating_sub(visible_count))
            };
        meta_obj.insert("nodeCount".into(), json!(visible_count));
        meta_obj.insert("hiddenCount".into(), json!(hidden_count));
        meta_obj.insert("totalCount".into(), json!(total_count));
        if src.last_updated_unix > 0 {
            meta_obj.insert("updatedAt".into(), json!(src.last_updated_unix));
        }
        if src.sub_expire_unix > 0 {
            meta_obj.insert("expire".into(), json!(src.sub_expire_unix));
        }
        meta_obj.insert(
            "traffic".into(),
            json!({
                "upload": src.sub_upload_bytes,
                "download": src.sub_download_bytes,
                "used": used,
                "total": total,
                "remaining": total.saturating_sub(used),
                "isUnlimited": total == 0,
            }),
        );
        if !src.sub_web_page_url.is_empty() {
            meta_obj.insert("webPageUrl".into(), json!(src.sub_web_page_url));
        }
        if !src.sub_support_url.is_empty() {
            meta_obj.insert("supportUrl".into(), json!(src.sub_support_url));
        }
        if !src.sub_announce.is_empty() {
            meta_obj.insert(
                "announce".into(),
                json!(crate::store::decode_sub_header_value(&src.sub_announce)),
            );
        }
        append_subscription_guard_fields(&mut meta_obj, src);
        let _ =
            crypto_gen::write_json_if_changed(sub_dir.join(&meta_name), &Value::Object(meta_obj));
        active_pool_files.insert(meta_name);
    }

    if let Ok(rd) = std::fs::read_dir(&sub_dir) {
        for entry in rd.flatten() {
            let path = entry.path();
            if let Some(name) = path.file_name().and_then(|n| n.to_str())
                && name.starts_with("Pool_")
                && name.contains("-subscription-")
                && !active_pool_files.contains(name)
            {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
}

fn read_pure_rust_component_update_cache(core_ver: Option<&str>, update_channel: &str) -> Value {
    crate::updater::read_component_check_cache_for(
        crate::store::TACHYON_VERSION,
        crate::store::TACHYON_COMMIT_SHA,
        core_ver,
        update_channel,
    )
}

fn read_cached_clash_proxies(path: &Path) -> Option<String> {
    use serde::de::{Deserializer, IgnoredAny, MapAccess, Visitor};

    #[derive(serde::Deserialize)]
    struct Snapshot {
        #[serde(rename = "proxies", deserialize_with = "require_object")]
        _proxies: (),
    }

    fn require_object<'de, D: Deserializer<'de>>(de: D) -> Result<(), D::Error> {
        struct Object;

        impl<'de> Visitor<'de> for Object {
            type Value = ();

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a proxy object")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<(), M::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(())
            }
        }

        de.deserialize_map(Object)
    }

    let mut raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<Snapshot>(&raw).ok()?;
    // Preserve the validated payload and avoid allocating a second proxy tree.
    let end = raw.trim_end().strip_suffix('}')?.len();
    raw.truncate(end);
    raw.push_str(",\"tachyon_cached\":true}\n");
    Some(raw)
}

struct ClashProxiesMemCacheEntry {
    core_ptr: usize,
    cred_epoch: u64,
    store_generation: u64,
    fetched_at: std::time::Instant,
    body_with_nl: Arc<str>,
}

static CLASH_PROXIES_MEM_CACHE: OnceLock<RwLock<Option<ClashProxiesMemCacheEntry>>> =
    OnceLock::new();
static LAST_CLASH_PROXIES_DISK_WRITE_MS: PortableAtomicU64 = PortableAtomicU64::new(0);
static CLASH_PROXIES_DISK_WRITE_IN_FLIGHT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(crate) fn invalidate_clash_proxies_mem_cache() {
    if let Some(cache) = CLASH_PROXIES_MEM_CACHE.get()
        && let Ok(mut guard) = cache.write()
    {
        *guard = None;
    }
}

fn monotonic_millis_since_boot_ref() -> u64 {
    static BOOT_REF: OnceLock<std::time::Instant> = OnceLock::new();
    let base = BOOT_REF.get_or_init(std::time::Instant::now);
    u64::try_from(base.elapsed().as_millis()).unwrap_or(u64::MAX)
}

async fn fetch_clash_proxies_cached_raw(core: &Arc<CoreManager>) -> Option<Arc<str>> {
    const PROXIES_MEM_TTL: Duration = Duration::from_millis(800);
    const PROXIES_DISK_WRITE_INTERVAL_MS: u64 = 5000;

    let core_ptr = Arc::as_ptr(core) as usize;
    let cred_epoch = CoreManager::clash_cred_epoch();
    let store_gen = core.state.store_generation();
    let cache = CLASH_PROXIES_MEM_CACHE.get_or_init(|| RwLock::new(None));
    if let Ok(guard) = cache.read()
        && let Some(entry) = guard.as_ref()
        && entry.core_ptr == core_ptr
        && entry.cred_epoch == cred_epoch
        && entry.store_generation == store_gen
        && entry.fetched_at.elapsed() < PROXIES_MEM_TTL
    {
        return Some(Arc::clone(&entry.body_with_nl));
    }

    let raw = core.clash_request_raw("GET", "/proxies", None).await.ok()?;
    let body_with_nl: Arc<str> = Arc::from(format!("{raw}\n"));
    if let Ok(mut guard) = cache.write() {
        *guard = Some(ClashProxiesMemCacheEntry {
            core_ptr,
            cred_epoch,
            store_generation: store_gen,
            fetched_at: std::time::Instant::now(),
            body_with_nl: Arc::clone(&body_with_nl),
        });
    }

    let now_ms = monotonic_millis_since_boot_ref();
    let prev_ms = LAST_CLASH_PROXIES_DISK_WRITE_MS.load(std::sync::atomic::Ordering::Acquire);
    let write_due =
        prev_ms == 0 || now_ms.saturating_sub(prev_ms) >= PROXIES_DISK_WRITE_INTERVAL_MS;
    if write_due
        && CLASH_PROXIES_DISK_WRITE_IN_FLIGHT
            .compare_exchange(
                false,
                true,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            )
            .is_ok()
    {
        LAST_CLASH_PROXIES_DISK_WRITE_MS.store(now_ms, std::sync::atomic::Ordering::Release);
        let raw_bytes = raw.into_bytes();
        let ui_state = crate::store::runtime_state_dir().join("ui-state");
        tokio::task::spawn_blocking(move || {
            let _ = std::fs::create_dir_all(&ui_state);
            let _ =
                crypto_gen::write_file_if_changed(ui_state.join("clash-proxies.json"), &raw_bytes);
            CLASH_PROXIES_DISK_WRITE_IN_FLIGHT.store(false, std::sync::atomic::Ordering::Release);
        });
    }

    Some(body_with_nl)
}

#[cfg(not(feature = "switch-history"))]
async fn handle_clash_get_switch_history(
    _rest: &[String],
    _state: &Arc<AppState>,
    _core: &Arc<CoreManager>,
) -> Option<(i32, String, String)> {
    Some((
        0,
        format!(
            "{}\n",
            json!({
                "events": [],
                "stats": Value::Null,
                "requires_full": true,
                "edition": crate::store::TACHYON_EDITION,
            })
        ),
        String::new(),
    ))
}

#[cfg(feature = "switch-history")]
async fn handle_clash_get_switch_history(
    rest: &[String],
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> Option<(i32, String, String)> {
    let limit = rest
        .get(1)
        .and_then(|arg| arg.parse().ok())
        .unwrap_or(crate::switch_history::LIMIT);
    let group = rest.get(2).map(String::as_str).unwrap_or("");
    let reason = rest.get(3).map(String::as_str).unwrap_or("");
    match crate::switch_history::recent(&crate::switch_history::path(), limit, group, reason) {
        Ok(events) => {
            let store_snap = state.data.read().await;
            let tag_map = build_telemetry_tag_display_map(&store_snap);
            let mut tag_cache: std::collections::HashMap<String, String> =
                std::collections::HashMap::new();
            let enriched: Vec<Value> = events
                .into_iter()
                .map(|ev| {
                    let mut val = serde_json::to_value(&ev).unwrap_or(Value::Null);
                    if let Some(obj) = val.as_object_mut() {
                        for (raw_key, disp_key) in [
                            ("group", "group_display_name"),
                            ("from", "from_display_name"),
                            ("to", "to_display_name"),
                            ("primary", "primary_display_name"),
                        ] {
                            if let Some(raw_val) = obj
                                .get(raw_key)
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_owned)
                            {
                                obj.insert(
                                    disp_key.to_string(),
                                    json!(resolve_telemetry_tag_cached(
                                        &raw_val,
                                        &tag_map,
                                        &store_snap,
                                        &mut tag_cache
                                    )),
                                );
                            }
                        }
                    }
                    val
                })
                .collect();
            Some((
                0,
                format!(
                    "{}\n",
                    json!({ "events": enriched, "stats": core.switch_history_stats() })
                ),
                String::new(),
            ))
        }
        Err(_) => Some((1, String::new(), "Switch history unavailable\n".to_owned())),
    }
}

async fn handle_clash_get_proxies(core: &Arc<CoreManager>) -> Option<(i32, String, String)> {
    if let Some(body_with_nl) = fetch_clash_proxies_cached_raw(core).await {
        return Some((0, body_with_nl.to_string(), String::new()));
    }
    let cached_proxies_path = crate::store::runtime_state_dir()
        .join("ui-state")
        .join("clash-proxies.json");
    if let Some(cached) = read_cached_clash_proxies(&cached_proxies_path) {
        return Some((0, cached, String::new()));
    }
    Some((0, "{\"proxies\":{}}\n".to_string(), String::new()))
}

async fn handle_clash_get_connections(
    rest: &[String],
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> Option<(i32, String, String)> {
    state.touch_telemetry_access();
    let conntrack_only = rest.get(1).map(String::as_str) == Some("conntrack");
    if !conntrack_only {
        let cache_path = crate::store::runtime_state_dir()
            .join("ui-state")
            .join("clash-connections.json");
        if let Ok(meta) = std::fs::metadata(&cache_path)
            && let Ok(mtime) = meta.modified()
            && mtime.elapsed().is_ok_and(|age| age.as_secs() < 2)
            && let Ok(cached) = std::fs::read_to_string(cache_path)
            && !cached.trim().is_empty()
            && serde_json::from_str::<Value>(&cached).is_ok()
        {
            let body = if cached.ends_with('\n') {
                cached
            } else {
                format!("{cached}\n")
            };
            return Some((0, body, String::new()));
        }
    }
    let mut ip_host_map: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    if let Ok(raw_hosts) = std::fs::read_to_string("/tmp/tachyon_dns_hosts.json")
        && let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw_hosts)
    {
        for (ip, dom) in map {
            if let Some(d) = dom.as_str()
                && !ip.is_empty()
                && !d.is_empty()
            {
                ip_host_map.insert(ip, d.to_string());
            }
        }
    }
    let (fakeip_cidr_owned, show_router_connections, infra_ips, infra_hosts) = {
        let d = state.data.read().await;
        let (ips, hosts) = collect_infra_outbound_endpoints(&d);
        (
            d.settings.fakeip_inet4_range.clone(),
            d.settings.show_router_connections,
            ips,
            hosts,
        )
    };
    let fakeip_cidr = (!fakeip_cidr_owned.trim().is_empty()).then_some(fakeip_cidr_owned.trim());
    if conntrack_only {
        let ct_conns = read_pure_rust_conntrack_connections_with_infra(
            &ip_host_map,
            &std::collections::HashSet::new(),
            &std::collections::HashSet::new(),
            fakeip_cidr,
            show_router_connections,
            &infra_ips,
            &infra_hosts,
            150,
        );
        let out = json!({ "connections": ct_conns });
        let raw =
            serde_json::to_string(&out).unwrap_or_else(|_| "{\"connections\":[]}".to_string());
        return Some((0, format!("{raw}\n"), String::new()));
    }
    if let Ok(mut val) = core.clash_request("GET", "/connections", None).await {
        if let Some(rev) = val
            .as_object_mut()
            .and_then(|o| o.remove("reverseDns"))
            .and_then(|v| v.as_object().cloned())
        {
            for (ip, dom) in rev {
                if let Some(d) = dom.as_str()
                    && !ip.is_empty()
                    && !d.is_empty()
                {
                    ip_host_map.insert(ip, d.to_string());
                }
            }
        }
        let mut seen_tuples: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut seen_client_sockets: std::collections::HashSet<String> =
            std::collections::HashSet::new();
        if let Some(conns) = val.get_mut("connections").and_then(Value::as_array_mut) {
            filter_core_connections_array(conns, show_router_connections, &infra_ips, &infra_hosts);
            for c in conns.iter_mut() {
                if let Some(obj) = c.as_object_mut() {
                    obj.entry("dataSource".to_string())
                        .or_insert_with(|| json!("core"));
                    if let Some(meta) = obj.get_mut("metadata").and_then(Value::as_object_mut) {
                        let proto = meta
                            .get("network")
                            .and_then(Value::as_str)
                            .unwrap_or("tcp")
                            .to_ascii_lowercase();
                        let src = meta
                            .get("sourceIP")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let sport = meta
                            .get("sourcePort")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let dst = meta
                            .get("destinationIP")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let dport = meta
                            .get("destinationPort")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        if !src.is_empty() && !dst.is_empty() {
                            seen_tuples.insert(format!("{proto}|{src}|{sport}|{dst}|{dport}"));
                        }
                        // Only match by 4-tuple (omitting destinationIP) when core left destinationIP empty;
                        // symmetric/full-cone UDP flows can share (src, sport, dport) across multiple dst IPs.
                        if dst.is_empty()
                            && !src.is_empty()
                            && !sport.is_empty()
                            && !dport.is_empty()
                        {
                            seen_client_sockets.insert(format!("{proto}|{src}|{sport}|{dport}"));
                        }
                        let cur_host = meta.get("host").and_then(Value::as_str).unwrap_or("");
                        if cur_host.is_empty()
                            && let Some(resolved) = ip_host_map.get(&dst)
                        {
                            meta.insert("host".to_string(), json!(resolved));
                        } else if !cur_host.is_empty() && !dst.is_empty() {
                            ip_host_map
                                .entry(dst)
                                .or_insert_with(|| cur_host.to_string());
                        }
                    }
                }
            }
            let ct_conns = read_pure_rust_conntrack_connections_with_infra(
                &ip_host_map,
                &seen_tuples,
                &seen_client_sockets,
                fakeip_cidr,
                show_router_connections,
                &infra_ips,
                &infra_hosts,
                120,
            );
            conns.extend(ct_conns);
        }
        let mut raw =
            serde_json::to_string(&val).unwrap_or_else(|_| "{\"connections\":[]}".to_string());
        if raw.len() > 56_000 {
            if let Some(conns) = val.get_mut("connections").and_then(Value::as_array_mut) {
                for c in conns.iter_mut() {
                    if let Some(obj) = c.as_object_mut()
                        && let Some(rule_str) = obj.get("rule").and_then(Value::as_str)
                        && rule_str.len() > 96
                    {
                        let short = if let Some(pos) = rule_str.rfind(" => ") {
                            format!("...{}", &rule_str[pos..])
                        } else {
                            rule_str.chars().take(96).collect()
                        };
                        obj.insert("rule".to_string(), json!(short));
                    }
                }
            }
            loop {
                let candidate = serde_json::to_string(&val).unwrap_or_default();
                if candidate.len() <= 56_000 {
                    raw = candidate;
                    break;
                }
                let Some(conns) = val.get_mut("connections").and_then(Value::as_array_mut) else {
                    break;
                };
                if conns.len() <= 20 {
                    raw = candidate;
                    break;
                }
                let new_len = ((conns.len() * 3) / 4).max(20);
                conns.truncate(new_len);
            }
        }
        let ui_dir = crate::store::runtime_state_dir().join("ui-state");
        let _ = std::fs::create_dir_all(&ui_dir);
        let _ = crypto_gen::write_file_if_changed(
            ui_dir.join("clash-connections.json"),
            raw.as_bytes(),
        );
        return Some((0, format!("{raw}\n"), String::new()));
    }
    if let Ok(cached) = std::fs::read_to_string(
        crate::store::runtime_state_dir()
            .join("ui-state")
            .join("clash-connections.json"),
    ) && !cached.trim().is_empty()
    {
        return Some((0, format!("{}\n", cached.trim()), String::new()));
    }
    let ct_conns = read_pure_rust_conntrack_connections_with_infra(
        &ip_host_map,
        &std::collections::HashSet::new(),
        &std::collections::HashSet::new(),
        fakeip_cidr,
        show_router_connections,
        &infra_ips,
        &infra_hosts,
        120,
    );
    let fallback = json!({
        "uploadTotal": 0,
        "downloadTotal": 0,
        "connections": ct_conns
    });
    let raw =
        serde_json::to_string(&fallback).unwrap_or_else(|_| "{\"connections\":[]}".to_string());
    Some((0, format!("{raw}\n"), String::new()))
}

async fn handle_clash_set_group_proxy(
    rest: &[String],
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> Option<(i32, String, String)> {
    Box::pin(async move {
        let group = rest.get(1).map(String::as_str).unwrap_or("");
        let proxy = rest.get(2).map(String::as_str).unwrap_or("");
        if group.is_empty() || proxy.is_empty() {
            let s = serde_json::to_string(&json!({
                "success": false,
                "error": "Missing group or proxy"
            }))
            .unwrap_or_default();
            return Some((1, format!("{s}\n"), String::new()));
        }
        #[cfg(feature = "monitoring-full")]
        let _op_guard = core.selector_op_lock.lock().await;
        let d_snap = Box::new(state.data.read().await.clone());
        let proxies_val = core.clash_request("GET", "/proxies", None).await.ok();
        let proxies_map = proxies_val
            .as_ref()
            .and_then(|v| v.get("proxies"))
            .and_then(Value::as_object);
        let mut effective_group = resolve_clash_group_for_target(&d_snap, proxies_map, group);
        if let Some(map) = proxies_map
            && let Some(entry) = map.get(&effective_group)
            && entry.get("type").and_then(Value::as_str) != Some("Selector")
        {
            let sec_match = d_snap.sections.iter().find(|s| {
                effective_group == s.id
                    || effective_group == format!("sel-{}", s.id)
                    || effective_group == format!("{}-out", s.id)
                    || effective_group.starts_with(&format!("bal-{}-", s.id))
            });
            if let Some(sec) = sec_match {
                for cand in [format!("sel-{}", sec.id), format!("{}-out", sec.id)] {
                    if map
                        .get(&cand)
                        .and_then(|v| v.get("type"))
                        .and_then(Value::as_str)
                        == Some("Selector")
                    {
                        effective_group = cand;
                        break;
                    }
                }
            }
            if map
                .get(&effective_group)
                .and_then(|v| v.get("type"))
                .and_then(Value::as_str)
                != Some("Selector")
            {
                let has_member = |entry: &Value, target: &str| {
                    entry
                        .get("all")
                        .and_then(Value::as_array)
                        .is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some(target)))
                };
                if let Some((cand, _)) = map
                    .iter()
                    .find(|(_, v)| {
                        v.get("type").and_then(Value::as_str) == Some("Selector")
                            && has_member(v, &effective_group)
                            && has_member(v, proxy)
                    })
                    .or_else(|| {
                        map.iter().find(|(_, v)| {
                            v.get("type").and_then(Value::as_str) == Some("Selector")
                                && has_member(v, proxy)
                        })
                    })
                {
                    effective_group = cand.clone();
                }
            }
        }
        let encoded = url_encode_component(&effective_group);
        let body = serde_json::to_string(&json!({ "name": proxy })).unwrap_or_default();
        if let Err(e) = core
            .clash_request("PUT", &format!("/proxies/{encoded}"), Some(&body))
            .await
        {
            let s = serde_json::to_string(&json!({
                "success": false,
                "group": effective_group,
                "error": format!("{e:#}")
            }))
            .unwrap_or_default();
            return Some((1, format!("{s}\n"), String::new()));
        }
        invalidate_clash_proxies_mem_cache();
        CoreManager::save_selector_choice(&effective_group, proxy);
        {
            let mut d = state.data.write().await;
            let base_id = group
                .strip_prefix("sel-")
                .or_else(|| group.strip_suffix("-out"))
                .unwrap_or(group);
            let mut matched_sec_id: Option<String> = None;
            if let Some(sec) = d.sections.iter_mut().find(|s| {
                s.id == group
                    || s.id == base_id
                    || format!("sel-{}", s.id) == effective_group
                    || effective_group.starts_with(&format!("bal-{}-", s.id))
            }) {
                sec.active_selected_tag = proxy.to_string();
                matched_sec_id = Some(sec.id.clone());
            }
            #[cfg(feature = "monitoring-full")]
            {
                let cancel_id = matched_sec_id.as_deref().unwrap_or(base_id);
                let _ = crate::temp_overrides::cancel_override_for_state(state, cancel_id);
            }
            let _ = matched_sec_id;
        }
        let _ = state.save().await;
        let d_updated = Box::new(state.data.read().await.clone());
        sync_from_store_to_json_and_cache(&d_updated);
        Some((0, "{\"success\":true}\n".to_string(), String::new()))
    })
    .await
}

async fn handle_clash_get_latency(
    action: &str,
    rest: &[String],
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> Option<(i32, String, String)> {
    let tag = rest.get(1).map(String::as_str).unwrap_or("");
    let timeout = rest.get(2).map(String::as_str).unwrap_or("8000");
    let url = rest
        .get(3)
        .map(String::as_str)
        .unwrap_or("https://www.gstatic.com/generate_204");
    if tag.is_empty() {
        return Some((
            1,
            "{\"success\":false,\"delay\":0,\"error\":\"Missing tag\"}\n".to_string(),
            String::new(),
        ));
    }
    let is_group = action == "get_group_latency";
    let timeout_ms = timeout
        .trim()
        .parse::<u64>()
        .unwrap_or(8000)
        .clamp(1000, 20_000);
    let encoded_url = url_encode_component(url);
    let build_delay_path = |probe_tag: &str, t_ms: u64| {
        let enc = url_encode_component(probe_tag);
        if is_group {
            format!("/group/{enc}/delay?url={encoded_url}&timeout={t_ms}")
        } else {
            format!("/proxies/{enc}/delay?url={encoded_url}&timeout={t_ms}")
        }
    };

    let mut proxies_cache: Option<Value> = None;
    let mut probed_tag = if is_group {
        proxies_cache = core.clash_request("GET", "/proxies", None).await.ok();
        let proxies_map = proxies_cache
            .as_ref()
            .and_then(|v| v.get("proxies"))
            .and_then(Value::as_object);
        let d_snap = state.data.read().await;
        resolve_clash_group_for_target(&d_snap, proxies_map, tag)
    } else {
        tag.to_string()
    };

    let primary_path = build_delay_path(&probed_tag, timeout_ms);
    let primary_res = core.clash_request("GET", &primary_path, None).await;
    let mut resolved_fallback = false;

    let mut final_res = if !is_group
        && match &primary_res {
            Err(_) => true,
            Ok(val) => !has_positive_delay_response(val),
        } {
        if proxies_cache.is_none() {
            proxies_cache = core.clash_request("GET", "/proxies", None).await.ok();
        }
        let proxies_map = proxies_cache
            .as_ref()
            .and_then(|v| v.get("proxies"))
            .and_then(Value::as_object);
        let fallback_tag = if let Some(pm) = proxies_map {
            let d_snap = state.data.read().await;
            resolve_clash_proxy_for_target(&d_snap, pm, tag)
        } else {
            None
        };
        if let Some(fallback_tag) = fallback_tag {
            probed_tag = fallback_tag;
            resolved_fallback = true;
            let fallback_path = build_delay_path(&probed_tag, timeout_ms);
            match core.clash_request("GET", &fallback_path, None).await {
                Ok(val) => Ok(val),
                Err(fallback_err) => {
                    if primary_res.is_ok() {
                        primary_res
                    } else {
                        Err(fallback_err)
                    }
                }
            }
        } else {
            primary_res
        }
    } else {
        primary_res
    };

    if is_transient_delay_probe_failure(&final_res) {
        if proxies_cache.is_none() {
            proxies_cache = core.clash_request("GET", "/proxies", None).await.ok();
        }
        let tag_exists = proxies_cache
            .as_ref()
            .and_then(|v| v.get("proxies"))
            .and_then(Value::as_object)
            .is_some_and(|pm| pm.contains_key(&probed_tag));
        if tag_exists {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            let retry_timeout_ms = timeout_ms.clamp(8000, 15_000);
            let retry_path = build_delay_path(&probed_tag, retry_timeout_ms);
            if let Ok(val) = core.clash_request("GET", &retry_path, None).await
                && (has_positive_delay_response(&val) || final_res.is_err())
            {
                final_res = Ok(val);
            }
        }
    }

    if let Ok(ref val) = final_res
        && let Some(ms) = val.get("delay").and_then(Value::as_u64)
        && ms > 0
    {
        let mut live = state.live.write().await;
        if live.node_latencies_ms.len() < crate::store::MAX_NODE_LATENCIES {
            live.node_latencies_ms.insert(
                if resolved_fallback || !probed_tag.is_empty() {
                    probed_tag.clone()
                } else {
                    tag.to_string()
                },
                ms as u32,
            );
        }
    }

    match final_res {
        Ok(val) => {
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        Err(e) => {
            let out = json!({
                "delay": 0,
                "success": false,
                "error": format!("{e:#}")
            });
            Some((
                1,
                format!("{}\n", serde_json::to_string(&out).unwrap_or_default()),
                String::new(),
            ))
        }
    }
}

async fn handle_clash_get_proxy_latencies(
    rest: &[String],
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> Option<(i32, String, String)> {
    let arg = rest.get(1).map(String::as_str).unwrap_or("Main").trim();
    let mut delays = Map::new();
    let mut probe_error: Option<String> = None;

    if arg.starts_with('[')
        && let Ok(tags) = serde_json::from_str::<Vec<String>>(arg)
    {
        let mut join_set = tokio::task::JoinSet::new();
        let sem = Arc::new(tokio::sync::Semaphore::new(8));
        for tag in tags.into_iter().filter(|t| !t.trim().is_empty()) {
            let core_c = Arc::clone(core);
            let permit_sem = Arc::clone(&sem);
            join_set.spawn(async move {
                let _permit = permit_sem.acquire().await.ok();
                let encoded = url_encode_component(&tag);
                let path = format!(
                    "/proxies/{encoded}/delay?url=https%3A%2F%2Fwww.gstatic.com%2Fgenerate_204&timeout=5000"
                );
                let ms = core_c
                    .clash_request("GET", &path, None)
                    .await
                    .ok()
                    .and_then(|v| v.get("delay").and_then(Value::as_u64));
                (tag, ms)
            });
        }
        let mut l = state.live.write().await;
        while let Some(Ok((tag, ms_opt))) = join_set.join_next().await {
            if let Some(ms) = ms_opt {
                delays.insert(tag.clone(), json!(ms));
                if l.node_latencies_ms.len() < crate::store::MAX_NODE_LATENCIES {
                    l.node_latencies_ms.insert(tag, ms as u32);
                }
            } else {
                delays.insert(tag, json!(0));
            }
        }
    } else {
        let proxies_val = core.clash_request("GET", "/proxies", None).await.ok();
        let proxies_map = proxies_val
            .as_ref()
            .and_then(|v| v.get("proxies"))
            .and_then(Value::as_object);
        let d_snap = state.data.read().await;
        let group_tag = resolve_clash_group_for_target(&d_snap, proxies_map, arg);
        let encoded_tag = url_encode_component(&group_tag);
        let path = format!(
            "/group/{encoded_tag}/delay?url=https%3A%2F%2Fwww.gstatic.com%2Fgenerate_204&timeout=5000"
        );
        match core.clash_request("GET", &path, None).await {
            Ok(val) => {
                if let Some(obj) = val.as_object() {
                    let mut l = state.live.write().await;
                    for (k, v) in obj {
                        delays.insert(k.clone(), v.clone());
                        if let Some(ms) = v.as_u64()
                            && ms > 0
                            && l.node_latencies_ms.len() < crate::store::MAX_NODE_LATENCIES
                        {
                            l.node_latencies_ms.insert(k.clone(), ms as u32);
                        }
                    }
                }
            }
            Err(e) => {
                probe_error = Some(format!("{e:#}"));
            }
        }
    }

    let count = delays.len();
    let failed = count == 0 && probe_error.is_some();
    let mut out = json!({
        "success": !failed,
        "count": count,
        "failed": failed,
        "delays": delays,
    });
    if let Some(err) = probe_error
        && let Some(obj) = out.as_object_mut()
    {
        obj.insert("error".to_string(), json!(err));
    }
    Some((
        if failed { 1 } else { 0 },
        format!("{}\n", serde_json::to_string(&out).unwrap_or_default()),
        String::new(),
    ))
}

#[cfg(feature = "monitoring-full")]
async fn handle_clash_get_temp_overrides(state: &Arc<AppState>) -> Option<(i32, String, String)> {
    let overrides = crate::temp_overrides::list_active_overrides(state).await;
    let body = serde_json::to_string(&json!({
        "success": true,
        "overrides": overrides
    }))
    .unwrap_or_else(|_| "{\"success\":true,\"overrides\":[]}".to_string());
    Some((0, format!("{body}\n"), String::new()))
}

#[cfg(feature = "monitoring-full")]
async fn handle_clash_set_temp_override(
    rest: &[String],
    core: &Arc<CoreManager>,
) -> Option<(i32, String, String)> {
    let section_id = rest.get(1).map(String::as_str).unwrap_or("").trim();
    let target_tag = rest.get(2).map(String::as_str).unwrap_or("").trim();
    let ttl_secs = match crate::temp_overrides::parse_ttl_secs_arg(rest.get(3).map(String::as_str))
    {
        Ok(v) => v,
        Err(err) => {
            let body = serde_json::to_string(&json!({
                "success": false,
                "error": err
            }))
            .unwrap_or_default();
            return Some((1, format!("{body}\n"), String::new()));
        }
    };
    let reason = rest
        .get(4)
        .map(String::as_str)
        .unwrap_or("cli_temp_override");
    match crate::temp_overrides::set_temp_override(core, section_id, target_tag, ttl_secs, reason)
        .await
    {
        Ok(view) => {
            let body = serde_json::to_string(&json!({
                "success": true,
                "override": view
            }))
            .unwrap_or_default();
            Some((0, format!("{body}\n"), String::new()))
        }
        Err(err) => {
            let body = serde_json::to_string(&json!({
                "success": false,
                "error": format!("{err:#}")
            }))
            .unwrap_or_default();
            Some((1, format!("{body}\n"), String::new()))
        }
    }
}

#[cfg(feature = "monitoring-full")]
async fn handle_clash_clear_temp_override(
    rest: &[String],
    core: &Arc<CoreManager>,
) -> Option<(i32, String, String)> {
    let section_id = rest.get(1).map(String::as_str).unwrap_or("").trim();
    if section_id.is_empty() {
        let body = serde_json::to_string(&json!({
            "success": false,
            "error": "Missing section_id"
        }))
        .unwrap_or_default();
        return Some((1, format!("{body}\n"), String::new()));
    }
    match crate::temp_overrides::clear_and_revert_temp_override(core, section_id).await {
        Ok(reverted_to) => {
            let body = serde_json::to_string(&json!({
                "success": true,
                "reverted_to": reverted_to
            }))
            .unwrap_or_default();
            Some((0, format!("{body}\n"), String::new()))
        }
        Err(err) => {
            let body = serde_json::to_string(&json!({
                "success": false,
                "error": format!("{err:#}")
            }))
            .unwrap_or_default();
            Some((1, format!("{body}\n"), String::new()))
        }
    }
}

async fn handle_pure_rust_clash_api(
    rest: &[String],
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> Option<(i32, String, String)> {
    Box::pin(handle_pure_rust_clash_api_inner(rest, state, core)).await
}

async fn handle_pure_rust_clash_api_inner(
    rest: &[String],
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> Option<(i32, String, String)> {
    let action = rest.first().map(String::as_str).unwrap_or("");
    match action {
        "get_switch_history" => Box::pin(handle_clash_get_switch_history(rest, state, core)).await,
        #[cfg(feature = "monitoring-full")]
        "get_temp_overrides" => Box::pin(handle_clash_get_temp_overrides(state)).await,
        #[cfg(feature = "monitoring-full")]
        "set_temp_override" => Box::pin(handle_clash_set_temp_override(rest, core)).await,
        #[cfg(feature = "monitoring-full")]
        "clear_temp_override" => Box::pin(handle_clash_clear_temp_override(rest, core)).await,
        "get_proxies" => Box::pin(handle_clash_get_proxies(core)).await,
        "get_connections" => Box::pin(handle_clash_get_connections(rest, state, core)).await,
        "set_group_proxy" => Box::pin(handle_clash_set_group_proxy(rest, state, core)).await,
        "close_connection" => {
            if let Some(id) = rest.get(1) {
                let encoded = url_encode_component(id);
                let _ = core
                    .clash_request("DELETE", &format!("/connections/{encoded}"), None)
                    .await;
            }
            Some((0, "{\"success\":true}\n".to_string(), String::new()))
        }
        "close_all_connections" => {
            let _ = core.clash_request("DELETE", "/connections", None).await;
            Some((0, "{\"success\":true}\n".to_string(), String::new()))
        }
        "get_proxy_latency" | "get_group_latency" => {
            Box::pin(handle_clash_get_latency(action, rest, state, core)).await
        }
        "get_proxy_latencies" => {
            Box::pin(handle_clash_get_proxy_latencies(rest, state, core)).await
        }
        "get_configs" | "get_mode" => {
            let val = Box::pin(core.get_clash_mode_info()).await;
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "set_mode" | "patch_configs" => {
            let mode = rest.get(1).map(String::as_str).unwrap_or("");
            let val = match Box::pin(core.set_clash_mode(mode)).await {
                Ok(v) => v,
                Err(e) => json!({ "ok": false, "error": e.to_string() }),
            };
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "get_proxy_link" => {
            let tag = rest.get(1).map(String::as_str).unwrap_or("");
            let val = match Box::pin(core.get_proxy_link(tag)).await {
                Ok(v) => v,
                Err(e) => json!({ "ok": false, "error": e.to_string() }),
            };
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "get_metrics" => {
            let val = match Box::pin(core.get_core_metrics()).await {
                Ok(metrics) => json!({ "ok": true, "metrics": metrics }),
                Err(e) => json!({ "ok": false, "error": e.to_string() }),
            };
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "reload_plan" => {
            let snap = state.data.read().await.clone();
            let val = Box::pin(core.preview_reload_plan_for_store(&snap)).await;
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        "tailscale_ping" => {
            let (ep, addr, to) = if rest.len() >= 3 && !rest[2].chars().all(|c| c.is_ascii_digit())
            {
                let to = rest
                    .get(3)
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(5000);
                (rest[1].as_str(), rest[2].as_str(), to)
            } else {
                let to = rest
                    .get(2)
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(5000);
                ("", rest.get(1).map(String::as_str).unwrap_or(""), to)
            };
            let val = match Box::pin(core.ping_tailscale_peer(ep, addr, to)).await {
                Ok(v) => v,
                Err(e) => json!({ "ok": false, "error": e.to_string() }),
            };
            let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
            Some((0, format!("{s}\n"), String::new()))
        }
        _ => None,
    }
}

fn resolve_clash_group_for_target(
    store: &crate::store::RouterStoreData,
    proxies_map: Option<&Map<String, Value>>,
    target: &str,
) -> String {
    let req = target.trim();
    if req.is_empty() {
        return "Main".to_string();
    }
    if let Some(map) = proxies_map
        && map.contains_key(req)
    {
        return req.to_string();
    }
    let sec_base = req
        .strip_prefix("sel-")
        .or_else(|| req.strip_suffix("-out"))
        .unwrap_or(req);
    if let Some(sec) = store
        .sections
        .iter()
        .find(|s| s.id == sec_base || s.id == req)
    {
        let mut candidates = Vec::new();
        for bref in &sec.balancer_refs {
            if !bref.trim().is_empty() {
                candidates.push(format!("bal-{}-{bref}", sec.id));
            }
        }
        for bal in &store.balancers {
            if bal.enabled {
                candidates.push(format!("bal-{}-{}", sec.id, bal.id));
            }
        }
        candidates.push(format!("sel-{}", sec.id));
        candidates.push(format!("{}-out", sec.id));
        candidates.push(sec.id.clone());
        if let Some(map) = proxies_map {
            for cand in &candidates {
                if map.contains_key(cand) {
                    return cand.clone();
                }
            }
            let active = sec.active_selected_tag.trim();
            if !active.is_empty() && map.contains_key(active) {
                return active.to_string();
            }
            let store_tags = collect_store_section_leaf_tags(store, &sec.id);
            if let Some(single_tag) = store_tags.into_iter().find(|t| map.contains_key(t)) {
                return single_tag;
            }
        }
        if !sec.balancer_refs.is_empty()
            && let Some(first) = candidates.into_iter().next()
        {
            return first;
        }
        return format!("sel-{}", sec.id);
    }
    req.to_string()
}

fn collect_clash_leaf_members(proxies_map: &Map<String, Value>, root_group: &str) -> Vec<String> {
    let mut visited = std::collections::HashSet::new();
    let mut stack = vec![root_group.to_string()];
    let mut out = Vec::new();
    let mut seen_leaf = std::collections::HashSet::new();

    while let Some(cur) = stack.pop() {
        if !visited.insert(cur.clone()) {
            continue;
        }
        let Some(entry) = proxies_map.get(&cur) else {
            continue;
        };
        if let Some(all) = entry.get("all").and_then(Value::as_array) {
            for item in all {
                let Some(tag) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                    continue;
                };
                if matches!(tag, "direct" | "block" | "GLOBAL" | "reject" | "dns-out") {
                    continue;
                }
                let is_group = proxies_map
                    .get(tag)
                    .and_then(|v| v.get("all"))
                    .and_then(Value::as_array)
                    .is_some_and(|a| !a.is_empty());
                if is_group {
                    stack.push(tag.to_string());
                } else if seen_leaf.insert(tag.to_string()) {
                    out.push(tag.to_string());
                }
            }
        }
    }
    out
}

fn collect_section_clash_leaf_members(
    store: &crate::store::RouterStoreData,
    proxies_map: &Map<String, Value>,
    section: &str,
) -> Vec<String> {
    let req = section.trim();
    if req.is_empty() {
        return Vec::new();
    }
    let sec_base = req
        .strip_prefix("sel-")
        .or_else(|| req.strip_suffix("-out"))
        .unwrap_or(req);

    let mut candidates = Vec::new();
    let mut push_cand = |c: String| {
        if !c.is_empty() && !candidates.contains(&c) {
            candidates.push(c);
        }
    };

    if let Some(sec) = store
        .sections
        .iter()
        .find(|s| s.id == sec_base || s.id == req)
    {
        push_cand(format!("sel-{}", sec.id));
        for bref in &sec.balancer_refs {
            if !bref.trim().is_empty() {
                push_cand(format!("bal-{}-{bref}", sec.id));
            }
        }
        for bal in &store.balancers {
            if bal.enabled {
                push_cand(format!("bal-{}-{}", sec.id, bal.id));
            }
        }
        push_cand(format!("{}-out", sec.id));
        push_cand(sec.id.clone());
    } else {
        push_cand(req.to_string());
        push_cand(format!("sel-{sec_base}"));
        push_cand(format!("{sec_base}-out"));
        push_cand(sec_base.to_string());
    }
    push_cand(resolve_clash_group_for_target(
        store,
        Some(proxies_map),
        req,
    ));

    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for cand in candidates {
        let Some(entry) = proxies_map.get(&cand) else {
            continue;
        };
        if entry.get("all").and_then(Value::as_array).is_some() {
            for leaf in collect_clash_leaf_members(proxies_map, &cand) {
                if seen.insert(leaf.clone()) {
                    out.push(leaf);
                }
            }
        } else if !matches!(
            cand.as_str(),
            "direct" | "block" | "GLOBAL" | "reject" | "dns-out"
        ) && seen.insert(cand.clone())
        {
            out.push(cand);
        }
    }
    out
}

fn collect_store_section_leaf_tags(
    store: &crate::store::RouterStoreData,
    section: &str,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let all_built = crate::config_gen::build_all_source_outbounds(store);
    for (owner_sec, src, _hidden) in collect_section_sources_with_owner(store, section) {
        let sec_owner = store.sections.iter().find(|s| s.id == owner_sec);
        if src.source_type == "subscription" {
            for (tag, out_val, _visible) in all_built.get(&src.id).map(Vec::as_slice).unwrap_or(&[])
            {
                if out_val.get("type").and_then(Value::as_str) == Some("urltest") {
                    continue;
                }
                if let Some(sec) = sec_owner
                    && !crate::config_gen::subscription_keyword_passes(
                        tag,
                        &sec.subscription_filter_include_keywords,
                        &sec.subscription_filter_exclude_keywords,
                    )
                {
                    continue;
                }
                let t = tag.trim();
                if !t.is_empty() && seen.insert(t.to_string()) {
                    out.push(t.to_string());
                }
            }
        } else if src.source_type == "proxy_links" {
            for (idx, link) in src.proxy_links.iter().enumerate() {
                if let Some(parsed) = config_gen::parse_proxy_uri(link, idx) {
                    let t = parsed.tag.trim();
                    if !t.is_empty() && seen.insert(t.to_string()) {
                        out.push(t.to_string());
                    }
                }
            }
        } else if src.source_type != "desync" {
            for (tag, out_val, _visible) in all_built.get(&src.id).map(Vec::as_slice).unwrap_or(&[])
            {
                let otype = out_val
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                if matches!(
                    otype,
                    "urltest" | "selector" | "priority" | "block" | "reject" | "dns-out"
                ) {
                    continue;
                }
                let t = tag.trim();
                if !t.is_empty() && seen.insert(t.to_string()) {
                    out.push(t.to_string());
                }
            }
        }
    }
    out
}

fn has_positive_delay_response(val: &Value) -> bool {
    if val
        .get("delay")
        .and_then(Value::as_u64)
        .is_some_and(|d| d > 0)
    {
        return true;
    }
    if val.get("message").is_some() {
        return false;
    }
    val.as_object().is_some_and(|obj| {
        obj.iter()
            .any(|(k, v)| k != "delay" && v.as_u64().is_some_and(|d| d > 0))
    })
}

fn is_transient_delay_probe_failure(res: &anyhow::Result<Value>) -> bool {
    match res {
        Ok(val) => {
            !has_positive_delay_response(val)
                && !val
                    .get("message")
                    .and_then(Value::as_str)
                    .is_some_and(|m| m.to_ascii_lowercase().contains("resource not found"))
        }
        Err(err) => {
            let msg = format!("{err:#}").to_ascii_lowercase();
            !msg.contains("http 404") && !msg.contains("resource not found")
        }
    }
}

fn resolve_clash_proxy_for_target(
    store: &crate::store::RouterStoreData,
    proxies_map: &Map<String, Value>,
    target: &str,
) -> Option<String> {
    let req = target.trim();
    if req.is_empty() {
        return None;
    }
    let is_system_tag = |t: &str| matches!(t, "direct" | "block" | "reject" | "GLOBAL" | "dns-out");

    if let Some(entry) = proxies_map.get(req) {
        if let Some(now) = entry
            .get("now")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|n| !n.is_empty() && *n != req && !is_system_tag(n))
            && proxies_map.contains_key(now)
        {
            return Some(now.to_string());
        }
        return None;
    }

    let sec_base = req
        .strip_prefix("sel-")
        .or_else(|| req.strip_suffix("-out"))
        .unwrap_or(req);

    let group = resolve_clash_group_for_target(store, Some(proxies_map), sec_base);
    if let Some(entry) = proxies_map.get(&group) {
        if let Some(now) = entry
            .get("now")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|n| !n.is_empty() && *n != req && !is_system_tag(n))
            && proxies_map.contains_key(now)
        {
            return Some(now.to_string());
        }
        for leaf in collect_clash_leaf_members(proxies_map, &group) {
            if leaf != req && !is_system_tag(&leaf) && proxies_map.contains_key(&leaf) {
                return Some(leaf);
            }
        }
    }

    for (_owner, src, _hidden) in collect_section_sources_with_owner(store, sec_base) {
        for cand in [
            src.id.clone(),
            format!("wg-{}", src.id),
            format!("{}-{}", src.source_type, src.id),
        ] {
            if cand != req && !is_system_tag(&cand) && proxies_map.contains_key(&cand) {
                return Some(cand);
            }
        }
        let suffix = format!("-{}", src.id);
        for (k, entry) in proxies_map {
            let is_group = entry
                .get("all")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty());
            if !is_group && k != req && !is_system_tag(k) && k.ends_with(&suffix) {
                return Some(k.clone());
            }
        }
    }

    collect_store_section_leaf_tags(store, sec_base)
        .into_iter()
        .find(|leaf| leaf != req && !is_system_tag(leaf) && proxies_map.contains_key(leaf))
}

fn resolve_latency_targets(
    store: &crate::store::RouterStoreData,
    proxies_map: Option<&Map<String, Value>>,
    ltype: &str,
    section: &str,
    raw_tag: &str,
) -> (Vec<String>, String) {
    let trimmed_tag = raw_tag.trim();
    if ltype == "proxy_list" {
        if trimmed_tag.is_empty() || trimmed_tag.starts_with("@section:") {
            let sec_id = trimmed_tag
                .strip_prefix("@section:")
                .unwrap_or(section)
                .trim();
            let mut tags = proxies_map
                .map(|pm| collect_section_clash_leaf_members(store, pm, sec_id))
                .unwrap_or_default();
            if tags.is_empty() {
                tags = collect_store_section_leaf_tags(store, sec_id);
            }
            return (tags, format!("@section:{sec_id}"));
        }
        if trimmed_tag.starts_with('[')
            && let Ok(parsed) = serde_json::from_str::<Vec<String>>(trimmed_tag)
        {
            let mut seen = std::collections::HashSet::new();
            let tags: Vec<String> = parsed
                .into_iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty() && seen.insert(s.clone()))
                .collect();
            return (tags, trimmed_tag.to_string());
        }
        let mut seen = std::collections::HashSet::new();
        let tags: Vec<String> = trimmed_tag
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty() && seen.insert((*s).to_string()))
            .map(str::to_string)
            .collect();
        return (tags, trimmed_tag.to_string());
    }

    if ltype == "group" {
        let req = if trimmed_tag.is_empty() {
            section
        } else {
            trimmed_tag
        };
        let eff_group = resolve_clash_group_for_target(store, proxies_map, req);
        let mut tags = proxies_map
            .map(|pm| collect_clash_leaf_members(pm, &eff_group))
            .unwrap_or_default();
        if tags.is_empty() {
            if let Some(pm) = proxies_map
                && pm.contains_key(&eff_group)
                && !matches!(
                    eff_group.as_str(),
                    "direct" | "block" | "GLOBAL" | "reject" | "dns-out"
                )
            {
                tags.push(eff_group.clone());
            } else {
                let sec_base = req
                    .strip_prefix("sel-")
                    .or_else(|| req.strip_suffix("-out"))
                    .unwrap_or(req);
                let store_tags = collect_store_section_leaf_tags(store, sec_base);
                if let Some(pm) = proxies_map {
                    tags = store_tags
                        .into_iter()
                        .filter(|t| pm.contains_key(t))
                        .collect();
                } else {
                    tags = store_tags;
                }
            }
        }
        return (tags, eff_group);
    }

    let eff_tag = if trimmed_tag.is_empty() {
        resolve_clash_group_for_target(store, proxies_map, section)
    } else {
        trimmed_tag.to_string()
    };
    let tags = if eff_tag.is_empty() {
        Vec::new()
    } else {
        vec![eff_tag.clone()]
    };
    (tags, eff_tag)
}

fn resolve_subscription_cli_target(
    store: &crate::store::RouterStoreData,
    target: &str,
    selector: &str,
) -> String {
    let t = target.trim();
    let sel = selector.trim();
    if sel.is_empty() {
        return t.to_string();
    }
    if store
        .outbound_sources
        .iter()
        .any(|s| s.source_type == "subscription" && s.id == sel)
    {
        return sel.to_string();
    }
    let section_subs: Vec<&crate::store::OutboundSource> =
        collect_section_sources_with_owner(store, t)
            .into_iter()
            .filter_map(|(_, src, _)| {
                if src.source_type == "subscription" {
                    Some(src)
                } else {
                    None
                }
            })
            .collect();
    if let Ok(idx) = sel.parse::<usize>()
        && idx >= 1
    {
        if let Some(found) = section_subs.get(idx - 1) {
            return found.id.clone();
        }
        return format!("__missing_subscription_index__:{idx}");
    }
    if let Some(found) = section_subs
        .iter()
        .find(|s| s.id.eq_ignore_ascii_case(sel) || s.name.trim().eq_ignore_ascii_case(sel))
    {
        return found.id.clone();
    }
    sel.to_string()
}

fn clean_balancer_display_id(section_id: &str, raw_bal_id: &str) -> String {
    let raw = raw_bal_id.trim();
    if raw.is_empty() || raw == "urltest" || section_id.trim().is_empty() {
        return raw.to_string();
    }
    let s = if let Some(rest) = raw.strip_prefix("bal_prio_") {
        rest
    } else if let Some(rest) = raw.strip_prefix("bal_") {
        rest
    } else {
        return raw.to_string();
    };
    let sec = section_id.trim();
    if s.len() > sec.len() + 1
        && s.get(..sec.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(sec))
        && s.as_bytes()[sec.len()] == b'_'
    {
        let trimmed = s[sec.len() + 1..].trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    let suf_len = sec.len() + 1;
    if s.len() > suf_len
        && s.as_bytes()[s.len() - sec.len() - 1] == b'_'
        && s.get(s.len() - sec.len()..)
            .is_some_and(|p| p.eq_ignore_ascii_case(sec))
    {
        let trimmed = s[..s.len() - suf_len].trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    raw.to_string()
}

async fn build_pure_rust_core_telemetry(state: &Arc<AppState>, core: &Arc<CoreManager>) -> Value {
    let store_snap = state.data.read().await.clone();
    let tag_display_map = build_telemetry_tag_display_map(&store_snap);
    let mut tag_cache: std::collections::HashMap<String, String> =
        std::collections::HashMap::with_capacity(32);
    let (
        mem_res,
        dev_res,
        conn_res,
        flight_res,
        failover_res,
        proxies_res,
        leak_res,
        health_res,
        anomalies_res,
    ) = tokio::join!(
        core.clash_request("GET", "/tachyon/memory", None),
        core.clash_request("GET", "/tachyon/devices", None),
        core.clash_request("GET", "/connections", None),
        core.clash_request("GET", "/tachyon/flight", None),
        core.clash_request("GET", "/tachyon/failover", None),
        core.clash_request("GET", "/proxies", None),
        core.clash_request("GET", "/tachyon/leak", None),
        core.clash_request("GET", "/tachyon/health", None),
        core.clash_request("GET", "/tachyon/anomalies", None),
    );
    let live_logs_snap = { state.live.read().await.recent_logs.clone() };
    #[cfg(feature = "adguard-hosts")]
    let _ = crate::adguard_hosts::ingest_core_telemetry_payloads_in(
        &crate::store::runtime_state_dir(),
        &store_snap,
        &live_logs_snap,
        None,
        flight_res.as_ref().ok(),
        conn_res.as_ref().ok(),
        crate::store::unix_now_secs(),
    );
    #[cfg(not(feature = "adguard-hosts"))]
    let _ = &live_logs_snap;

    let mut memory = mem_res.unwrap_or_else(|_| {
        json!({
            "rss_bytes": 0,
            "vm_bytes": 0,
            "system_available_bytes": 0,
            "total_ram_mb": 0,
            "pressure_level": "normal",
            "under_pressure": false,
            "connections": {
                "active_connections": 0,
                "device_buckets": 0,
                "inbound_buckets": 0,
                "user_buckets": 0
            },
            "dns": {
                "cache_entries": 0,
                "reverse_entries": 0,
                "fakeip_entries": 0
            }
        })
    });
    enrich_core_memory_fallback(&mut memory);

    let dev_stats = aggregate_device_traffic_and_history(dev_res.as_ref().ok());
    let cf_stats = aggregate_connection_and_flight_stats(
        conn_res.as_ref().ok(),
        flight_res.as_ref().ok(),
        dev_stats.active_connections,
        &tag_display_map,
        &store_snap,
        &mut tag_cache,
    );
    let (failover_any_backup, failover_groups) = collect_failover_and_balancer_groups(
        failover_res.as_ref().ok(),
        proxies_res.as_ref().ok(),
        &store_snap,
        &tag_display_map,
        &mut tag_cache,
    );
    let leak = enrich_leak_telemetry(leak_res.ok(), &tag_display_map, &store_snap, &mut tag_cache);

    json!({
        "success": true,
        "memory": memory,
        "traffic": {
            "upload_bps": dev_stats.upload_bps,
            "download_bps": dev_stats.download_bps,
            "upload_total": dev_stats.upload_total,
            "download_total": dev_stats.download_total,
            "proxied_upload": dev_stats.proxied_upload,
            "proxied_download": dev_stats.proxied_download,
            "direct_upload": dev_stats.direct_upload,
            "direct_download": dev_stats.direct_download,
            "total_devices": dev_stats.total_devices,
            "active_connections": cf_stats.active_connections,
            "history": dev_stats.history_points,
        },
        "protocols": {
            "tcp": cf_stats.tcp_count,
            "udp": cf_stats.udp_count,
            "quic": cf_stats.quic_count,
        },
        "outbounds": cf_stats.outbounds_json,
        "failover": {
            "any_on_backup": failover_any_backup,
            "groups": failover_groups,
        },
        "leak": leak,
        "flight": {
            "count": cf_stats.flight_count,
            "entries": cf_stats.flight_entries,
        },
        "health": health_res.unwrap_or_else(|_| json!({})),
        "anomalies": anomalies_res.unwrap_or_else(|_| json!({"count": 0, "hosts": []})),
    })
}

fn is_tailscale_ip(ip_str: &str) -> bool {
    let Ok(addr) = ip_str.parse::<std::net::IpAddr>() else {
        return false;
    };
    match addr {
        std::net::IpAddr::V4(v4) => {
            let o = v4.octets();
            o[0] == 100 && (o[1] & 0xc0) == 64
        }
        std::net::IpAddr::V6(v6) => {
            let s = v6.segments();
            s[0] == 0xfd7a && s[1] == 0x115c && s[2] == 0xa1e0
        }
    }
}

#[cfg(target_os = "linux")]
fn proc_net_listen_ports(proto: &str) -> Vec<(String, u16)> {
    let paths: &[&str] = if proto == "udp" {
        &["/proc/net/udp", "/proc/net/udp6"]
    } else {
        &["/proc/net/tcp", "/proc/net/tcp6"]
    };
    let mut out = Vec::new();
    for path in paths {
        let Ok(raw) = std::fs::read_to_string(path) else {
            continue;
        };
        let is_v6 = path.ends_with('6');
        for line in raw.lines().skip(1) {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() < 4 {
                continue;
            }
            // TCP uses st == 0A (LISTEN); UDP listening sockets typically use 07 (CLOSE)
            let state = cols[3];
            if (proto != "udp" && state != "0A")
                || (proto == "udp" && state != "07" && state != "01")
            {
                continue;
            }
            let Some((hex_ip, hex_port)) = cols[1].split_once(':') else {
                continue;
            };
            let Ok(port) = u16::from_str_radix(hex_port, 16) else {
                continue;
            };
            let addr = if !is_v6 && hex_ip.len() == 8 {
                if let Ok(raw_ip) = u32::from_str_radix(hex_ip, 16) {
                    std::net::Ipv4Addr::from(raw_ip.to_le_bytes()).to_string()
                } else {
                    String::new()
                }
            } else if is_v6 && hex_ip.len() == 32 {
                if hex_ip == "00000000000000000000000000000000" {
                    "::".to_string()
                } else if hex_ip == "00000000000000000000000001000000" {
                    "::1".to_string()
                } else {
                    hex_ip.to_string()
                }
            } else {
                String::new()
            };
            if port > 0 && !addr.is_empty() {
                out.push((addr, port));
            }
        }
    }
    out
}

#[cfg(target_os = "linux")]
fn check_proc_port_listening(listen: &str, port: u16, required_proto: &str) -> i32 {
    if port == 0 {
        return -1;
    }
    let listen_norm = match listen.trim() {
        "[::1]" => "::1",
        other => other,
    };
    for proto in required_proto.split_whitespace() {
        let listeners = proc_net_listen_ports(proto);
        let found = listeners.iter().any(|(addr, p)| {
            *p == port
                && (addr == "0.0.0.0"
                    || addr == "::"
                    || listen_norm == "0.0.0.0"
                    || listen_norm == "::"
                    || (listen_norm == "localhost" && (addr == "127.0.0.1" || addr == "::1"))
                    || addr == listen_norm)
        });
        if !found {
            return 0;
        }
    }
    1
}

#[cfg(not(target_os = "linux"))]
fn check_proc_port_listening(_listen: &str, _port: u16, _required_proto: &str) -> i32 {
    -1
}

#[cfg(any(feature = "server-inbounds", test))]
fn collect_local_router_ips(
    wan_ip: &str,
    wan_ipv6: &str,
    listen: &str,
    ip_addr_out: &str,
) -> Vec<String> {
    let mut ips = Vec::new();
    let mut push_unique = |raw: &str| {
        let t = raw.trim();
        if !t.is_empty() && !ips.iter().any(|x| x == t) {
            ips.push(t.to_string());
        }
    };
    for w in wan_ip.split_whitespace().chain(wan_ipv6.split_whitespace()) {
        push_unique(w);
    }
    let listen_t = listen.trim();
    if !listen_t.is_empty() && listen_t != "0.0.0.0" && listen_t != "::" {
        push_unique(listen_t);
    }
    for line in ip_addr_out.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        for pair in fields.windows(2) {
            if pair[0] != "inet" && pair[0] != "inet6" {
                continue;
            }
            let addr = pair[1]
                .split('/')
                .next()
                .unwrap_or(pair[1])
                .split('%')
                .next()
                .unwrap_or(pair[1]);
            push_unique(addr);
        }
    }
    ips
}

#[cfg(any(all(target_os = "linux", feature = "server-inbounds"), test))]
fn nft_strip_comment(line: &str) -> &str {
    match line.find("comment \"") {
        Some(pos) => line[..pos].trim(),
        None => line.trim(),
    }
}

#[cfg(any(all(target_os = "linux", feature = "server-inbounds"), test))]
fn nft_extract_port_expr(text: &str) -> &str {
    let t = text.trim();
    if t.is_empty() {
        return "";
    }
    if t.starts_with('{')
        && let Some(end_b) = t.find('}')
    {
        return &t[..=end_b];
    }
    t.split_whitespace().next().unwrap_or("")
}

#[cfg(any(all(target_os = "linux", feature = "server-inbounds"), test))]
fn nft_port_expr_contains(expr: &str, port: u16) -> bool {
    if port == 0 {
        return false;
    }
    for tok in expr.split([' ', '\t', ',', '{', '}', ';']) {
        let t = tok.trim();
        if t.is_empty() {
            continue;
        }
        if let Some((a, b)) = t.split_once('-') {
            if let (Ok(start), Ok(end)) = (a.trim().parse::<u16>(), b.trim().parse::<u16>())
                && start <= port
                && port <= end
            {
                return true;
            }
        } else if t.parse::<u16>().ok() == Some(port) {
            return true;
        }
    }
    false
}

#[cfg(any(all(target_os = "linux", feature = "server-inbounds"), test))]
fn nft_line_matches_proto(clean_lc: &str, proto_lc: &str) -> bool {
    if proto_lc != "tcp" && proto_lc != "udp" {
        return false;
    }
    if clean_lc.contains(&format!("{proto_lc} dport")) {
        return true;
    }
    if let Some(pos) = clean_lc.find("meta l4proto ") {
        let expr = nft_extract_port_expr(&clean_lc[pos + 13..]);
        for tok in expr.split([' ', '\t', ',', '{', '}']) {
            if tok.trim() == proto_lc {
                return true;
            }
        }
    }
    false
}

#[cfg(any(all(target_os = "linux", feature = "server-inbounds"), test))]
fn nft_extract_dport_expr(clean_lc: &str) -> &str {
    if let Some(pos) = clean_lc.find(" dport ") {
        return nft_extract_port_expr(&clean_lc[pos + 7..]);
    }
    if let Some(rest) = clean_lc.strip_prefix("dport ") {
        return nft_extract_port_expr(rest);
    }
    ""
}

#[cfg(all(feature = "server-inbounds", any(target_os = "linux", test)))]
fn nft_ip_is_local(dest_ip: &str, local_ips: &[String]) -> bool {
    let d = dest_ip.trim();
    d == "127.0.0.1"
        || d == "::1"
        || local_ips
            .iter()
            .any(|ip| !d.is_empty() && ip.eq_ignore_ascii_case(d))
}

#[cfg(any(all(target_os = "linux", feature = "server-inbounds"), test))]
fn fw4_line_matches_port(line: &str, proto: &str, port: u16) -> bool {
    let l = nft_strip_comment(line).to_ascii_lowercase();
    if l.is_empty() || !l.contains("accept") || l.contains(" sport ") {
        return false;
    }
    if !nft_line_matches_proto(&l, proto) {
        return false;
    }
    let after_dport = nft_extract_dport_expr(&l);
    let port_spec = after_dport.split("counter").next().unwrap_or(after_dport);
    nft_port_expr_contains(port_spec, port)
}

#[cfg(all(feature = "server-inbounds", any(target_os = "linux", test)))]
fn nft_dstnat_chain_allows_port_proto(
    fw4_dstnat: &str,
    port: u16,
    proto_lc: &str,
    local_ips: &[String],
) -> bool {
    for line in fw4_dstnat.lines() {
        let clean = nft_strip_comment(line);
        if clean.is_empty() {
            continue;
        }
        let clean_lc = clean.to_ascii_lowercase();
        if clean_lc.contains(" sport ") || !nft_line_matches_proto(&clean_lc, proto_lc) {
            continue;
        }
        if let Some(pos) = clean_lc.find("redirect to :") {
            let tport = nft_extract_port_expr(&clean_lc[pos + 13..]);
            if nft_port_expr_contains(tport, port) {
                return true;
            }
            continue;
        }
        if clean_lc.contains(" redirect") || clean_lc.starts_with("redirect") {
            let dport_expr = nft_extract_dport_expr(&clean_lc);
            if !dport_expr.is_empty() && nft_port_expr_contains(dport_expr, port) {
                return true;
            }
            continue;
        }

        let after_to = ["dnat ip to ", "dnat ip6 to ", "dnat to "]
            .iter()
            .find_map(|pref| clean_lc.find(pref).map(|p| &clean_lc[p + pref.len()..]));
        let Some(after) = after_to else {
            continue;
        };
        let Some(target_tok) = after.split_whitespace().next() else {
            continue;
        };
        let (dest_ip, target_port) = if let Some(rest) = target_tok.strip_prefix('[') {
            if let Some((ip_part, tail)) = rest.split_once(']') {
                (ip_part, tail.strip_prefix(':').unwrap_or(""))
            } else {
                ("", "")
            }
        } else if let Some((ip_part, p_part)) = target_tok.rsplit_once(':')
            && ip_part.parse::<std::net::Ipv4Addr>().is_ok()
        {
            (ip_part, p_part)
        } else {
            (target_tok, "")
        };
        if dest_ip.is_empty() || !nft_ip_is_local(dest_ip, local_ips) {
            continue;
        }
        let effective_port = if !target_port.is_empty() {
            target_port
        } else {
            nft_extract_dport_expr(&clean_lc)
        };
        if !effective_port.is_empty() && nft_port_expr_contains(effective_port, port) {
            return true;
        }
    }
    false
}

#[cfg(all(feature = "server-inbounds", any(target_os = "linux", test)))]
fn uci_proto_spec_contains(spec: &str, proto_lc: &str) -> bool {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return true;
    }
    for tok in trimmed.split([' ', '\t', ',']) {
        let t = tok.trim().to_ascii_lowercase();
        if t.is_empty() {
            continue;
        }
        if t == "all" || t == "any" || t == proto_lc {
            return true;
        }
    }
    false
}

#[cfg(all(feature = "server-inbounds", any(target_os = "linux", test)))]
fn unquote_uci_show_val(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    if s.len() >= 2 && s.starts_with('\'') && s.ends_with('\'') {
        s = s[1..s.len() - 1].replace("'\\''", "'");
    } else if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        s = s[1..s.len() - 1].to_string();
    }
    s
}

#[cfg(all(feature = "server-inbounds", any(target_os = "linux", test)))]
fn uci_firewall_allows_port_proto(
    uci_show: &str,
    port: u16,
    proto_lc: &str,
    local_ips: &[String],
) -> bool {
    #[derive(Default)]
    struct FwSec {
        sec_type: String,
        opts: std::collections::HashMap<String, String>,
    }
    let mut order: Vec<String> = Vec::new();
    let mut map: std::collections::HashMap<String, FwSec> = std::collections::HashMap::new();
    for line in uci_show.lines() {
        let trimmed = line.trim();
        let Some(after) = trimmed.strip_prefix("firewall.") else {
            continue;
        };
        let Some((key, raw_val)) = after.split_once('=') else {
            continue;
        };
        let val = unquote_uci_show_val(raw_val);
        if let Some((sec, opt)) = key.split_once('.') {
            let entry = map.entry(sec.to_string()).or_default();
            entry
                .opts
                .entry(opt.to_string())
                .and_modify(|prev| {
                    prev.push(' ');
                    prev.push_str(&val);
                })
                .or_insert(val);
        } else if val == "rule" || val == "redirect" {
            if !map.contains_key(key) {
                order.push(key.to_string());
            }
            map.entry(key.to_string()).or_default().sec_type = val;
        }
    }

    for sec_key in order {
        let Some(sec) = map.get(&sec_key) else {
            continue;
        };
        let opt = |k: &str| sec.opts.get(k).map(String::as_str).unwrap_or("").trim();
        let enabled = opt("enabled");
        if !enabled.is_empty() && enabled != "1" {
            continue;
        }
        let src = opt("src");
        if !src.is_empty() && src != "wan" && src != "*" {
            continue;
        }
        if !uci_proto_spec_contains(opt("proto"), proto_lc) {
            continue;
        }
        if sec.sec_type == "redirect" {
            let target = opt("target");
            if !target.is_empty() && !target.eq_ignore_ascii_case("DNAT") {
                continue;
            }
            let src_port = opt("src_port");
            if !src_port.is_empty() && src_port != "*" {
                continue;
            }
            if opt("family").eq_ignore_ascii_case("ipv6") {
                continue;
            }
            let dest_ip = opt("dest_ip");
            if !dest_ip.is_empty() && !nft_ip_is_local(dest_ip, local_ips) {
                continue;
            }
            let port_spec = if !opt("dest_port").is_empty() {
                opt("dest_port")
            } else {
                opt("src_dport")
            };
            if !port_spec.is_empty() && nft_port_expr_contains(port_spec, port) {
                return true;
            }
        } else {
            let target = opt("target");
            if !target.is_empty() && !target.eq_ignore_ascii_case("ACCEPT") {
                continue;
            }
            if !opt("dest").is_empty() {
                continue;
            }
            if nft_port_expr_contains(opt("dest_port"), port) {
                return true;
            }
        }
    }
    false
}

#[cfg(all(feature = "server-inbounds", any(target_os = "linux", test)))]
fn clean_dnat_src_port_label(raw: &str, fallback_port: u16) -> String {
    let trimmed = raw
        .trim()
        .trim_start_matches('{')
        .trim_end_matches('}')
        .trim();
    if trimmed.is_empty() {
        return fallback_port.to_string();
    }
    let first = trimmed
        .split([',', ' ', '\t'])
        .map(str::trim)
        .find(|s| !s.is_empty())
        .unwrap_or("");
    if first.is_empty() {
        fallback_port.to_string()
    } else {
        first.to_string()
    }
}

#[cfg(all(feature = "server-inbounds", any(target_os = "linux", test)))]
fn detect_nft_dnat_src_port(
    fw4_dstnat: &str,
    port: u16,
    proto_lc: &str,
    local_ips: &[String],
) -> Option<String> {
    for line in fw4_dstnat.lines() {
        let clean = nft_strip_comment(line);
        if clean.is_empty() {
            continue;
        }
        let clean_lc = clean.to_ascii_lowercase();
        if clean_lc.contains(" sport ") || !nft_line_matches_proto(&clean_lc, proto_lc) {
            continue;
        }
        let dport_expr = nft_extract_dport_expr(&clean_lc);
        if let Some(pos) = clean_lc.find("redirect to :") {
            let tport = nft_extract_port_expr(&clean_lc[pos + 13..]);
            if nft_port_expr_contains(tport, port) {
                return Some(clean_dnat_src_port_label(dport_expr, port));
            }
            continue;
        }
        if clean_lc.contains(" redirect") || clean_lc.starts_with("redirect") {
            if !dport_expr.is_empty() && nft_port_expr_contains(dport_expr, port) {
                return Some(clean_dnat_src_port_label(dport_expr, port));
            }
            continue;
        }
        let after_to = ["dnat ip to ", "dnat ip6 to ", "dnat to "]
            .iter()
            .find_map(|pref| clean_lc.find(pref).map(|p| &clean_lc[p + pref.len()..]));
        let Some(after) = after_to else {
            continue;
        };
        let Some(target_tok) = after.split_whitespace().next() else {
            continue;
        };
        let (dest_ip, target_port) = if let Some(rest) = target_tok.strip_prefix('[') {
            if let Some((ip_part, tail)) = rest.split_once(']') {
                (ip_part, tail.strip_prefix(':').unwrap_or(""))
            } else {
                ("", "")
            }
        } else if let Some((ip_part, p_part)) = target_tok.rsplit_once(':')
            && ip_part.parse::<std::net::Ipv4Addr>().is_ok()
        {
            (ip_part, p_part)
        } else {
            (target_tok, "")
        };
        if dest_ip.is_empty() || !nft_ip_is_local(dest_ip, local_ips) {
            continue;
        }
        let effective_port = if !target_port.is_empty() {
            target_port
        } else {
            dport_expr
        };
        if !effective_port.is_empty() && nft_port_expr_contains(effective_port, port) {
            return Some(clean_dnat_src_port_label(dport_expr, port));
        }
    }
    None
}

#[cfg(all(feature = "server-inbounds", any(target_os = "linux", test)))]
fn detect_uci_dnat_src_port(
    uci_show: &str,
    port: u16,
    proto_lc: &str,
    local_ips: &[String],
) -> Option<String> {
    #[derive(Default)]
    struct FwSec {
        sec_type: String,
        opts: std::collections::HashMap<String, String>,
    }
    let mut order: Vec<String> = Vec::new();
    let mut map: std::collections::HashMap<String, FwSec> = std::collections::HashMap::new();
    for line in uci_show.lines() {
        let trimmed = line.trim();
        let Some(after) = trimmed.strip_prefix("firewall.") else {
            continue;
        };
        let Some((key, raw_val)) = after.split_once('=') else {
            continue;
        };
        let val = unquote_uci_show_val(raw_val);
        if let Some((sec, opt)) = key.split_once('.') {
            let entry = map.entry(sec.to_string()).or_default();
            entry
                .opts
                .entry(opt.to_string())
                .and_modify(|prev| {
                    prev.push(' ');
                    prev.push_str(&val);
                })
                .or_insert(val);
        } else if val == "redirect" {
            if !map.contains_key(key) {
                order.push(key.to_string());
            }
            map.entry(key.to_string()).or_default().sec_type = val;
        }
    }

    for sec_key in order {
        let Some(sec) = map.get(&sec_key) else {
            continue;
        };
        if sec.sec_type != "redirect" {
            continue;
        }
        let opt = |k: &str| sec.opts.get(k).map(String::as_str).unwrap_or("").trim();
        let enabled = opt("enabled");
        if !enabled.is_empty() && enabled != "1" {
            continue;
        }
        let src = opt("src");
        if !src.is_empty() && src != "wan" && src != "*" {
            continue;
        }
        if !uci_proto_spec_contains(opt("proto"), proto_lc) {
            continue;
        }
        let target = opt("target");
        if !target.is_empty() && !target.eq_ignore_ascii_case("DNAT") {
            continue;
        }
        let src_port = opt("src_port");
        if !src_port.is_empty() && src_port != "*" {
            continue;
        }
        if opt("family").eq_ignore_ascii_case("ipv6") {
            continue;
        }
        let dest_ip = opt("dest_ip");
        if !dest_ip.is_empty() && !nft_ip_is_local(dest_ip, local_ips) {
            continue;
        }
        let port_spec = if !opt("dest_port").is_empty() {
            opt("dest_port")
        } else {
            opt("src_dport")
        };
        if !port_spec.is_empty() && nft_port_expr_contains(port_spec, port) {
            let src_dport = opt("src_dport");
            return Some(clean_dnat_src_port_label(src_dport, port));
        }
    }
    None
}

#[cfg(all(feature = "server-inbounds", any(target_os = "linux", test)))]
fn detect_firewall_dnat_summary(
    fw4_dstnat: &str,
    uci_fw: &str,
    port: u16,
    required_proto: &str,
    local_ips: &[String],
) -> Option<String> {
    if port == 0 {
        return None;
    }
    let protos: Vec<&str> = required_proto.split_whitespace().collect();
    let check_protos = if protos.is_empty() {
        vec!["tcp"]
    } else {
        protos
    };
    let mut parts = Vec::new();
    for proto in check_protos {
        let proto_lc = proto.to_ascii_lowercase();
        let proto_uc = proto.to_ascii_uppercase();
        if let Some(ext_port) = detect_nft_dnat_src_port(fw4_dstnat, port, &proto_lc, local_ips)
            .or_else(|| detect_uci_dnat_src_port(uci_fw, port, &proto_lc, local_ips))
        {
            parts.push(format!("WAN {proto_uc}/{ext_port} → {proto_uc}/{port}"));
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(", "))
    }
}

#[cfg(all(feature = "server-inbounds", any(target_os = "linux", test)))]
#[allow(clippy::too_many_arguments)]
fn assess_inbound_firewall(
    is_ts: bool,
    protocol: &str,
    listen: &str,
    listen_port: u16,
    open_firewall_port: bool,
    behind_reverse_proxy: bool,
    public_port: u16,
    required_proto: &str,
    fw4_in: &str,
    fw4_dstnat: &str,
    uci_fw: &str,
    local_ips: &[String],
) -> (i32, i32, String, &'static str) {
    if is_ts || protocol == "json_inbound" || listen_port == 0 {
        return (0, -1, String::new(), "");
    }
    if behind_reverse_proxy {
        if public_port > 0 {
            let fw_open = check_fw4_port_open_with_redirects(
                fw4_in,
                fw4_dstnat,
                uci_fw,
                public_port,
                required_proto,
                local_ips,
            );
            let dnat_summary = detect_firewall_dnat_summary(
                fw4_dstnat,
                uci_fw,
                public_port,
                required_proto,
                local_ips,
            )
            .unwrap_or_default();
            if fw_open == 1 {
                return (0, 1, dnat_summary, "reverse_proxy");
            }
        }
        return (0, -1, String::new(), "reverse_proxy");
    }
    let listen_t = listen.trim();
    let is_loopback = matches!(listen_t, "127.0.0.1" | "::1" | "[::1]" | "localhost");
    if is_loopback {
        return (0, -1, String::new(), "local_listen");
    }
    let fw_open = check_fw4_port_open_with_redirects(
        fw4_in,
        fw4_dstnat,
        uci_fw,
        listen_port,
        required_proto,
        local_ips,
    );
    let dnat_summary =
        detect_firewall_dnat_summary(fw4_dstnat, uci_fw, listen_port, required_proto, local_ips)
            .unwrap_or_default();
    if fw_open == 1 {
        return (1, 1, dnat_summary, "");
    }
    if !open_firewall_port {
        return (0, -1, String::new(), "auto_open_disabled");
    }
    (1, fw_open, dnat_summary, "")
}

#[cfg(all(feature = "server-inbounds", any(target_os = "linux", test)))]
fn check_fw4_port_open_with_redirects(
    fw4_in: &str,
    fw4_dstnat: &str,
    uci_fw: &str,
    port: u16,
    required_proto: &str,
    local_ips: &[String],
) -> i32 {
    if port == 0 || (fw4_in.is_empty() && fw4_dstnat.is_empty() && uci_fw.is_empty()) {
        return -1;
    }
    let protos: Vec<&str> = required_proto.split_whitespace().collect();
    let check_protos = if protos.is_empty() {
        vec!["tcp"]
    } else {
        protos
    };
    for proto in check_protos {
        let proto_lc = proto.to_ascii_lowercase();
        let nft_open = fw4_in
            .lines()
            .any(|line| fw4_line_matches_port(line, &proto_lc, port))
            || nft_dstnat_chain_allows_port_proto(fw4_dstnat, port, &proto_lc, local_ips);
        if !nft_open
            && (uci_fw.is_empty()
                || !uci_firewall_allows_port_proto(uci_fw, port, &proto_lc, local_ips))
        {
            return 0;
        }
    }
    1
}

#[cfg(feature = "server-inbounds")]
fn inbound_expected_type(protocol: &str) -> &str {
    match protocol {
        "awg" | "wireguard" => "wireguard",
        "tailscale" => "tailscale",
        "mtproto" => "mtproto",
        "json_inbound" => "json",
        other => other,
    }
}

#[cfg(feature = "server-inbounds")]
fn inbound_required_proto(srv: &crate::store::InboundServer) -> &'static str {
    match srv.protocol.as_str() {
        "tailscale" => "",
        "awg" | "wireguard" | "hysteria2" | "tuic" | "masque" => "udp",
        "trusttunnel" if srv.trusttunnel_quic => "udp",
        _ => "tcp",
    }
}

#[cfg(feature = "server-inbounds")]
fn route_rules_slice(sb_config: Option<&Value>) -> Option<&[Value]> {
    sb_config
        .and_then(|c| {
            c.pointer("/route/rules")
                .or_else(|| c.pointer("/routing/rules"))
        })
        .and_then(Value::as_array)
        .map(Vec::as_slice)
}

#[cfg(feature = "server-inbounds")]
fn v1_dsl_rule_matches_inbound(dsl: &str, tag: &str) -> bool {
    let lhs = dsl.split_once("->").map(|(l, _)| l).unwrap_or(dsl);
    for cond in lhs.split('&') {
        let tok = cond.trim();
        let list = tok
            .strip_prefix("listener:")
            .or_else(|| tok.strip_prefix("inbound:"));
        if let Some(raw_list) = list
            && raw_list.split(',').any(|item| item.trim() == tag)
        {
            return true;
        }
    }
    false
}

#[cfg(feature = "server-inbounds")]
fn has_route_rule_for_inbound(sb_config: Option<&Value>, tag: &str) -> bool {
    let Some(rules) = route_rules_slice(sb_config) else {
        return false;
    };
    rules.iter().any(|rule| {
        if let Some(dsl) = rule.as_str() {
            return v1_dsl_rule_matches_inbound(dsl, tag);
        }
        match rule.get("inbound").or_else(|| rule.get("listener")) {
            Some(Value::String(s)) => s == tag,
            Some(Value::Array(arr)) => arr.iter().any(|v| v.as_str() == Some(tag)),
            _ => false,
        }
    })
}

#[cfg(feature = "server-inbounds")]
const EXTERNAL_PUBLIC_DNS_SERVERS: &[&str] = &["8.8.8.8:53", "1.1.1.1:53", "77.88.8.8:53"];

#[cfg(feature = "server-inbounds")]
fn is_fakeip_addr(ip_str: &str, fakeip4_cidr: &str, fakeip6_cidr: &str) -> bool {
    let ip = ip_str.trim();
    if ip.is_empty() {
        return false;
    }
    let f4 = fakeip4_cidr.trim();
    if !f4.is_empty() && crate::store::ip_in_cidr(ip, f4) {
        return true;
    }
    if crate::store::ip_in_cidr(ip, "198.18.0.0/15") {
        return true;
    }
    let f6 = fakeip6_cidr.trim();
    if !f6.is_empty() && crate::store::ip_in_cidr(ip, f6) {
        return true;
    }
    crate::store::ip_in_cidr(ip, crate::store::DEFAULT_FAKEIP_V6)
        || crate::store::ip_in_cidr(ip, crate::store::LEGACY_FAKEIP_V6)
}

#[cfg(feature = "server-inbounds")]
fn skip_dns_wire_name(buf: &[u8], start: usize) -> Option<usize> {
    let mut pos = start;
    for _ in 0..128 {
        let &len = buf.get(pos)?;
        if len == 0 {
            return Some(pos + 1);
        }
        if (len & 0xc0) == 0xc0 {
            buf.get(pos + 1)?;
            return Some(pos + 2);
        }
        if (len & 0xc0) != 0 {
            return None;
        }
        pos = pos.checked_add(1 + usize::from(len))?;
        if pos > buf.len() {
            return None;
        }
    }
    None
}

#[cfg(feature = "server-inbounds")]
fn parse_dns_response_ips(buf: &[u8], expected_txid: [u8; 2]) -> Option<Vec<String>> {
    if buf.len() < 12 || buf[0] != expected_txid[0] || buf[1] != expected_txid[1] {
        return None;
    }
    if (buf[2] & 0x80) == 0 || (buf[3] & 0x0f) != 0 {
        return None;
    }
    let qdcount = u16::from_be_bytes([buf[4], buf[5]]) as usize;
    let ancount = u16::from_be_bytes([buf[6], buf[7]]) as usize;

    let mut pos = 12usize;
    for _ in 0..qdcount.min(32) {
        let next = skip_dns_wire_name(buf, pos)?;
        let after_q = next.checked_add(4)?;
        if after_q > buf.len() {
            return None;
        }
        pos = after_q;
    }

    let mut ips = Vec::new();
    for _ in 0..ancount.min(64) {
        let after_name = skip_dns_wire_name(buf, pos)?;
        let hdr_end = after_name.checked_add(10)?;
        let hdr = buf.get(after_name..hdr_end)?;
        let rtype = u16::from_be_bytes([hdr[0], hdr[1]]);
        let rclass = u16::from_be_bytes([hdr[2], hdr[3]]);
        let rdlength = u16::from_be_bytes([hdr[8], hdr[9]]) as usize;
        let rdata_end = hdr_end.checked_add(rdlength)?;
        let rdata = buf.get(hdr_end..rdata_end)?;
        if rclass == 1 {
            if rtype == 1 && rdata.len() == 4 {
                let ip =
                    std::net::Ipv4Addr::new(rdata[0], rdata[1], rdata[2], rdata[3]).to_string();
                if !ips.contains(&ip) {
                    ips.push(ip);
                }
            } else if rtype == 28 && rdata.len() == 16 {
                let octets: [u8; 16] = rdata.try_into().ok()?;
                let ip = std::net::Ipv6Addr::from(octets).to_string();
                if !ips.contains(&ip) {
                    ips.push(ip);
                }
            }
        }
        pos = rdata_end;
    }
    Some(ips)
}

#[cfg(feature = "server-inbounds")]
fn query_single_udp_dns(
    server: &str,
    host: &str,
    qtype: u16,
    timeout: Duration,
) -> Option<Vec<String>> {
    let pkt = diagnostics::build_dns_query_packet(host, qtype)?;
    let bind_addr = if server.starts_with('[') {
        "[::]:0"
    } else {
        "0.0.0.0:0"
    };
    let sock = std::net::UdpSocket::bind(bind_addr).ok()?;
    let _ = sock.set_write_timeout(Some(Duration::from_millis(800)));
    let _ = sock.set_read_timeout(Some(timeout));
    sock.connect(server).ok()?;
    sock.send(&pkt).ok()?;
    let mut buf = [0u8; 512];
    let n = sock.recv(&mut buf).ok()?;
    parse_dns_response_ips(&buf[..n], [pkt[0], pkt[1]])
}

#[cfg(feature = "server-inbounds")]
fn resolve_domain_via_udp_dns(host: &str, servers: &[&str], timeout: Duration) -> Vec<String> {
    for server in servers {
        let Some(a_ips) = query_single_udp_dns(server, host, 1, timeout) else {
            continue;
        };
        let mut combined = a_ips;
        if let Some(aaaa_ips) = query_single_udp_dns(server, host, 28, Duration::from_millis(600)) {
            for ip in aaaa_ips {
                if !combined.contains(&ip) {
                    combined.push(ip);
                }
            }
        }
        if !combined.is_empty() {
            return combined;
        }
    }
    Vec::new()
}

#[cfg(feature = "server-inbounds")]
fn resolve_public_host_ips_list_with_fakeip(
    host: &str,
    fakeip4_cidr: &str,
    fakeip6_cidr: &str,
) -> Vec<String> {
    let h_clean = crate::config_gen::extract_host_only(host);
    let h = h_clean.trim();
    if h.is_empty() {
        return Vec::new();
    }
    if let Ok(ip) = h.parse::<std::net::IpAddr>() {
        return vec![ip.to_string()];
    }

    let mut saw_fakeip = false;
    let mut non_fakeip_local = Vec::new();
    {
        use std::net::ToSocketAddrs;
        if let Ok(addrs) = (h, 0).to_socket_addrs() {
            for a in addrs {
                let s = a.ip().to_string();
                if is_fakeip_addr(&s, fakeip4_cidr, fakeip6_cidr) {
                    saw_fakeip = true;
                } else if !non_fakeip_local.contains(&s) {
                    non_fakeip_local.push(s);
                }
            }
        }
    }

    if !saw_fakeip && !non_fakeip_local.is_empty() {
        return non_fakeip_local;
    }

    let ext_ips: Vec<String> =
        resolve_domain_via_udp_dns(h, EXTERNAL_PUBLIC_DNS_SERVERS, Duration::from_millis(1200))
            .into_iter()
            .filter(|ip| !is_fakeip_addr(ip, fakeip4_cidr, fakeip6_cidr))
            .collect();

    if !ext_ips.is_empty() {
        return ext_ips;
    }
    non_fakeip_local
}

fn dns_probe_succeeded(probe: &Value) -> bool {
    probe.get("resolved").and_then(Value::as_bool) == Some(true)
        || probe.pointer("/engine/ok").and_then(Value::as_bool) == Some(true)
        || probe
            .get("addresses")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty())
        || probe
            .pointer("/engine/addresses")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty())
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
struct NftTableSummary {
    has_mangle: bool,
    mangle_rules_count: usize,
    mangle_counter_rules: usize,
    mangle_packets: u64,
    has_output: bool,
    mangle_output_rules_count: usize,
    mangle_output_counter_rules: usize,
    mangle_output_packets: u64,
    has_proxy: bool,
    proxy_rules_count: usize,
    proxy_counter_rules: usize,
    proxy_packets: u64,
}

fn extract_nft_packets(line: &str) -> u64 {
    if let Some(pos) = line.find("packets ") {
        let rest_p = &line[pos + 8..];
        if let Some(num) = rest_p.split_whitespace().next()
            && let Ok(p) = num.parse::<u64>()
        {
            return p;
        }
    }
    0
}

fn parse_nft_table_summary(text: &str) -> NftTableSummary {
    let mut summary = NftTableSummary::default();
    let mut current_chain = "";
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("chain ") {
            let chain_name = t
                .split_whitespace()
                .nth(1)
                .unwrap_or("")
                .trim_end_matches('{');
            current_chain = match chain_name {
                "prerouting" | "mangle" => {
                    summary.has_mangle = true;
                    "mangle"
                }
                "mangle_output" | "output" => {
                    summary.has_output = true;
                    "mangle_output"
                }
                "proxy" => {
                    summary.has_proxy = true;
                    "proxy"
                }
                _ => "",
            };
            continue;
        }
        if t == "}" {
            current_chain = "";
            continue;
        }
        if current_chain.is_empty() || t.is_empty() || t.starts_with("type ") || t.starts_with('#')
        {
            continue;
        }
        let has_counter = t.contains("counter");
        let pkts = extract_nft_packets(t);
        match current_chain {
            "mangle" => {
                summary.mangle_rules_count += 1;
                if has_counter {
                    summary.mangle_counter_rules += 1;
                }
                summary.mangle_packets = summary.mangle_packets.saturating_add(pkts);
                if t.contains("tproxy") {
                    summary.has_proxy = true;
                    summary.proxy_rules_count += 1;
                    if has_counter {
                        summary.proxy_counter_rules += 1;
                    }
                    summary.proxy_packets = summary.proxy_packets.saturating_add(pkts);
                }
            }
            "mangle_output" => {
                summary.mangle_output_rules_count += 1;
                if has_counter {
                    summary.mangle_output_counter_rules += 1;
                }
                summary.mangle_output_packets = summary.mangle_output_packets.saturating_add(pkts);
            }
            "proxy" => {
                summary.proxy_rules_count += 1;
                if has_counter {
                    summary.proxy_counter_rules += 1;
                }
                summary.proxy_packets = summary.proxy_packets.saturating_add(pkts);
            }
            _ => {}
        }
    }
    summary
}

#[cfg(feature = "server-inbounds")]
fn build_check_inbounds_result(d: &crate::store::RouterStoreData) -> Value {
    let candidates = crate::core_mgr::CoreManager::candidate_runtime_core_config_paths(
        &d.settings.core_config_path,
    );
    let mut config_path = candidates
        .first()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| d.settings.core_config_path.clone());
    let mut sb_config: Option<Value> = None;
    for p in candidates {
        if let Ok(raw) = std::fs::read_to_string(&p)
            && let Some(parsed) = crate::yaml_codec::parse_json_or_yaml(&raw)
        {
            config_path = p.to_string_lossy().into_owned();
            sb_config = Some(parsed);
            break;
        }
    }
    let (lan_ip, wan_ip) = sys_info::detect_router_ips();
    let (lan_ipv6, wan_ipv6, _) = sys_info::detect_router_ipv6_ips();
    let ddns_domain = detect_openwrt_ddns_domain();
    let external_ip = detect_external_wan_ip_cached(&wan_ip);
    let wan_ipv6_public = i32::from(!wan_ipv6.is_empty() && is_public_routable_ip(&wan_ipv6));
    let wan_public =
        i32::from((!wan_ip.is_empty() && is_public_routable_ip(&wan_ip)) || wan_ipv6_public == 1);

    #[cfg(target_os = "linux")]
    let (fw4_in, fw4_dstnat, ip_addr_out) = {
        let read_chains = |chains: &[&str]| -> String {
            chains
                .iter()
                .filter_map(|chain| {
                    std::process::Command::new("nft")
                        .args(["list", "chain", "inet", "fw4", chain])
                        .output()
                        .ok()
                        .filter(|o| o.status.success())
                        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        let ip_out = crate::net_stack::std_ip_command()
            .args(["-o", "addr", "show"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        (
            read_chains(&["input", "input_wan"]),
            read_chains(&["dstnat_wan", "dstnat"]),
            ip_out,
        )
    };
    #[cfg(target_os = "linux")]
    let mut uci_fw_cache: Option<String> = None;

    #[cfg(not(target_os = "linux"))]
    let ip_addr_out = String::new();
    let router_owned_ips = collect_local_router_ips(&wan_ip, &wan_ipv6, &lan_ip, &ip_addr_out);

    let mut items = Vec::new();
    let mut enabled_count = 0usize;
    let mut requires_public_wan = 0i32;
    let mut public_host_dns_cache: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();

    for srv in d.servers.iter().filter(|s| s.enabled) {
        enabled_count += 1;
        let is_ts = srv.is_tailscale();
        if !is_ts {
            requires_public_wan = 1;
        }
        let is_native_ts = srv.is_native_tailscale();

        let mut tag = format!("srv-{}", srv.id);
        if srv.protocol == "json_inbound"
            && let Ok(parsed) = serde_json::from_str::<Value>(&srv.inbound_json)
            && let Some(t) = parsed.get("tag").and_then(Value::as_str)
            && !t.trim().is_empty()
        {
            tag = t.trim().to_string();
        }

        let listen = if is_ts {
            String::new()
        } else if srv.listen.trim().is_empty() {
            "::".to_string()
        } else {
            srv.listen.trim().to_string()
        };
        let listen_port = if is_ts { 0 } else { srv.listen_port };
        let expected_type = inbound_expected_type(&srv.protocol).to_string();
        let required_proto = inbound_required_proto(srv).to_string();
        let routing_mode = if is_native_ts {
            "native".to_string()
        } else if srv.routing_mode.trim().is_empty() {
            "rules".to_string()
        } else {
            srv.routing_mode.trim().to_string()
        };

        let mut runtime_exists = 0i32;
        let mut runtime_type = String::new();
        let mut runtime_listen = String::new();
        let mut runtime_port = 0u64;
        if is_native_ts {
            runtime_exists = 1;
            runtime_type = expected_type.clone();
        } else {
            let (primary_key, alt_key) =
                if matches!(srv.protocol.as_str(), "tailscale" | "awg" | "wireguard") {
                    ("endpoints", "upstreams")
                } else {
                    ("inbounds", "listeners")
                };
            if let Some(arr) = sb_config
                .as_ref()
                .and_then(|c| c.get(primary_key).or_else(|| c.get(alt_key)))
                .and_then(Value::as_array)
                && let Some(entry) = arr
                    .iter()
                    .find(|item| crate::yaml_codec::extract_inbound_tag(item) == tag.as_str())
            {
                runtime_exists = 1;
                runtime_type = entry
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let raw_listen = entry
                    .get("listen")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                runtime_listen = if let Some((h, p)) = raw_listen.rsplit_once(':')
                    && p.parse::<u16>().is_ok()
                    && (!h.contains(':') || h.starts_with('['))
                {
                    h.trim_start_matches('[').trim_end_matches(']').to_string()
                } else {
                    raw_listen.to_string()
                };
                runtime_port =
                    u64::from(crate::yaml_codec::extract_inbound_port(entry).unwrap_or(0));
            }
        }

        let runtime_ok = if runtime_exists == 1 {
            if is_ts || srv.protocol == "json_inbound" {
                1
            } else if runtime_type == expected_type {
                if matches!(srv.protocol.as_str(), "awg" | "wireguard") && runtime_listen.is_empty()
                {
                    i32::from(runtime_port == u64::from(listen_port))
                } else {
                    i32::from(runtime_listen == listen && runtime_port == u64::from(listen_port))
                }
            } else {
                0
            }
        } else {
            0
        };

        let listening = if is_ts {
            -1
        } else {
            let raw = check_proc_port_listening(&listen, listen_port, &required_proto);
            if runtime_ok == 1 || raw < 0 { raw } else { 0 }
        };

        let firewall_skip_precheck = is_ts
            || srv.protocol == "json_inbound"
            || listen_port == 0
            || (!srv.behind_reverse_proxy && srv.is_loopback_listen());
        #[cfg(target_os = "linux")]
        let (firewall_required, firewall_open, firewall_dnat, firewall_skip_reason) =
            if !firewall_skip_precheck {
                let local_ips = collect_local_router_ips(&wan_ip, &wan_ipv6, &listen, &ip_addr_out);
                let check_port = if srv.behind_reverse_proxy {
                    srv.public_port
                } else {
                    listen_port
                };
                let quick = if check_port > 0 {
                    check_fw4_port_open_with_redirects(
                        &fw4_in,
                        &fw4_dstnat,
                        "",
                        check_port,
                        &required_proto,
                        &local_ips,
                    )
                } else {
                    -1
                };
                let uci_fw = if quick == 1 || (srv.behind_reverse_proxy && srv.public_port == 0) {
                    ""
                } else {
                    uci_fw_cache
                        .get_or_insert_with(|| {
                            std::process::Command::new("uci")
                                .args(["show", "firewall"])
                                .output()
                                .ok()
                                .filter(|o| o.status.success())
                                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                                .unwrap_or_default()
                        })
                        .as_str()
                };
                assess_inbound_firewall(
                    is_ts,
                    &srv.protocol,
                    &listen,
                    listen_port,
                    srv.open_firewall_port,
                    srv.behind_reverse_proxy,
                    srv.public_port,
                    &required_proto,
                    &fw4_in,
                    &fw4_dstnat,
                    uci_fw,
                    &local_ips,
                )
            } else {
                let reason = if srv.behind_reverse_proxy {
                    "reverse_proxy"
                } else if srv.is_loopback_listen() {
                    "local_listen"
                } else {
                    ""
                };
                (0, -1, String::new(), reason)
            };
        #[cfg(not(target_os = "linux"))]
        let (firewall_required, firewall_open, firewall_dnat, firewall_skip_reason) =
            if firewall_skip_precheck {
                let reason = if srv.behind_reverse_proxy {
                    "reverse_proxy"
                } else if srv.is_loopback_listen() {
                    "local_listen"
                } else {
                    ""
                };
                (0, -1, String::new(), reason)
            } else if srv.behind_reverse_proxy {
                (0, -1, String::new(), "reverse_proxy")
            } else if !srv.open_firewall_port {
                (0, -1, String::new(), "auto_open_disabled")
            } else {
                (1, -1, String::new(), "")
            };

        let routes_configured = if is_native_ts {
            1
        } else if routing_mode == "rules" {
            i32::from(
                runtime_exists == 1
                    && route_rules_slice(sb_config.as_ref()).is_some_and(|r| !r.is_empty()),
            )
        } else {
            let route_tag = if srv.protocol == "shadowtls" {
                format!("{tag}-inner")
            } else {
                tag.clone()
            };
            i32::from(
                has_route_rule_for_inbound(sb_config.as_ref(), &route_tag)
                    || has_route_rule_for_inbound(sb_config.as_ref(), &tag),
            )
        };

        let public_host = srv.public_host.trim().to_string();
        let mut public_host_ips_vec = Vec::new();
        let (mut resolved, mut public_ip, mut matches_wan, mut public_host_local) =
            (-1i32, -1i32, -1i32, 0i32);
        if srv.protocol != "json_inbound"
            && !(is_ts && public_host.is_empty())
            && !public_host.is_empty()
        {
            let cache_key = crate::config_gen::extract_host_only(&public_host)
                .trim()
                .to_ascii_lowercase();
            public_host_ips_vec = if let Some(cached) = public_host_dns_cache.get(&cache_key) {
                cached.clone()
            } else {
                let resolved_ips = resolve_public_host_ips_list_with_fakeip(
                    &public_host,
                    &d.settings.fakeip_inet4_range,
                    &d.settings.fakeip_inet6_range,
                );
                public_host_dns_cache.insert(cache_key, resolved_ips.clone());
                resolved_ips
            };
            if public_host_ips_vec.is_empty() {
                resolved = 0;
            } else {
                resolved = 1;
                public_ip = i32::from(
                    public_host_ips_vec
                        .iter()
                        .all(|ip| is_public_routable_ip(ip)),
                );
                if public_ip == 0 {
                    public_host_local = i32::from(evaluate_public_host_locality(
                        &public_host_ips_vec,
                        &router_owned_ips,
                        &lan_ip,
                        &lan_ipv6,
                        &wan_ip,
                        &wan_ipv6,
                    ));
                }
                if wan_public == 1 || (public_ip == 1 && !external_ip.is_empty()) {
                    matches_wan = i32::from(public_host_ips_vec.iter().any(|ip| {
                        (!wan_ip.is_empty() && ip == &wan_ip)
                            || (!wan_ipv6.is_empty() && ip == &wan_ipv6)
                            || (!external_ip.is_empty() && ip == &external_ip)
                    }));
                }
            }
        }

        items.push(json!({
            "section": srv.id,
            "label": if srv.label.is_empty() { &srv.id } else { &srv.label },
            "protocol": srv.protocol,
            "routing_mode": routing_mode,
            "tag": tag,
            "listen": listen,
            "listen_port": listen_port,
            "public_host": public_host,
            "public_port": srv.public_port,
            "effective_public_port": srv.effective_public_port(),
            "behind_reverse_proxy": i32::from(srv.behind_reverse_proxy),
            "public_host_ips": public_host_ips_vec.join(" "),
            "expected_type": expected_type,
            "required_proto": required_proto,
            "runtime_exists": runtime_exists,
            "runtime_type": runtime_type,
            "runtime_listen": runtime_listen,
            "runtime_port": runtime_port,
            "runtime_ok": runtime_ok,
            "listening": listening,
            "open_firewall_port": i32::from(srv.open_firewall_port),
            "firewall_required": firewall_required,
            "firewall_open": firewall_open,
            "firewall_dnat": firewall_dnat,
            "firewall_skip_reason": firewall_skip_reason,
            "port_conflict": 0,
            "port_conflict_owners": "",
            "routes_configured": routes_configured,
            "public_host_resolved": resolved,
            "public_host_public": public_ip,
            "public_host_matches_wan": matches_wan,
            "public_host_local": public_host_local,
        }));
    }

    json!({
        "success": true,
        "enabled_count": enabled_count,
        "config_path": config_path,
        "wan_ip": wan_ip,
        "lan_ip": lan_ip,
        "external_ip": external_ip,
        "ddns_domain": ddns_domain,
        "wan_ipv6": wan_ipv6,
        "wan_ipv6_public": wan_ipv6_public,
        "wan_public": wan_public,
        "requires_public_wan": requires_public_wan,
        "items": items,
    })
}

fn is_public_routable_ip(ip_str: &str) -> bool {
    let Ok(addr) = ip_str.parse::<std::net::IpAddr>() else {
        return false;
    };
    match addr {
        std::net::IpAddr::V4(v4) => {
            let o = v4.octets();
            !(v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_multicast()
                || v4.is_broadcast()
                || v4.is_unspecified()
                || (o[0] == 100 && (o[1] & 0xc0) == 64)
                || (o[0] == 198 && (o[1] & 0xfe) == 18))
        }
        std::net::IpAddr::V6(v6) => {
            if v6.is_loopback() || v6.is_multicast() || v6.is_unspecified() {
                return false;
            }
            let seg0 = v6.segments()[0];
            !((seg0 & 0xfe00) == 0xfc00 || (seg0 & 0xffc0) == 0xfe80)
        }
    }
}

#[cfg(feature = "server-inbounds")]
fn evaluate_public_host_locality(
    resolved_ips: &[String],
    router_owned_ips: &[String],
    lan_ip: &str,
    lan_ipv6: &str,
    wan_ip: &str,
    wan_ipv6: &str,
) -> bool {
    !resolved_ips.is_empty()
        && resolved_ips.iter().all(|ip| {
            (!wan_ip.is_empty() && ip == wan_ip)
                || (!lan_ip.is_empty() && ip == lan_ip)
                || (!wan_ipv6.is_empty() && ip == wan_ipv6)
                || (!lan_ipv6.is_empty() && ip == lan_ipv6)
                || router_owned_ips.iter().any(|owned| owned == ip)
        })
}

#[cfg_attr(not(all(target_os = "linux", not(test))), allow(dead_code))]
fn parse_openwrt_ddns_domain_from_uci(raw: &str) -> String {
    let mut in_service = false;
    let mut enabled = false;
    let mut lookup_host = String::new();
    let mut domain = String::new();

    let flush_section = |in_srv: bool, en: bool, lh: &str, dom: &str| -> Option<String> {
        if !in_srv || !en {
            return None;
        }
        let candidate = if !lh.is_empty() { lh } else { dom }.trim();
        if candidate.is_empty()
            || !candidate.contains('.')
            || candidate.eq_ignore_ascii_case("yourhost.example.com")
            || candidate.ends_with(".example.com")
        {
            return None;
        }
        Some(candidate.to_string())
    };

    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if let Some(rest) = t.strip_prefix("config ") {
            if let Some(found) = flush_section(in_service, enabled, &lookup_host, &domain) {
                return found;
            }
            let kind = rest.split_whitespace().next().unwrap_or("");
            in_service = kind == "service";
            enabled = false;
            lookup_host.clear();
            domain.clear();
            continue;
        }
        if !in_service {
            continue;
        }
        if let Some(rest) = t.strip_prefix("option ") {
            let mut parts = rest.splitn(2, char::is_whitespace);
            let key = parts.next().unwrap_or("").trim();
            let val = parts
                .next()
                .unwrap_or("")
                .trim()
                .trim_matches('\'')
                .trim_matches('"')
                .trim();
            match key {
                "enabled" => enabled = val == "1" || val.eq_ignore_ascii_case("true"),
                "lookup_host" => lookup_host = val.to_string(),
                "domain" => domain = val.to_string(),
                _ => {}
            }
        }
    }
    flush_section(in_service, enabled, &lookup_host, &domain).unwrap_or_default()
}

fn detect_openwrt_ddns_domain() -> String {
    #[cfg(all(target_os = "linux", not(test)))]
    {
        for p in ["/etc/config/ddns", "/opt/etc/config/ddns"] {
            if let Ok(raw) = std::fs::read_to_string(p) {
                let d = parse_openwrt_ddns_domain_from_uci(&raw);
                if !d.is_empty() {
                    return d;
                }
            }
        }
    }
    String::new()
}

#[cfg_attr(not(all(target_os = "linux", not(test))), allow(dead_code))]
fn parse_cloudflare_trace_ip(raw: &str) -> Option<String> {
    for line in raw.lines() {
        if let Some(ip) = line.trim().strip_prefix("ip=") {
            let trimmed = ip.trim();
            if is_public_routable_ip(trimmed) {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn detect_external_wan_ip_cached(wan_ip: &str) -> String {
    let wan_trimmed = wan_ip.trim();
    if !wan_trimmed.is_empty() && is_public_routable_ip(wan_trimmed) {
        return wan_trimmed.to_string();
    }
    #[cfg(all(target_os = "linux", not(test)))]
    {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let cache_path = crate::store::runtime_state_dir().join("external-wan-ip.json");
        if let Ok(raw) = std::fs::read_to_string(&cache_path)
            && let Ok(cached) = serde_json::from_str::<Value>(&raw)
            && cached.get("wan_ip").and_then(Value::as_str) == Some(wan_trimmed)
        {
            let ts = cached.get("ts").and_then(Value::as_u64).unwrap_or(0);
            let ext = cached
                .get("external_ip")
                .and_then(Value::as_str)
                .unwrap_or("");
            let ttl = if ext.is_empty() { 60 } else { 300 };
            if now.saturating_sub(ts) < ttl {
                return ext.to_string();
            }
        }

        let mut detected = String::new();
        if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()
        {
            detected = rt.block_on(async {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                for target in ["1.1.1.1:80", "1.0.0.1:80"] {
                    let Ok(addr) = target.parse::<std::net::SocketAddr>() else {
                        continue;
                    };
                    let Ok(Ok(mut stream)) = tokio::time::timeout(
                        Duration::from_millis(1200),
                        crate::net_stack::connect_tcp_bypass(addr),
                    )
                    .await
                    else {
                        continue;
                    };
                    let host = addr.ip();
                    let req = format!(
                        "GET /cdn-cgi/trace HTTP/1.1\r\nHost: {host}\r\nUser-Agent: tachyon\r\nConnection: close\r\n\r\n"
                    );
                    let io_res = tokio::time::timeout(Duration::from_millis(1200), async {
                        stream.write_all(req.as_bytes()).await?;
                        let mut buf = [0u8; 2048];
                        let mut total = 0usize;
                        while total < buf.len() {
                            match stream.read(&mut buf[total..]).await {
                                Ok(0) => break,
                                Ok(n) => total += n,
                                Err(_) => break,
                            }
                        }
                        Ok::<String, std::io::Error>(
                            String::from_utf8_lossy(&buf[..total]).into_owned(),
                        )
                    })
                    .await;
                    if let Ok(Ok(body)) = io_res
                        && let Some(ip) = parse_cloudflare_trace_ip(&body)
                    {
                        return ip;
                    }
                }
                String::new()
            });
        }

        let _ = std::fs::create_dir_all(crate::store::runtime_state_dir());
        let _ = std::fs::write(
            &cache_path,
            serde_json::to_string(&json!({
                "wan_ip": wan_trimmed,
                "external_ip": detected,
                "ts": now,
            }))
            .unwrap_or_default(),
        );
        detected
    }
    #[cfg(not(all(target_os = "linux", not(test))))]
    {
        String::new()
    }
}

fn push_infra_endpoint(
    raw: &str,
    ips: &mut std::collections::HashSet<String>,
    hosts: &mut std::collections::HashSet<String>,
) {
    let mut s = raw.trim();
    if s.is_empty() {
        return;
    }
    if let Some((_, after_scheme)) = s.split_once("://") {
        s = after_scheme;
    }
    s = s.split(['/', '?', '#']).next().unwrap_or(s).trim();
    if let Some((_, after_at)) = s.rsplit_once('@') {
        s = after_at.trim();
    }
    let host = if let Some(rest) = s.strip_prefix('[') {
        rest.split_once(']')
            .map(|(ip6, _)| ip6)
            .unwrap_or(rest)
            .trim()
    } else if s.parse::<std::net::IpAddr>().is_ok() {
        s
    } else if let Some((h, port_part)) = s.rsplit_once(':')
        && port_part.chars().all(|c| c.is_ascii_digit())
    {
        h.trim()
    } else {
        s
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || host == "localhost" {
        return;
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        if !ip.is_loopback() && !ip.is_unspecified() {
            ips.insert(ip.to_string());
        }
    } else {
        hosts.insert(host);
    }
}

fn collect_infra_from_json_value(
    val: &Value,
    ips: &mut std::collections::HashSet<String>,
    hosts: &mut std::collections::HashSet<String>,
) {
    match val {
        Value::Object(map) => {
            for key in ["server", "address", "server_address", "endpoint"] {
                if let Some(s) = map.get(key).and_then(Value::as_str) {
                    push_infra_endpoint(s, ips, hosts);
                }
            }
            if let Some(peers) = map.get("peers").and_then(Value::as_array) {
                for peer in peers {
                    collect_infra_from_json_value(peer, ips, hosts);
                }
            }
        }
        Value::Array(arr) => {
            for item in arr {
                collect_infra_from_json_value(item, ips, hosts);
            }
        }
        _ => {}
    }
}

use crate::store::url_encode_component;

pub(crate) fn ui_prefs_file_path() -> PathBuf {
    json_sections_path()
        .parent()
        .map(|p| p.join("ui-prefs.json"))
        .unwrap_or_else(|| crate::platform::paths().data_dir.join("ui-prefs.json"))
}

fn read_ui_prefs_from_path(path: &Path) -> Option<Value> {
    let raw = std::fs::read_to_string(path).ok()?;
    let val = serde_json::from_str::<Value>(&raw).ok()?;
    val.is_object().then_some(val)
}

fn write_ui_prefs_to_path(path: &Path, val: &Value) {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = crypto_gen::write_json_if_changed(path, val);
}

pub(crate) fn read_ui_prefs_json() -> Value {
    read_uci_ui_prefs()
}

pub(crate) fn write_ui_prefs_patch(patch: &Value) -> Value {
    write_uci_ui_prefs(patch)
}

pub(crate) fn apply_ui_prefs_to_settings(
    settings: &mut crate::store::GlobalSettings,
    merged: &Value,
) {
    if let Some(mode) = merged.get("ui_mode").and_then(Value::as_str) {
        settings.ui_mode = crate::store::normalize_ui_mode(mode);
    }
    if let Some(pos) = merged.get("sidebar_pos").and_then(Value::as_str) {
        let p = pos.trim();
        if matches!(p, "left" | "top" | "right") {
            settings.sidebar_pos = p.to_string();
        }
    }
    if let Some(theme) = merged
        .get("accent_theme")
        .or_else(|| merged.get("theme_accent"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        settings.accent_theme = theme.to_string();
    }
    if let Some(collapsed) = merged.get("sidebar_collapsed").and_then(Value::as_bool) {
        settings.sidebar_collapsed = collapsed;
    }
    if let Some(views) = merged.get("studio_views") {
        if views.is_object() {
            if let Ok(serialized) = serde_json::to_string(views) {
                settings.studio_views_json = serialized;
            }
        } else if let Some(raw) = views.as_str()
            && serde_json::from_str::<Value>(raw).is_ok_and(|v| v.is_object())
        {
            settings.studio_views_json = raw.to_string();
        }
    }
}

fn read_uci_ui_prefs() -> Value {
    if let Some(val) = read_ui_prefs_from_path(&ui_prefs_file_path()) {
        return val;
    }
    if let Ok(store) = json_sections_store().read()
        && let Some(raw) = store
            .get("settings")
            .and_then(|s| s.get("ui_prefs_json"))
            .and_then(Value::as_str)
        && let Ok(val) = serde_json::from_str::<Value>(raw)
        && val.is_object()
    {
        return val;
    }
    json!({})
}

fn write_uci_ui_prefs(patch: &Value) -> Value {
    let mut current = read_uci_ui_prefs();
    if let (Some(cur_obj), Some(patch_obj)) = (current.as_object_mut(), patch.as_object()) {
        for (k, v) in patch_obj {
            cur_obj.insert(k.clone(), v.clone());
        }
    }
    write_ui_prefs_to_path(&ui_prefs_file_path(), &current);
    let serialized = serde_json::to_string(&current).unwrap_or_else(|_| "{}".to_string());
    if let Ok(mut store) = json_sections_store().write() {
        let next_idx = next_section_index(&store);
        let sec = store.entry("settings".to_string()).or_insert_with(|| {
            json!({
                ".anonymous": false,
                ".type": "settings",
                ".name": "settings",
                ".index": next_idx
            })
        });
        if let Some(sec_obj) = sec.as_object_mut() {
            sec_obj.insert("ui_prefs_json".to_string(), Value::String(serialized));
        }
        persist_json_sections(&store);
    }
    current
}

#[cfg(feature = "ai-doctor")]
fn map_pipeline_node_status(doc: &diagnostics::DoctorReport, node_id: &str) -> &'static str {
    let raw = doc
        .pipeline_nodes
        .iter()
        .find(|n| n.get("id").and_then(Value::as_str) == Some(node_id))
        .and_then(|n| n.get("status"))
        .and_then(Value::as_str)
        .unwrap_or("ok");
    match raw {
        "ok" => "OK",
        "warn" => "WARN",
        _ => "FAIL",
    }
}

#[cfg(feature = "ai-doctor")]
fn status_severity_rank(status: &str) -> u8 {
    match status {
        "FAIL" => 2,
        "WARN" => 1,
        _ => 0,
    }
}

#[cfg(feature = "ai-doctor")]
fn extract_ai_doctor_query(rest: &[String]) -> Option<&str> {
    rest.iter()
        .map(String::as_str)
        .map(str::trim)
        .find(|s| !s.is_empty() && !s.starts_with("--"))
}

#[cfg(feature = "ai-doctor")]
const AI_DOCTOR_JOB_STALE_SECS: u64 = 360;

#[cfg(feature = "ai-doctor")]
#[derive(Default)]
struct AiDoctorJobState {
    job_id: String,
    running: bool,
    started_at: u64,
    result: Option<Value>,
}

#[cfg(feature = "ai-doctor")]
fn ai_doctor_job_state() -> &'static std::sync::Mutex<AiDoctorJobState> {
    static AI_DOCTOR_JOB: std::sync::OnceLock<std::sync::Mutex<AiDoctorJobState>> =
        std::sync::OnceLock::new();
    AI_DOCTOR_JOB.get_or_init(|| std::sync::Mutex::new(AiDoctorJobState::default()))
}

#[cfg(feature = "ai-doctor")]
fn next_ai_doctor_job_id() -> String {
    static SEQ: PortableAtomicU64 = PortableAtomicU64::new(1);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("rust-ai-doc-{}-{seq}", crate::store::unix_now_u64())
}

#[cfg(feature = "ai-doctor")]
async fn compute_ubus_ai_doctor_payload(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    query: Option<&str>,
    job_id: &str,
) -> Value {
    let cache_path_buf = crate::store::runtime_state_dir()
        .join("ui-state")
        .join("ai-doctor-last.json");
    let cache_path = cache_path_buf.as_path();

    let (ai_res, doc) = Box::pin(crate::ai_doctor::run_ai_doctor_v4_with_report(
        state, core, query, None,
    ))
    .await;
    let score = ((doc.checks_passed * 100) / doc.checks_total.max(1)) as u32;

    let wan_status = map_pipeline_node_status(&doc, "wan");
    let dns_status = map_pipeline_node_status(&doc, "dns_fakeip");
    let out_status = map_pipeline_node_status(&doc, "outbounds");
    let core_status = [
        "core_process",
        "config_sync",
        "nftables",
        "resources",
        "binary",
        "clock",
    ]
    .iter()
    .map(|id| map_pipeline_node_status(&doc, id))
    .max_by_key(|st| status_severity_rank(st))
    .unwrap_or("OK");

    let nodes = json!([
        { "name": "WAN", "status": wan_status },
        { "name": "DNS", "status": dns_status },
        { "name": "Core", "status": core_status },
        { "name": "Outbound", "status": out_status },
    ]);

    let mut quick_fixes: Vec<String> = Vec::new();
    if let Some(plan) = ai_res.get("remediation_plan").and_then(Value::as_array) {
        for item in plan {
            if item.get("advisory_only").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            if let Some(fix_id) = item
                .get("fix_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                && !quick_fixes.iter().any(|existing| existing == fix_id)
            {
                quick_fixes.push(fix_id.to_string());
            }
        }
    }
    if quick_fixes.is_empty() {
        for f in &doc.findings {
            if f.suppressed_by.is_none() {
                let fix_id = f.quick_fix_id.trim();
                if !fix_id.is_empty() && !quick_fixes.iter().any(|existing| existing == fix_id) {
                    quick_fixes.push(fix_id.to_string());
                }
            }
        }
    }

    let report = ai_res
        .get("analysis")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&doc.summary);

    let payload = json!({
        "success": true,
        "async": false,
        "running": false,
        "completed": true,
        "status": "completed",
        "job_id": job_id,
        "score": score,
        "report": report,
        "quick_fixes": quick_fixes,
        "nodes": nodes,
        "mode": ai_res.get("mode").cloned().unwrap_or(Value::Null),
        "provider": ai_res.get("provider").cloned().unwrap_or(Value::Null),
        "model": ai_res.get("model").cloned().unwrap_or(Value::Null),
        "root_cause": ai_res.get("root_cause").cloned().unwrap_or(Value::Null),
        "confidence": ai_res.get("confidence").cloned().unwrap_or(Value::Null),
        "tool_trace": ai_res.get("tool_trace").cloned().unwrap_or_else(|| json!([])),
        "rag_docs": ai_res.get("rag_docs").cloned().unwrap_or_else(|| json!([])),
        "remediation_plan": ai_res.get("remediation_plan").cloned().unwrap_or_else(|| json!([])),
        "similar_incidents": ai_res.get("similar_incidents").cloned().unwrap_or_else(|| json!([])),
        "pipeline_nodes": doc.pipeline_nodes,
        "llm_error": ai_res.get("llm_error").cloned().unwrap_or(Value::Null),
    });

    if let Some(parent) = cache_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(raw) = serde_json::to_string(&payload) {
        let _ = crypto_gen::write_file_if_changed(cache_path, raw.as_bytes());
    }
    payload
}

#[cfg(feature = "ai-doctor")]
pub(crate) async fn read_ai_doctor_last_cached() -> Value {
    let now = crate::store::unix_now_u64();
    let running = {
        let mut st = ai_doctor_job_state()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if st.running && now.saturating_sub(st.started_at) < AI_DOCTOR_JOB_STALE_SECS {
            Some(json!({
                "success": true,
                "async": true,
                "running": true,
                "completed": false,
                "status": "running",
                "job_id": st.job_id,
            }))
        } else {
            if st.running {
                st.running = false;
            }
            st.result.clone()
        }
    };
    if let Some(val) = running {
        return val;
    }
    let cache_path = crate::store::runtime_state_dir()
        .join("ui-state")
        .join("ai-doctor-last.json");
    if let Ok(raw) = tokio::fs::read_to_string(&cache_path).await
        && let Ok(cached) = serde_json::from_str::<Value>(&raw)
        && cached.is_object()
    {
        return cached;
    }
    json!({
        "success": false,
        "status": "idle",
        "running": false,
        "completed": false,
        "error": "Нет завершённого отчёта AI Doctor",
    })
}

async fn build_ubus_ai_doctor_payload(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    method: &str,
    rest: &[String],
) -> Value {
    #[cfg(not(feature = "ai-doctor"))]
    {
        let _ = (state, core, method, rest);
        requires_full_json()
    }
    #[cfg(feature = "ai-doctor")]
    {
        let cache_path_buf = crate::store::runtime_state_dir()
            .join("ui-state")
            .join("ai-doctor-last.json");
        let cache_path = cache_path_buf.as_path();
        if method == "ai_doctor_last"
            && let Ok(raw) = tokio::fs::read_to_string(cache_path).await
            && let Ok(cached) = serde_json::from_str::<Value>(&raw)
            && cached.is_object()
        {
            return cached;
        }

        let is_status = rest.iter().any(|s| s.trim() == "--status");
        let is_async = rest.iter().any(|s| s.trim() == "--async");
        let now = crate::store::unix_now_u64();

        if is_status {
            let job_snapshot = {
                let mut st = ai_doctor_job_state()
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if st.running && now.saturating_sub(st.started_at) < AI_DOCTOR_JOB_STALE_SECS {
                    Some(json!({
                        "success": true,
                        "async": true,
                        "running": true,
                        "completed": false,
                        "status": "running",
                        "job_id": st.job_id,
                    }))
                } else {
                    if st.running {
                        st.running = false;
                    }
                    st.result.clone()
                }
            };
            if let Some(val) = job_snapshot {
                return val;
            }
            if let Ok(raw) = tokio::fs::read_to_string(cache_path).await
                && let Ok(cached) = serde_json::from_str::<Value>(&raw)
                && cached.is_object()
            {
                return cached;
            }
            return json!({
                "success": false,
                "async": true,
                "running": false,
                "completed": false,
                "status": "idle",
                "error": "Нет активной или завершённой задачи AI Doctor",
            });
        }

        let query = extract_ai_doctor_query(rest);

        if is_async {
            let new_job_id = {
                let mut st = ai_doctor_job_state()
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if st.running && now.saturating_sub(st.started_at) < AI_DOCTOR_JOB_STALE_SECS {
                    return json!({
                        "success": true,
                        "async": true,
                        "running": true,
                        "completed": false,
                        "status": "running",
                        "job_id": st.job_id,
                    });
                }
                let job_id = next_ai_doctor_job_id();
                st.job_id = job_id.clone();
                st.running = true;
                st.started_at = now;
                st.result = None;
                job_id
            };

            let state_bg = Arc::clone(state);
            let core_bg = Arc::clone(core);
            let query_bg = query.map(str::to_string);
            let job_id_bg = new_job_id.clone();
            tokio::spawn(async move {
                let payload = Box::pin(compute_ubus_ai_doctor_payload(
                    &state_bg,
                    &core_bg,
                    query_bg.as_deref(),
                    &job_id_bg,
                ))
                .await;
                let mut st = ai_doctor_job_state()
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if st.job_id == job_id_bg {
                    st.running = false;
                    st.result = Some(payload);
                }
            });

            return json!({
                "success": true,
                "async": true,
                "running": true,
                "completed": false,
                "status": "running",
                "job_id": new_job_id,
            });
        }

        let job_id = next_ai_doctor_job_id();
        {
            let mut st = ai_doctor_job_state()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            st.job_id = job_id.clone();
            st.running = true;
            st.started_at = now;
            st.result = None;
        }
        let payload = Box::pin(compute_ubus_ai_doctor_payload(state, core, query, &job_id)).await;
        {
            let mut st = ai_doctor_job_state()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if st.job_id == job_id {
                st.running = false;
                st.result = Some(payload.clone());
            }
        }
        payload
    }
}

async fn execute_cli_lightweight_methods(
    method: &str,
    rest: &[String],
    state: &Arc<AppState>,
) -> Option<CliExecOutput> {
    match method {
        "component_action_log" => {
            let job_id = rest.first().map(String::as_str).unwrap_or("");
            let offset = rest
                .get(1)
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0);
            let out = crate::updater::read_job_log(job_id, offset);
            Some((0, format!("{out}\n"), String::new()))
        }
        "check_logs" | "check_sing_box_logs" | "check_tachyon_core_logs" => {
            let core_only = method != "check_logs";
            let (core_running, core_pid, core_version, recent_logs) = {
                let live = state.live.read().await;
                (
                    live.core_running,
                    live.core_pid,
                    live.core_version.clone(),
                    live.recent_logs.clone(),
                )
            };
            let mut text = build_ui_logs_text(
                state,
                core_running,
                core_pid,
                &core_version,
                &recent_logs,
                core_only,
            );
            if !core_only {
                let syslog = read_syslog_tachyon_lines().await;
                if !syslog.trim().is_empty() {
                    text.push_str("\n--- syslog (tachyon) ---\n");
                    text.push_str(syslog.trim_end());
                    text.push('\n');
                }
            }
            if text.trim_end().lines().count() <= 2 {
                text.push_str("\nNo log entries yet.\n");
            }
            Some((0, text, String::new()))
        }
        _ => None,
    }
}

async fn execute_pure_rust_tachyon_cli(
    method: &str,
    rest: &[String],
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> CliExecOutput {
    if let Some(res) = execute_cli_lightweight_methods(method, rest, state).await {
        return res;
    }
    let d = Box::new(state.data.read().await.clone());
    let live = Box::new(state.live.read().await.clone());

    if let Some(res) = execute_cli_part_early_boxed(method, rest, state, core, &d, &live).await {
        return res;
    }
    if let Some(res) = execute_cli_part_components_boxed(method, rest, state, core, &d).await {
        return res;
    }
    if let Some(res) = execute_cli_part_dns_fuzzer_boxed(method, rest, state, core).await {
        return res;
    }
    execute_cli_part_routes_state_boxed(method, rest, state, core, &d, &live).await
}

#[inline(never)]
fn execute_cli_part_early_boxed<'a>(
    method: &'a str,
    rest: &'a [String],
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    d: &'a crate::store::RouterStoreData,
    live: &'a crate::store::LiveTelemetry,
) -> BoxedCliFuture<'a, Option<CliExecOutput>> {
    Box::pin(execute_cli_part_early(method, rest, state, core, d, live))
}

#[inline(never)]
fn execute_cli_part_components_boxed<'a>(
    method: &'a str,
    rest: &'a [String],
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    d: &'a crate::store::RouterStoreData,
) -> BoxedCliFuture<'a, Option<CliExecOutput>> {
    Box::pin(execute_cli_part_components(method, rest, state, core, d))
}

#[inline(never)]
fn execute_cli_part_dns_fuzzer_boxed<'a>(
    method: &'a str,
    rest: &'a [String],
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> BoxedCliFuture<'a, Option<CliExecOutput>> {
    Box::pin(execute_cli_part_dns_fuzzer(method, rest, state, core))
}

#[inline(never)]
fn execute_cli_part_routes_state_boxed<'a>(
    method: &'a str,
    rest: &'a [String],
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    d: &'a crate::store::RouterStoreData,
    live: &'a crate::store::LiveTelemetry,
) -> BoxedCliFuture<'a, CliExecOutput> {
    Box::pin(execute_cli_part_routes_state(
        method, rest, state, core, d, live,
    ))
}

async fn execute_cli_part_early(
    method: &str,
    rest: &[String],
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    d: &crate::store::RouterStoreData,
    live: &crate::store::LiveTelemetry,
) -> Option<CliExecOutput> {
    match method {
        "check_proxy" => {
            let (code, text) =
                Box::pin(diagnostics::run_proxy_check_cli(d, live.core_running)).await;
            return Some((code, text, String::new()));
        }
        "global_check" => {
            let masked = rest.first().map(String::as_str) == Some("masked");
            let sys = sys_info::collect_host_info();
            let doc = Box::pin(diagnostics::run_local_doctor_with_core(state, core)).await;
            let score = ((doc.checks_passed * 100) / doc.checks_total.max(1)) as u32;
            let mut report = String::new();
            report.push_str("=== Tachyon Diagnostic Report ===\n");
            report.push_str(&format!(
                "Router: {} ({})\n",
                sys.router_model, sys.openwrt_release
            ));
            report.push_str(&format!("Kernel: {} ({})\n", sys.os, sys.arch));
            report.push_str(&format!(
                "Memory: {} MB used / {} MB total\n",
                sys.memory_used_mb, sys.memory_total_mb
            ));
            report.push_str(&format!(
                "Engine: tachyon-core {} (running: {})\n",
                live.core_version, live.core_running
            ));
            report.push_str(&format!(
                "Sections: {} | Outbounds: {} | Conditions: {}\n",
                d.sections.len(),
                d.outbound_sources.len(),
                d.conditions.len()
            ));
            report.push_str(&format!(
                "DNS Type: {} | Servers: {}\n",
                d.settings.dns_type,
                if masked {
                    "[REDACTED]".to_string()
                } else {
                    d.settings.dns_servers.join(", ")
                }
            ));
            report.push_str(&format!("Health Score: {score}/100 ({})\n", doc.summary));
            for f in &doc.findings {
                report.push_str(&format!(
                    " - [{}] {}: {}\n",
                    f.severity.to_uppercase(),
                    f.title,
                    f.detail
                ));
            }
            return Some((0, report, String::new()));
        }
        _ => {}
    }

    let out_val = match method {
        "check_sing_box" | "check_tachyon_core" | "check_core" => {
            let wan6_cache = tokio::task::spawn_blocking(crate::store::probe_wan6_runtime_state)
                .await
                .unwrap_or_default();
            let ipv6_active =
                crate::store::resolve_effective_ipv6_state(&d.settings, wan6_cache.wan6_available)
                    .is_active();
            build_core_health_check_payload(d, live, ipv6_active)
        }
        "check_dns" | "check_dns_available" => {
            let dns_srv = d
                .settings
                .dns_servers
                .first()
                .cloned()
                .unwrap_or_else(|| "1.1.1.1".to_string());
            let boot_srv = d
                .settings
                .bootstrap_dns_servers
                .first()
                .cloned()
                .unwrap_or_else(|| "1.1.1.1".to_string());
            let dns_probe = Box::pin(diagnostics::run_dns_check_with_engine(
                core,
                "www.youtube.com",
            ))
            .await;
            let dns_ok = dns_probe_succeeded(&dns_probe);
            let boot_target = resolve_dns_bench_target(&boot_srv, "udp");
            let boot_ok = tokio::time::timeout(
                Duration::from_millis(800),
                tokio::net::TcpStream::connect(&boot_target),
            )
            .await
            .is_ok_and(|r| r.is_ok())
                || boot_srv.parse::<std::net::IpAddr>().is_ok() && dns_ok;
            let is_entware = crate::platform::is_entware();
            let (dns_on_router, dhcp_config_status, dns_router_label, dhcp_config_label) =
                if is_entware {
                    let mode = normalize_entware_dns_mode(&d.settings.entware_dns_mode);
                    let dns_port = if mode == "override" {
                        53
                    } else if d.settings.entware_dns_port > 0 {
                        d.settings.entware_dns_port
                    } else {
                        1053
                    };
                    let core_listening = check_proc_port_listening("0.0.0.0", dns_port, "udp") == 1
                        || check_proc_port_listening("127.0.0.1", dns_port, "udp") == 1
                        || check_proc_port_listening("127.0.0.42", dns_port, "udp") == 1
                        || live.core_running;
                    let dhcp_ok = match mode {
                        "override" => core_listening,
                        "manual" => true,
                        _ => crate::net_stack_iptables::check_entware_dns_redirect_active().await,
                    };
                    let router_lbl = if mode == "override" {
                        "127.0.0.1:53 (override)".to_string()
                    } else {
                        format!("DNS :53 → 127.0.0.1:{dns_port}")
                    };
                    let dhcp_lbl = match mode {
                        "override" => "opkg dns-override → :53".to_string(),
                        "manual" => "manual (dont_touch_dhcp)".to_string(),
                        _ => format!("iptables TACHYON_DNS_NAT → :{dns_port}"),
                    };
                    (core_listening, dhcp_ok, Some(router_lbl), Some(dhcp_lbl))
                } else {
                    let dnsmasq = sys_info::collect_dnsmasq_status();
                    let dns_on_router = dnsmasq.running
                        || check_proc_port_listening("0.0.0.0", 53, "udp") == 1
                        || live.core_running;
                    (dns_on_router, dnsmasq.running, None, None)
                };
            let mut payload = json!({
                "dns_type": d.settings.dns_type,
                "dns_server": dns_srv,
                "dns_status": i32::from(dns_ok),
                "dns_server_count": d.settings.dns_servers.len().max(1),
                "dns_server_index": 0,
                "bootstrap_dns_server": boot_srv,
                "bootstrap_dns_status": i32::from(boot_ok),
                "bootstrap_dns_server_count": d.settings.bootstrap_dns_servers.len().max(1),
                "bootstrap_dns_server_index": 0,
                "dns_on_router": i32::from(dns_on_router),
                "dhcp_config_status": i32::from(dhcp_config_status),
                "dont_touch_dhcp": i32::from(d.settings.dont_touch_dhcp || (is_entware && normalize_entware_dns_mode(&d.settings.entware_dns_mode) == "manual")),
                "probe": dns_probe,
            });
            #[cfg(feature = "monitoring-full")]
            {
                let local_dns_addr = diagnostics::local_dns_probe_addr_for(
                    crate::platform::detect_platform(),
                    &d.settings,
                );
                let dns_path_report = crate::dns_doctor::run_dns_path_audit(
                    local_dns_addr,
                    &d.settings,
                    live.core_running,
                    live.wan_healthy,
                    live.dns_upstream_errors,
                    false,
                )
                .await;
                let local_cls = dns_path_report
                    .local_probe
                    .as_ref()
                    .map(|p| p.classification.clone())
                    .unwrap_or_else(|| "unknown".to_string());
                let tcp_fb_ok = dns_path_report
                    .local_probe
                    .as_ref()
                    .and_then(|p| p.tcp_fallback_ok);
                if let Some(obj) = payload.as_object_mut() {
                    obj.insert("dns_path_classification".into(), json!(local_cls));
                    obj.insert("dns_path_verdict".into(), json!(dns_path_report.verdict));
                    obj.insert(
                        "fakeip_collision".into(),
                        json!(dns_path_report.fakeip_cidr_collision),
                    );
                    if let Some(fb) = tcp_fb_ok {
                        obj.insert("dns_path_tcp_fallback_ok".into(), json!(fb));
                    }
                }
            }
            if let Some(obj) = payload.as_object_mut() {
                if let Some(lbl) = dns_router_label {
                    obj.insert("dns_router_label".into(), json!(lbl));
                }
                if let Some(lbl) = dhcp_config_label {
                    obj.insert("dhcp_config_label".into(), json!(lbl));
                }
            }
            payload
        }
        "check_fakeip" => {
            let f4 = d.settings.fakeip_inet4_range.clone();
            let f6 = d.settings.fakeip_inet6_range.clone();
            let (_lan_v6, wan_v6, _) =
                tokio::task::spawn_blocking(sys_info::detect_router_ipv6_ips)
                    .await
                    .unwrap_or_default();
            let ipv6_state =
                crate::store::resolve_effective_ipv6_state(&d.settings, !wan_v6.is_empty());
            let dns_addr = diagnostics::local_dns_probe_addr(&d.settings);
            let (v4_ok, v4_ip, v6_ok, v6_ip, aaaa_suppressed) =
                diagnostics::probe_local_fakeip_dns_at(dns_addr, &f4, &f6, ipv6_state.is_active())
                    .await;
            diagnostics::format_fakeip_probe_payload(diagnostics::FakeIpProbePayloadInput {
                d,
                ipv6_state,
                via_proxy: true,
                v4_ok,
                v4_ip: &v4_ip,
                v6_ok,
                v6_ip: &v6_ip,
                aaaa_suppressed,
            })
        }
        "check_nft" | "check_nft_rules" => {
            let table_active = net_stack::check_nft_table_active().await;
            let use_iptables =
                crate::platform::firewall_kind() == crate::platform::FirewallKind::Iptables;
            let nft_installed =
                Path::new("/usr/sbin/nft").exists() || Path::new("/sbin/nft").exists();
            if d.settings.proxy_mode == "tun"
                || d.settings.proxy_mode == "socks"
                || (d.settings.proxy_mode == "ebpf"
                    && net_stack::effective_proxy_mode_for_runtime(d) == "ebpf")
            {
                json!({
                    "not_applicable": 1,
                    "installed": if use_iptables { true } else { nft_installed || table_active },
                    "table_present": table_active,
                    "table_exist": i32::from(table_active),
                    "table_name": if use_iptables { "iptables (TACHYON_*)" } else { "inet TachyonTable" },
                })
            } else if use_iptables {
                let ipt = crate::net_stack_iptables::inspect_iptables_summary().await;
                let rules_mangle_exist =
                    table_active && ipt.has_mangle && ipt.mangle_rules_count > 0;
                let rules_mangle_counters = rules_mangle_exist;
                let rules_mangle_output_exist =
                    table_active && ipt.has_output && ipt.mangle_output_rules_count > 0;
                let output_has_marking =
                    d.settings.fakeip_enabled || d.settings.route_router_traffic;
                let rules_mangle_output_counters =
                    rules_mangle_output_exist || (!output_has_marking && rules_mangle_exist);
                let rules_proxy_exist = table_active && ipt.has_proxy && ipt.proxy_rules_count > 0;
                let rules_proxy_counters = rules_proxy_exist;
                let mut preview = Box::new((*d).clone());
                if preview.settings.selected_policies() {
                    preview.settings.keenetic_scope = crate::keenetic_policy::current().await;
                }
                json!({
                    "installed": table_active || ipt.has_mangle,
                    "table_present": table_active,
                    "table_exist": i32::from(table_active),
                    "table_name": "iptables (TACHYON_*)",
                    "rules_mangle_exist": i32::from(rules_mangle_exist),
                    "rules_mangle_counters": i32::from(rules_mangle_counters),
                    "mangle_rules_count": ipt.mangle_rules_count,
                    "mangle_packets": ipt.mangle_packets,
                    "rules_mangle_output_exist": i32::from(rules_mangle_output_exist),
                    "rules_mangle_output_counters": i32::from(rules_mangle_output_counters),
                    "mangle_output_rules_count": ipt.mangle_output_rules_count,
                    "mangle_output_packets": ipt.mangle_output_packets,
                    "rules_proxy_exist": i32::from(rules_proxy_exist),
                    "rules_proxy_counters": i32::from(rules_proxy_counters),
                    "proxy_rules_count": ipt.proxy_rules_count,
                    "proxy_packets": ipt.proxy_packets,
                    "rules_other_mark_exist": 0,
                    "rules": crate::net_stack_iptables::compile_iptables_preview(&preview),
                })
            } else {
                let mut summary = NftTableSummary::default();
                if let Ok(Ok(out)) = tokio::time::timeout(
                    Duration::from_secs(3),
                    Command::new("nft")
                        .args(["list", "table", "inet", "TachyonTable"])
                        .output(),
                )
                .await
                    && out.status.success()
                {
                    let text = String::from_utf8_lossy(&out.stdout);
                    summary = parse_nft_table_summary(&text);
                }
                let rules_mangle_exist =
                    table_active && summary.has_mangle && summary.mangle_rules_count > 0;
                let rules_mangle_counters = rules_mangle_exist
                    && (summary.mangle_packets > 0 || summary.mangle_counter_rules > 0);
                let rules_mangle_output_exist =
                    table_active && summary.has_output && summary.mangle_output_rules_count > 0;
                let output_has_marking =
                    d.settings.fakeip_enabled || d.settings.route_router_traffic;
                let rules_mangle_output_counters = rules_mangle_output_exist
                    && (summary.mangle_output_packets > 0
                        || summary.mangle_output_counter_rules > 0
                        || !output_has_marking);
                let rules_proxy_exist =
                    table_active && summary.has_proxy && summary.proxy_rules_count > 0;
                let rules_proxy_counters = rules_proxy_exist
                    && (summary.proxy_packets > 0 || summary.proxy_counter_rules > 0);
                json!({
                    "installed": nft_installed || table_active,
                    "table_present": table_active,
                    "table_exist": i32::from(table_active),
                    "table_name": "inet TachyonTable",
                    "rules_mangle_exist": i32::from(rules_mangle_exist),
                    "rules_mangle_counters": i32::from(rules_mangle_counters),
                    "mangle_rules_count": summary.mangle_rules_count,
                    "mangle_packets": summary.mangle_packets,
                    "rules_mangle_output_exist": i32::from(rules_mangle_output_exist),
                    "rules_mangle_output_counters": i32::from(rules_mangle_output_counters),
                    "mangle_output_rules_count": summary.mangle_output_rules_count,
                    "mangle_output_packets": summary.mangle_output_packets,
                    "rules_proxy_exist": i32::from(rules_proxy_exist),
                    "rules_proxy_counters": i32::from(rules_proxy_counters),
                    "proxy_rules_count": summary.proxy_rules_count,
                    "proxy_packets": summary.proxy_packets,
                    "rules_other_mark_exist": 0,
                    "rules": net_stack::compile_nftables_ruleset(d),
                })
            }
        }
        "check_inbounds_config" => json!({
            "success": true,
            "enabled_count": d.preserved_servers_counts().1,
        }),
        "check_inbounds" => {
            #[cfg(not(feature = "server-inbounds"))]
            {
                let _ = d;
                json!({
                    "success": true,
                    "enabled_count": 0,
                    "items": [],
                    "requires_full": true
                })
            }
            #[cfg(feature = "server-inbounds")]
            {
                let d_clone = Box::new(d.clone());
                tokio::task::spawn_blocking(move || build_check_inbounds_result(&d_clone))
                    .await
                    .unwrap_or_else(|e| json!({ "success": false, "error": e.to_string() }))
            }
        }
        "check_zapret_runtime"
        | "check_zapret2_runtime"
        | "check_byedpi_runtime"
        | "get_zapret_status"
        | "get_zapret2_status"
        | "get_byedpi_status" => json!({
            "installed": 0,
            "running": 0,
            "not_applicable": 1,
        }),
        "get_wdtt_status" => {
            let active = d
                .outbound_sources
                .iter()
                .any(|s| s.enabled && matches!(s.source_type.as_str(), "wdtt" | "csqtt" | "qwdtt"));
            json!({
                "installed": 1,
                "native": true,
                "running": i32::from(active && live.core_running),
                "enabled": i32::from(active),
            })
        }
        "get_olcrtc_status" => {
            let active = d
                .outbound_sources
                .iter()
                .any(|s| s.enabled && s.source_type == "olcrtc");
            json!({
                "installed": 1,
                "native": true,
                "running": i32::from(active && live.core_running),
                "enabled": i32::from(active),
            })
        }
        "get_fptn_status" => {
            let active = d
                .outbound_sources
                .iter()
                .any(|s| s.enabled && (s.source_type == "fptn" || s.source_type == "fptnb"))
                || d.sections
                    .iter()
                    .any(|s| s.enabled && s.connection_type == "fptn");
            json!({
                "installed": 1,
                "native": true,
                "running": i32::from(active && live.core_running),
                "enabled": i32::from(active),
            })
        }
        "get_tailscale_peers" | "get_tailscale_status" => {
            let ts = Box::pin(core.get_tailscale_status()).await;
            let enabled = net_stack::is_tailscale_enabled(d);
            let normalized = normalize_tailscale_peers_payload(&ts, enabled);
            json!({
                "success": true,
                "enabled": enabled,
                "native": net_stack::native_tailscale_enabled(d),
                "running": live.core_running && enabled,
                "configured": normalized["configured"],
                "backend_state": normalized["backend_state"],
                "endpoint_tag": normalized["endpoint_tag"],
                "self": normalized["self"],
                "peers": normalized["peers"],
                "status": ts,
            })
        }
        "get_engine_info" | "engine_info" => json!({
            "active": "tachyon-core",
            "installed": tachyon_core_binary_installed(),
            "running": live.core_running,
            "version": live.core_version,
            "engines": [
                {
                    "name": "tachyon-core",
                    "known": true,
                    "installed": tachyon_core_binary_installed(),
                    "active": true
                }
            ]
        }),
        "engine_plan" => {
            let plan = transaction::analyze_config_plan(d);
            json!({
                "success": true,
                "active_engine": "tachyon-core",
                "target_engine": d.settings.engine_variant,
                "switch_required": false,
                "plan": plan,
            })
        }
        "set_engine" => {
            let target = rest.first().map(String::as_str).unwrap_or("tachyon-core");
            if target != "tachyon-core" && target != "native" {
                json!({
                    "success": false,
                    "active": "tachyon-core",
                    "switched": false,
                    "error": format!("Unsupported engine: {target}")
                })
            } else {
                json!({
                    "success": true,
                    "active": "tachyon-core",
                    "switched": true
                })
            }
        }
        "service_action_async" | "service_action_start" => {
            let act = rest.first().map(String::as_str).unwrap_or("reload");
            Box::pin(handle_service_action_async(act, state, core)).await
        }
        "service_action_status" => {
            let job_id = rest.first().map(String::as_str).unwrap_or("");
            let mut found: Option<Value> = None;
            if is_safe_sub_job_id(job_id) {
                let job_path = crate::store::runtime_state_dir()
                    .join("service-jobs")
                    .join(format!("{job_id}.json"));
                if let Ok(raw) = std::fs::read_to_string(&job_path)
                    && let Ok(v) = serde_json::from_str::<Value>(&raw)
                {
                    found = Some(v);
                }
            }
            found.unwrap_or_else(|| {
                json!({
                    "success": false,
                    "job_id": job_id,
                    "kind": "service",
                    "status": "not_found",
                    "running": false,
                    "completed": false,
                    "exit_code": 1,
                    "error": "Service job not found"
                })
            })
        }
        "latency_test_async" | "latency_test_start" => {
            let ltype = rest.first().map(String::as_str).unwrap_or("group");
            let section = rest.get(1).map(String::as_str).unwrap_or("Main");
            let raw_tag = rest.get(2).map(String::as_str).unwrap_or("");
            let timeout_ms: u64 = rest
                .get(3)
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(3000)
                .clamp(1000, 15000);
            let test_url = if d.settings.latency_test_url.trim().is_empty() {
                "https://www.gstatic.com/generate_204".to_string()
            } else {
                d.settings.latency_test_url.trim().to_string()
            };
            let enc_test_url = url_encode_component(&test_url);

            let proxies_val = Box::pin(core.clash_request("GET", "/proxies", None))
                .await
                .ok();
            let proxies_map = proxies_val
                .as_ref()
                .and_then(|v| v.get("proxies"))
                .and_then(Value::as_object);

            let (target_tags, eff_tag) =
                resolve_latency_targets(d, proxies_map, ltype, section, raw_tag);

            let seq = next_job_seq();
            let safe_sec = sanitize_job_slug(section);
            let job_id = format!("rust-lat-{safe_sec}-{}-{seq}", crate::store::unix_now_u64());
            let jobs_dir = crate::store::runtime_state_dir().join("latency-jobs");
            let _ = std::fs::create_dir_all(&jobs_dir);
            let job_path = jobs_dir.join(format!("{job_id}.json"));

            let total = target_tags.len();
            let start_payload = json!({
                "success": true,
                "job_id": job_id,
                "kind": "latency",
                "section": section,
                "latency_type": ltype,
                "tag": eff_tag,
                "status": "running",
                "running": true,
                "completed": false,
                "exit_code": 0,
                "progress": {
                    "completed": 0,
                    "total": total,
                    "succeeded": 0,
                    "failed": 0
                },
                "results": {}
            });
            let _ = crypto_gen::write_json_if_changed(&job_path, &start_payload);

            let core_c = Arc::clone(core);
            let state_c = Arc::clone(state);
            let job_id_bg = job_id.clone();
            let ltype_owned = ltype.to_string();
            let section_owned = section.to_string();
            let eff_tag_owned = eff_tag.clone();
            let job_path_bg = job_path.clone();

            let worker_fut = Box::pin(async move {
                let mut results_map = Map::new();
                let mut completed_cnt = 0usize;
                let mut succeeded_cnt = 0usize;
                let mut failed_cnt = 0usize;
                let mut probe_err: Option<String> = None;

                if !target_tags.is_empty() {
                    let eff_total = target_tags.len();
                    let sem = Arc::new(tokio::sync::Semaphore::new(12));
                    let mut join_set = tokio::task::JoinSet::new();
                    for tag in target_tags {
                        let core_inner = Arc::clone(&core_c);
                        let permit_sem = Arc::clone(&sem);
                        let enc_url = enc_test_url.clone();
                        join_set.spawn(async move {
                            let _permit = permit_sem.acquire().await.ok();
                            let encoded = url_encode_component(&tag);
                            let path = format!(
                                "/proxies/{encoded}/delay?url={enc_url}&timeout={timeout_ms}"
                            );
                            let res = core_inner.clash_request("GET", &path, None).await;
                            (tag, res)
                        });
                    }
                    let mut live_updates: Vec<(String, u32)> = Vec::new();
                    while let Some(joined) = join_set.join_next().await {
                        let Ok((tag, res)) = joined else {
                            continue;
                        };
                        completed_cnt += 1;
                        match res {
                            Ok(v) => {
                                if let Some(ms) = v.get("delay").and_then(Value::as_u64)
                                    && ms > 0
                                {
                                    succeeded_cnt += 1;
                                    results_map.insert(tag.clone(), json!(ms));
                                    live_updates.push((tag, ms as u32));
                                } else {
                                    failed_cnt += 1;
                                    results_map.insert(tag, json!(0));
                                }
                            }
                            Err(_) => {
                                failed_cnt += 1;
                                results_map.insert(tag, json!(0));
                            }
                        }
                        if completed_cnt.is_multiple_of(8) && completed_cnt < eff_total {
                            let progress_payload = json!({
                                "success": true,
                                "job_id": job_id_bg,
                                "kind": "latency",
                                "section": section_owned,
                                "latency_type": ltype_owned,
                                "tag": eff_tag_owned,
                                "status": "running",
                                "running": true,
                                "completed": false,
                                "exit_code": 0,
                                "progress": {
                                    "completed": completed_cnt,
                                    "total": eff_total,
                                    "succeeded": succeeded_cnt,
                                    "failed": failed_cnt
                                },
                                "results": results_map
                            });
                            let _ =
                                crypto_gen::write_json_if_changed(&job_path_bg, &progress_payload);
                        }
                    }
                    if !live_updates.is_empty() {
                        let mut l = state_c.live.write().await;
                        for (t, ms) in live_updates {
                            if l.node_latencies_ms.len() < crate::store::MAX_NODE_LATENCIES {
                                l.node_latencies_ms.insert(t, ms);
                            }
                        }
                    }
                } else if ltype_owned == "group" && !eff_tag_owned.is_empty() {
                    let encoded = url_encode_component(&eff_tag_owned);
                    let path =
                        format!("/group/{encoded}/delay?url={enc_test_url}&timeout={timeout_ms}");
                    match core_c.clash_request("GET", &path, None).await {
                        Ok(v) => {
                            if let Some(obj) = v.as_object() {
                                let mut l = state_c.live.write().await;
                                for (k, dval) in obj {
                                    completed_cnt += 1;
                                    if let Some(ms) = dval.as_u64()
                                        && ms > 0
                                    {
                                        succeeded_cnt += 1;
                                        results_map.insert(k.clone(), json!(ms));
                                        if l.node_latencies_ms.len()
                                            < crate::store::MAX_NODE_LATENCIES
                                        {
                                            l.node_latencies_ms.insert(k.clone(), ms as u32);
                                        }
                                    } else {
                                        failed_cnt += 1;
                                        results_map.insert(k.clone(), json!(0));
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            probe_err = Some(format!("{e:#}"));
                            failed_cnt = 1;
                        }
                    }
                } else {
                    probe_err = Some(format!(
                        "No testable proxy nodes resolved for section '{section_owned}'"
                    ));
                    failed_cnt = 1;
                }

                let final_total = completed_cnt.max(1);
                let ok = probe_err.is_none();
                let mut done_payload = json!({
                    "success": ok,
                    "job_id": job_id_bg,
                    "kind": "latency",
                    "section": section_owned,
                    "latency_type": ltype_owned,
                    "tag": eff_tag_owned,
                    "status": if ok { "completed" } else { "failed" },
                    "running": false,
                    "completed": true,
                    "exit_code": i32::from(!ok),
                    "progress": {
                        "completed": completed_cnt,
                        "total": final_total,
                        "succeeded": succeeded_cnt,
                        "failed": failed_cnt
                    },
                    "results": results_map
                });
                if let Some(err) = probe_err
                    && let Some(obj) = done_payload.as_object_mut()
                {
                    obj.insert("error".to_string(), json!(err));
                    obj.insert("message".to_string(), json!(err));
                }
                let _ = crypto_gen::write_json_if_changed(&job_path_bg, &done_payload);
                done_payload
            });

            if DAEMON_MODE.load(std::sync::atomic::Ordering::Acquire) {
                tokio::spawn(async move {
                    let _ = worker_fut.await;
                });
                start_payload
            } else {
                worker_fut.await
            }
        }
        "latency_test_status" => {
            let job_id = rest.first().map(String::as_str).unwrap_or("rust-lat-Main");
            let mut found: Option<Value> = None;
            if is_safe_sub_job_id(job_id) {
                let job_path = crate::store::runtime_state_dir()
                    .join("latency-jobs")
                    .join(format!("{job_id}.json"));
                if let Ok(raw) = std::fs::read_to_string(&job_path)
                    && let Ok(v) = serde_json::from_str::<Value>(&raw)
                {
                    found = Some(v);
                }
            }
            found.unwrap_or_else(|| {
                json!({
                    "success": false,
                    "job_id": job_id,
                    "kind": "latency",
                    "status": "not_found",
                    "running": false,
                    "completed": false,
                    "exit_code": 1,
                    "error": "Latency job not found"
                })
            })
        }
        "ui_action_ack" | "component_action_ack" => {
            if rest.first().map(String::as_str) == Some("subscription")
                && let Some(job_id) = rest.get(1).map(String::as_str)
                && is_safe_sub_job_id(job_id)
            {
                let job_path = crate::store::runtime_state_dir()
                    .join("subscription-jobs")
                    .join(format!("{job_id}.json"));
                if let Ok(raw) = std::fs::read_to_string(&job_path)
                    && let Ok(val) = serde_json::from_str::<Value>(&raw)
                    && val.get("running").and_then(Value::as_bool) != Some(true)
                {
                    let _ = std::fs::remove_file(&job_path);
                }
            }
            json!({
                "success": true
            })
        }
        _ => return None,
    };
    let s = serde_json::to_string(&out_val).unwrap_or_else(|_| "{}".to_string());
    Some((0, format!("{s}\n"), String::new()))
}

type ImportParseOutcome = Result<
    (
        Box<crate::store::RouterStoreData>,
        usize,
        (usize, usize, usize, usize),
    ),
    String,
>;

#[inline(never)]
fn load_and_parse_import_store(src_path: &Path, state_path: &Path) -> ImportParseOutcome {
    let raw = std::fs::read_to_string(src_path)
        .map_err(|e| format!("Не удалось прочитать {}: {e}", src_path.display()))?;
    let (candidate_val, normalized_aliases) = crate::store::parse_store_from_str_tolerant(&raw)
        .map_err(|e| {
            format!(
                "Невалидный YAML/JSON конфигурации {}: {e:#}",
                src_path.display()
            )
        })?;
    let mut candidate = Box::new(candidate_val);
    let _ = crate::store::normalize_loaded_store_data(&mut candidate, &raw, state_path);
    let counts = (
        candidate.sections.len(),
        candidate.outbound_sources.len(),
        candidate.conditions.len(),
        candidate.balancers.len(),
    );
    Ok((candidate, normalized_aliases, counts))
}

async fn handle_config_import(
    rest: &[String],
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> Value {
    let src_path = rest
        .first()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| state.path.clone());
    if !src_path.is_file() {
        return json!({
            "success": false,
            "error": format!("Файл конфигурации не найден: {}", src_path.display()),
        });
    }
    let src_clone = src_path.clone();
    let state_path_clone = state.path.clone();
    let parse_res = tokio::task::spawn_blocking(move || {
        load_and_parse_import_store(&src_clone, &state_path_clone)
    })
    .await
    .map_err(|e| format!("Задача разбора конфигурации завершилась с ошибкой: {e}"))
    .and_then(|res| res);
    let (candidate, normalized_aliases, counts) = match parse_res {
        Ok(res) => res,
        Err(err) => {
            return json!({
                "success": false,
                "error": err,
            });
        }
    };
    if let Err(e) = transaction::commit_transaction_boxed(state, candidate, "config_import").await {
        return json!({
            "success": false,
            "error": format!("{e:#}"),
        });
    }
    {
        let d_now = state.data.read().await;
        sync_from_store_to_json_and_cache(&d_now);
    }
    let mut applied = false;
    if !core.is_manually_stopped() {
        if let Err(e) = Box::pin(core.apply_or_reload()).await {
            return json!({
                "success": false,
                "imported": true,
                "error": format!("Конфигурация импортирована, но применение к ядру не удалось: {e:#}"),
            });
        }
        applied = true;
    }
    json!({
        "success": true,
        "path": src_path.to_string_lossy(),
        "applied": applied,
        "normalized_aliases": normalized_aliases,
        "sections": counts.0,
        "outbounds": counts.1,
        "conditions": counts.2,
        "balancers": counts.3,
    })
}

async fn handle_reload_with_disk_sync(state: &Arc<AppState>, core: &Arc<CoreManager>) -> Value {
    handle_core_lifecycle_with_disk_sync(state, core, false).await
}

async fn handle_restart_with_disk_sync(state: &Arc<AppState>, core: &Arc<CoreManager>) -> Value {
    handle_core_lifecycle_with_disk_sync(state, core, true).await
}

async fn handle_core_lifecycle_with_disk_sync(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    cold_restart: bool,
) -> Value {
    let mut reloaded_from_disk = false;
    if state.is_disk_modified_externally() {
        if let Err(e) = state.reload_from_disk().await {
            return json!({
                "success": false,
                "error": format!("Хранилище на диске изменено, но перечитать его не удалось: {e:#}"),
            });
        }
        reloaded_from_disk = true;
    }
    {
        let d_now = state.data.read().await;
        sync_from_store_to_json_and_cache(&d_now);
    }
    let res = if cold_restart {
        Box::pin(core.restart()).await
    } else {
        Box::pin(core.apply_or_reload()).await
    };
    match res {
        Ok(()) => {
            {
                let d_now = state.data.read().await;
                sync_from_store_to_json_and_cache(&d_now);
            }
            let daemon_restart_scheduled =
                if cold_restart && crate::updater::is_self_binary_replaced_on_disk() {
                    crate::updater::schedule_tachyon_service_restart().is_ok()
                } else {
                    false
                };
            let live = state.live.read().await;
            json!({
                "success": true,
                "reloaded_from_disk": reloaded_from_disk,
                "daemon_restart_scheduled": daemon_restart_scheduled,
                "config_drift": live.config_drift,
                "desired_config_digest": live.desired_config_digest,
                "applied_config_digest": live.applied_config_digest,
            })
        }
        Err(e) => json!({ "success": false, "error": format!("{e:#}") }),
    }
}

struct StoreValidationResult {
    errors: Vec<String>,
    warnings: Vec<String>,
    #[cfg(feature = "monitoring-full")]
    route_warnings: Vec<crate::route_guard::RouteGuardFinding>,
    compiled: Option<Value>,
}

#[inline(never)]
fn validate_and_compile_store_sync(d: &crate::store::RouterStoreData) -> StoreValidationResult {
    let plan = transaction::analyze_config_plan(d);
    let mut errors = plan.errors;
    let warnings = plan.warnings;
    #[cfg(feature = "monitoring-full")]
    let route_warnings = plan.route_warnings;
    for cond in &d.conditions {
        let raw_tw = cond.time_window.trim();
        if !raw_tw.is_empty()
            && let Err(reason) = config_gen::normalize_and_validate_time_window(raw_tw)
        {
            errors.push(format!(
                "condition '{}' has invalid time_window '{}': {}",
                cond.id, raw_tw, reason
            ));
        }
    }
    let compiled = match config_gen::compile_core_config(d) {
        Ok(cfg) => Some(cfg),
        Err(e) => {
            errors.push(format!("compile_core_config: {e:#}"));
            None
        }
    };
    StoreValidationResult {
        errors,
        warnings,
        #[cfg(feature = "monitoring-full")]
        route_warnings,
        compiled,
    }
}

/// Balancer outbounds actually materialized in the compiled core config
fn normalize_tailscale_peer_obj(raw: &Value, endpoint_tag: Option<&str>) -> Value {
    let name = raw
        .get("name")
        .or_else(|| raw.get("host_name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let dns_name = raw
        .get("dns_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let ips: Vec<Value> = raw
        .get("ips")
        .or_else(|| raw.get("tailscale_ips"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let online = raw.get("online").and_then(Value::as_bool).unwrap_or(false);
    let mut obj = Map::new();
    obj.insert("name".into(), json!(name));
    obj.insert("dns_name".into(), json!(dns_name));
    obj.insert("ips".into(), Value::Array(ips));
    obj.insert("online".into(), json!(online));
    if let Some(active) = raw.get("active").and_then(Value::as_bool) {
        obj.insert("active".into(), json!(active));
        obj.insert("direct".into(), json!(active));
    } else if let Some(direct) = raw.get("direct").and_then(Value::as_bool) {
        obj.insert("active".into(), json!(direct));
        obj.insert("direct".into(), json!(direct));
    }
    if let Some(derp) = raw
        .get("derp")
        .or_else(|| raw.get("relay"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        obj.insert("derp".into(), json!(derp));
    }
    if let Some(cur_addr) = raw
        .get("cur_addr")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        obj.insert("cur_addr".into(), json!(cur_addr));
    }
    if let Some(ep_tag) = endpoint_tag.filter(|s| !s.is_empty()) {
        obj.insert("endpoint_tag".into(), json!(ep_tag));
    }
    if let Some(rx) = raw.get("rx_bytes").and_then(Value::as_u64) {
        obj.insert("rx_bytes".into(), json!(rx));
    }
    if let Some(tx) = raw.get("tx_bytes").and_then(Value::as_u64) {
        obj.insert("tx_bytes".into(), json!(tx));
    }
    Value::Object(obj)
}

fn normalize_tailscale_peers_payload(ts: &Value, enabled: bool) -> Value {
    let endpoints = ts.get("endpoints").and_then(Value::as_array);
    let first_ep = endpoints.and_then(|arr| arr.first());
    let ep_tag = first_ep
        .and_then(|e| e.get("tag").and_then(Value::as_str))
        .or_else(|| ts.get("tag").and_then(Value::as_str))
        .unwrap_or("")
        .to_string();
    let backend_state = first_ep
        .and_then(|e| {
            e.get("backend_state")
                .or_else(|| e.get("state"))
                .and_then(Value::as_str)
        })
        .or_else(|| {
            ts.get("backend_state")
                .or_else(|| ts.get("state"))
                .and_then(Value::as_str)
        })
        .unwrap_or(if enabled { "Starting" } else { "Stopped" })
        .to_string();
    let self_node = first_ep
        .and_then(|e| e.get("self"))
        .or_else(|| ts.get("self"))
        .filter(|v| v.is_object())
        .map(|v| normalize_tailscale_peer_obj(v, Some(&ep_tag)))
        .unwrap_or(Value::Null);

    let mut peers = Vec::new();
    if let Some(eps) = endpoints {
        for ep in eps {
            let tag = ep.get("tag").and_then(Value::as_str);
            if let Some(arr) = ep.get("peers").and_then(Value::as_array) {
                for p in arr {
                    peers.push(normalize_tailscale_peer_obj(p, tag));
                }
            }
        }
    } else if let Some(arr) = ts.get("peers").and_then(Value::as_array) {
        for p in arr {
            peers.push(normalize_tailscale_peer_obj(p, Some(&ep_tag)));
        }
    }

    let configured = enabled || !ep_tag.is_empty() || !peers.is_empty() || !self_node.is_null();
    json!({
        "configured": configured,
        "backend_state": backend_state,
        "endpoint_tag": ep_tag,
        "self": self_node,
        "peers": peers,
    })
}

/// (`bal-*` tags). Store-level balancer entries may be enabled while no
/// section references them, so the store count diverges from the config.
fn count_generated_balancer_outbounds(cfg: &Value) -> usize {
    cfg.get("outbounds")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter(|ob| {
                    ob.get("tag")
                        .and_then(Value::as_str)
                        .is_some_and(|t| t.starts_with("bal-"))
                })
                .count()
        })
        .unwrap_or(0)
}

async fn handle_config_validate(state: &Arc<AppState>, core: &Arc<CoreManager>) -> Value {
    let d = Box::new(state.data.read().await.clone());
    let policy_error = if d.settings.selected_policies() {
        crate::keenetic_policy::preflight(&d).await.err()
    } else {
        None
    };
    let (sections_len, outbounds_len, conditions_len) = (
        d.sections.len(),
        d.outbound_sources.len(),
        d.conditions.len(),
    );
    let validation = tokio::task::spawn_blocking(move || validate_and_compile_store_sync(&d))
        .await
        .unwrap_or_else(|e| StoreValidationResult {
            errors: vec![format!("config_validate task join error: {e}")],
            warnings: Vec::new(),
            #[cfg(feature = "monitoring-full")]
            route_warnings: Vec::new(),
            compiled: None,
        });
    let mut errors = validation.errors;
    if let Some(err) = policy_error {
        let message = err.to_string();
        if !errors.contains(&message) {
            errors.push(message);
        }
    }
    let mut warnings = validation.warnings;
    #[cfg(feature = "monitoring-full")]
    let route_warnings = validation.route_warnings;

    let balancers_len = validation
        .compiled
        .as_ref()
        .map_or(0, count_generated_balancer_outbounds);
    if let Some(cfg) = validation.compiled {
        let bin_path = core.resolve_bin_path().await;
        if cfg!(target_os = "linux") && !bin_path.is_empty() && Path::new(&bin_path).exists() {
            if let Err(err) = Box::pin(CoreManager::run_core_check_on_value(&bin_path, &cfg)).await
            {
                errors.push(format!("tachyon-core check: {err}"));
            }
        } else if !bin_path.is_empty() && !Path::new(&bin_path).exists() {
            warnings.push(format!(
                "Бинарный файл tachyon-core не найден ({bin_path}); выполнена проверка схемы"
            ));
        }
    }

    let payload = json!({
        "success": errors.is_empty(),
        "valid": errors.is_empty(),
        "errors": errors,
        "warnings": warnings,
        "sections": sections_len,
        "outbounds": outbounds_len,
        "conditions": conditions_len,
        "balancers": balancers_len,
    });
    #[cfg(feature = "monitoring-full")]
    let payload = {
        let mut p = payload;
        if let Some(obj) = p.as_object_mut() {
            obj.insert("route_warnings".to_string(), json!(route_warnings));
        }
        p
    };
    payload
}

async fn handle_engine_status(state: &Arc<AppState>) -> Value {
    let (
        running,
        pid,
        version,
        uptime_seconds,
        config_drift,
        desired_config_digest,
        applied_config_digest,
        safe_minimal_active,
    ) = {
        let live = state.live.read().await;
        (
            live.core_running,
            live.core_pid,
            live.core_version.clone(),
            live.core_uptime_secs,
            live.config_drift,
            live.desired_config_digest.clone(),
            live.applied_config_digest.clone(),
            live.safe_minimal_active,
        )
    };
    let (sections, outbounds, conditions, balancers) = {
        let d = state.data.read().await;
        (
            d.sections.len(),
            d.outbound_sources.len(),
            d.conditions.len(),
            d.balancers.len(),
        )
    };
    json!({
        "success": true,
        "engine": "tachyon-core",
        "running": running,
        "pid": pid,
        "version": version,
        "uptime_seconds": uptime_seconds,
        "config_drift": config_drift,
        "desired_config_digest": desired_config_digest,
        "applied_config_digest": applied_config_digest,
        "safe_minimal_active": safe_minimal_active,
        "sections": sections,
        "outbounds": outbounds,
        "conditions": conditions,
        "balancers": balancers,
    })
}

#[inline(never)]
fn execute_cli_engine_commands_boxed<'a>(
    method: &'a str,
    rest: &'a [String],
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> BoxedCliFuture<'a, Option<CliExecOutput>> {
    Box::pin(execute_cli_engine_commands(method, rest, state, core))
}

async fn execute_cli_engine_commands(
    method: &str,
    rest: &[String],
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> Option<CliExecOutput> {
    let val = match method {
        "engine_status" => Box::pin(handle_engine_status(state)).await,
        "engine_apply" | "engine_reload" => {
            Box::pin(handle_reload_with_disk_sync(state, core)).await
        }
        "config_validate" => Box::pin(handle_config_validate(state, core)).await,
        "diagnose_json" => {
            let doc = Box::pin(diagnostics::run_local_doctor(state)).await;
            serde_json::to_value(doc)
                .unwrap_or_else(|e| json!({ "success": false, "error": e.to_string() }))
        }
        "config_import" => Box::pin(handle_config_import(rest, state, core)).await,
        _ => return None,
    };
    let s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
    Some((0, format!("{s}\n"), String::new()))
}

async fn execute_cli_part_components(
    method: &str,
    rest: &[String],
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    d: &crate::store::RouterStoreData,
) -> Option<CliExecOutput> {
    let out_val = match method {
        "edition_preflight" => {
            let target = rest.first().map(String::as_str).unwrap_or("light");
            let with_core = rest
                .get(1)
                .map(|s| matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
                .unwrap_or(false);
            crate::updater::check_edition_switch_preflight(state, core, target, with_core).await
        }
        "switch_edition" => {
            let target = rest.first().map(String::as_str).unwrap_or("light");
            let with_core = rest
                .get(1)
                .map(|s| matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
                .unwrap_or(false);
            match crate::updater::switch_edition(core, target, with_core).await {
                Ok(val) => val,
                Err(err) => json!({
                    "success": false,
                    "ok": false,
                    "error": err,
                }),
            }
        }
        "component_install_version" => {
            let comp = rest.first().map(String::as_str).unwrap_or("tachyon-core");
            let tag = rest.get(1).map(String::as_str);
            Box::pin(crate::updater::start_component_action(
                core,
                comp,
                "install_version",
                tag,
            ))
            .await
        }
        "component_action" | "component_action_async" | "component_action_start" => {
            let comp = rest.first().map(String::as_str).unwrap_or("tachyon-core");
            let act = rest.get(1).map(String::as_str).unwrap_or("update");
            let variant = rest.get(2).map(String::as_str);
            if act == "set_language"
                && let Some(raw_lang) = variant
            {
                let lang = if raw_lang.trim().eq_ignore_ascii_case("en") {
                    "en"
                } else {
                    "ru"
                };
                {
                    let mut d = state.data.write().await;
                    d.settings.lang = lang.to_string();
                }
                let _ = state.save().await;
                if let Ok(mut store) = json_sections_store().write() {
                    if let Some(sec) = store.get_mut("settings").and_then(Value::as_object_mut) {
                        sec.insert("lang".to_string(), json!(lang));
                        if sec.contains_key("language") {
                            sec.insert("language".to_string(), json!(lang));
                        }
                    }
                    persist_json_sections(&store);
                }
                let job_id = format!("rust-lang-{lang}");
                let job_payload = json!({
                    "success": true,
                    "job_id": job_id,
                    "status": "completed",
                    "phase": "completed",
                    "running": false,
                    "completed": true,
                    "component": comp,
                    "action": act,
                    "changed": true,
                    "exit_code": 0,
                    "message": if lang == "en" { "Interface language updated" } else { "Язык интерфейса обновлён" }
                });
                let action_dir = crate::store::runtime_state_dir().join("component-actions");
                if std::fs::create_dir_all(&action_dir).is_ok() {
                    let _ = crypto_gen::write_json_if_changed(
                        action_dir.join(format!("{job_id}.json")),
                        &job_payload,
                    );
                }
                if cfg!(target_os = "linux") {
                    let arg_set = format!("luci.main.lang={lang}");
                    let _ = tokio::time::timeout(
                        Duration::from_secs(3),
                        Command::new("uci").args(["-q", "set", &arg_set]).status(),
                    )
                    .await;
                    let _ = tokio::time::timeout(
                        Duration::from_secs(3),
                        Command::new("uci").args(["-q", "commit", "luci"]).status(),
                    )
                    .await;
                }
                job_payload
            } else if act == "set_update_channel"
                && let Some(raw_ch) = variant
            {
                let channel = crate::updater::normalize_update_channel(raw_ch);
                {
                    let mut d = state.data.write().await;
                    d.settings.component_update_channel = channel.to_string();
                }
                let _ = state.save().await;
                if let Ok(mut store) = json_sections_store().write() {
                    if let Some(sec) = store.get_mut("settings").and_then(Value::as_object_mut) {
                        sec.insert("component_update_channel".to_string(), json!(channel));
                    }
                    persist_json_sections(&store);
                }
                crate::updater::invalidate_all_update_caches();
                let job_id = format!("rust-channel-{channel}");
                let job_payload = json!({
                    "success": true,
                    "job_id": job_id,
                    "status": "completed",
                    "phase": "completed",
                    "running": false,
                    "completed": true,
                    "component": comp,
                    "action": act,
                    "update_channel": channel,
                    "changed": true,
                    "exit_code": 0,
                    "message": match channel {
                        "beta" => "Канал обновлений: Beta и RC",
                        "stable" => "Канал обновлений: только стабильные",
                        _ => "Канал обновлений: Авто",
                    }
                });
                let action_dir = crate::store::runtime_state_dir().join("component-actions");
                if std::fs::create_dir_all(&action_dir).is_ok() {
                    let _ = crypto_gen::write_json_if_changed(
                        action_dir.join(format!("{job_id}.json")),
                        &job_payload,
                    );
                }
                job_payload
            } else if method != "component_action"
                || matches!(
                    act,
                    "check_update"
                        | "install"
                        | "reinstall"
                        | "install_version"
                        | "install_tachyon_core"
                        | "install_stable"
                        | "install_extended"
                        | "install_extended_compressed"
                        | "install_tiny"
                        | "install_lx"
                )
            {
                Box::pin(crate::updater::start_component_action(
                    core, comp, act, variant,
                ))
                .await
            } else {
                let v = Box::pin(core.component_action(comp, act, variant)).await;
                let ok = v.get("ok").and_then(Value::as_bool).unwrap_or(true);
                let msg = v
                    .pointer("/result/message")
                    .or_else(|| v.pointer("/result/error"))
                    .and_then(Value::as_str)
                    .unwrap_or("OK");
                let public_comp = match comp.trim().to_ascii_lowercase().as_str() {
                    "tachyon-core" | "tachyon_core" | "tachyoncore" | "sing-box" | "sing_box"
                    | "singbox" => "tachyon-core",
                    _ => comp,
                };
                json!({
                    "success": ok,
                    "component": public_comp,
                    "action": act,
                    "status": if ok { "completed" } else { "failed" },
                    "running": false,
                    "completed": true,
                    "exit_code": if ok { 0 } else { 1 },
                    "message": msg,
                    "result": v
                })
            }
        }
        "component_action_status" => {
            let raw_job = rest.first().map(String::as_str).unwrap_or("");
            if raw_job.starts_with("rust-lang-") {
                let lang = if raw_job.ends_with("en") { "en" } else { "ru" };
                json!({
                    "success": true,
                    "job_id": raw_job,
                    "component": "tachyon",
                    "action": "set_language",
                    "status": "completed",
                    "phase": "completed",
                    "running": false,
                    "completed": true,
                    "changed": true,
                    "exit_code": 0,
                    "message": if lang == "en" { "Interface language updated" } else { "Язык интерфейса обновлён" }
                })
            } else if let Some(raw_ch) = raw_job.strip_prefix("rust-channel-") {
                let channel = crate::updater::normalize_update_channel(raw_ch);
                json!({
                    "success": true,
                    "job_id": raw_job,
                    "component": "tachyon",
                    "action": "set_update_channel",
                    "update_channel": channel,
                    "status": "completed",
                    "phase": "completed",
                    "running": false,
                    "completed": true,
                    "changed": true,
                    "exit_code": 0,
                    "message": match channel {
                        "beta" => "Канал обновлений: Beta и RC",
                        "stable" => "Канал обновлений: только стабильные",
                        _ => "Канал обновлений: Авто",
                    }
                })
            } else {
                crate::updater::read_job_status(raw_job)
            }
        }
        "server_auto_configure" => {
            let proto = rest.first().map(String::as_str).unwrap_or("vless");
            crypto_gen::auto_configure_server(proto)
        }
        "component_list_releases" => {
            let comp = rest.first().map(String::as_str).unwrap_or("tachyon-core");
            let count = rest
                .get(1)
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(10);
            let page = rest
                .get(2)
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(1);
            Box::pin(crate::updater::list_releases(core, comp, count, page)).await
        }
        "list_update" | "list_update_async" => {
            Box::pin(crate::updater::start_list_update_async(core)).await
        }
        "list_update_if_due" => {
            Box::pin(crate::updater::start_list_update_if_due_async(core)).await
        }
        "list_update_status" => crate::updater::read_list_update_status(),
        "safe_update_status" => crate::updater::safe_update_status(state).await,
        "safe_update_confirm" => crate::updater::safe_update_confirm(state).await,
        "safe_update_rollback" => Box::pin(crate::updater::safe_update_rollback(state, core)).await,
        "subscription_update" => {
            let target = rest.first().map(String::as_str).unwrap_or("");
            let selector = rest.get(1).map(String::as_str).unwrap_or("");
            let eff_target = resolve_subscription_cli_target(d, target, selector);
            match Box::pin(core.refresh_subscription_source(&eff_target)).await {
                Ok(cnt) => {
                    {
                        let d_now = state.data.read().await;
                        sync_section_cache(&d_now);
                    }
                    json!({
                        "success": true,
                        "job_id": "rust-sub-1",
                        "section": target,
                        "source_selector": selector,
                        "resolved_target": eff_target,
                        "status": "completed",
                        "running": false,
                        "completed": true,
                        "updated_sources": cnt,
                        "exit_code": 0
                    })
                }
                Err(e) => json!({
                    "success": false,
                    "job_id": "rust-sub-1",
                    "section": target,
                    "source_selector": selector,
                    "status": "failed",
                    "running": false,
                    "completed": true,
                    "exit_code": 1,
                    "error": e.to_string()
                }),
            }
        }
        "subscription_update_async" => {
            let target = rest.first().map(String::as_str).unwrap_or("").to_string();
            let selector = rest.get(1).map(String::as_str).unwrap_or("").to_string();
            let eff_target = resolve_subscription_cli_target(d, &target, &selector);
            let started_at = crate::store::unix_now_u64();
            let seq = next_job_seq();
            let job_id = format!(
                "rust-sub-{}-{started_at}-{seq}",
                sanitize_job_slug(if target.is_empty() { "all" } else { &target }),
            );
            let jobs_dir = crate::store::runtime_state_dir().join("subscription-jobs");
            let _ = std::fs::create_dir_all(&jobs_dir);
            let job_path = jobs_dir.join(format!("{job_id}.json"));
            let start_payload = json!({
                "success": true,
                "job_id": job_id,
                "section": target,
                "source_selector": selector,
                "source_index": selector,
                "resolved_target": eff_target,
                "started_at": started_at,
                "status": "running",
                "running": true,
                "completed": false,
                "message": "Subscription update started"
            });
            let _ = crypto_gen::write_json_if_changed(&job_path, &start_payload);
            let core_clone = Arc::clone(core);
            let state_clone = Arc::clone(state);
            let job_id_bg = job_id.clone();
            let job_path_bg = job_path.clone();
            let target_bg = target.clone();
            let selector_bg = selector.clone();
            let eff_bg = eff_target.clone();
            let work = Box::pin(async move {
                let done_payload = match core_clone.refresh_subscription_source(&eff_bg).await {
                    Ok(cnt) => {
                        {
                            let d_now = state_clone.data.read().await;
                            sync_section_cache(&d_now);
                        }
                        json!({
                            "success": true,
                            "job_id": job_id_bg,
                            "section": target_bg,
                            "source_selector": selector_bg,
                            "source_index": selector_bg,
                            "resolved_target": eff_bg,
                            "started_at": started_at,
                            "status": "completed",
                            "running": false,
                            "completed": true,
                            "updated_sources": cnt,
                            "exit_code": 0,
                            "message": "Subscription update completed"
                        })
                    }
                    Err(e) => json!({
                        "success": false,
                        "job_id": job_id_bg,
                        "section": target_bg,
                        "source_selector": selector_bg,
                        "source_index": selector_bg,
                        "resolved_target": eff_bg,
                        "started_at": started_at,
                        "status": "failed",
                        "running": false,
                        "completed": true,
                        "exit_code": 1,
                        "message": e.to_string()
                    }),
                };
                let _ = crypto_gen::write_json_if_changed(&job_path_bg, &done_payload);
                done_payload
            });
            if DAEMON_MODE.load(std::sync::atomic::Ordering::Acquire) {
                tokio::spawn(async move {
                    let _ = work.await;
                });
                start_payload
            } else {
                work.await
            }
        }
        "subscription_update_if_due" => {
            let target = rest.first().map(String::as_str);
            let selector = rest.get(1).map(String::as_str).unwrap_or("");
            let eff_target = target.map(|t| resolve_subscription_cli_target(d, t, selector));
            match Box::pin(core.refresh_due_subscriptions(eff_target.as_deref())).await {
                Ok(cnt) => {
                    if cnt > 0 {
                        let d_now = state.data.read().await;
                        sync_section_cache(&d_now);
                    }
                    json!({
                        "success": true,
                        "updated_sources": cnt,
                        "exit_code": 0
                    })
                }
                Err(e) => json!({
                    "success": false,
                    "updated_sources": 0,
                    "exit_code": 1,
                    "error": e.to_string()
                }),
            }
        }
        "component_updates_if_due" => {
            Box::pin(crate::updater::maybe_run_auto_update_tick(core)).await;
            json!({
                "success": true,
                "exit_code": 0
            })
        }
        "subscription_update_status" => {
            let job_id = rest.first().map(String::as_str).unwrap_or("");
            let mut result_val: Option<Value> = None;
            if is_safe_sub_job_id(job_id) {
                let job_path = crate::store::runtime_state_dir()
                    .join("subscription-jobs")
                    .join(format!("{job_id}.json"));
                if let Ok(raw) = std::fs::read_to_string(&job_path)
                    && let Ok(val) = serde_json::from_str::<Value>(&raw)
                {
                    result_val = Some(val);
                }
            }
            result_val.unwrap_or_else(|| {
                json!({
                    "success": false,
                    "job_id": job_id,
                    "status": "not_found",
                    "running": false,
                    "completed": false,
                    "exit_code": 1,
                    "error": "Subscription job not found"
                })
            })
        }
        "start" => match Box::pin(core.start()).await {
            Ok(()) => {
                {
                    let d_now = state.data.read().await;
                    sync_from_store_to_json_and_cache(&d_now);
                }
                json!({ "success": true })
            }
            Err(e) => json!({ "success": false, "error": format!("{e:#}") }),
        },
        "stop" => match Box::pin(core.stop()).await {
            Ok(()) => json!({ "success": true }),
            Err(e) => json!({ "success": false, "error": format!("{e:#}") }),
        },
        "restart" => Box::pin(handle_restart_with_disk_sync(state, core)).await,
        "reload" => {
            let mut out = Box::pin(handle_reload_with_disk_sync(state, core)).await;
            let reason = rest.first().map(String::as_str).unwrap_or("").trim();
            let reason_lc = reason.to_ascii_lowercase();
            if out.get("success").and_then(Value::as_bool) == Some(true)
                && (reason_lc.contains("wan")
                    || reason_lc.contains("ifup")
                    || reason_lc.contains("uplink"))
            {
                let uplink_res = Box::pin(core.reconcile_uplink_routes(reason)).await;
                if let Some(obj) = out.as_object_mut() {
                    obj.insert("uplink_reconcile".to_string(), uplink_res);
                }
            }
            out
        }
        "enable" | "disable" => {
            let init_script = &crate::platform::paths().init_script;
            if cfg!(target_os = "linux") && !crate::platform::is_entware() && init_script.is_file()
            {
                match tokio::time::timeout(
                    Duration::from_secs(10),
                    Command::new(init_script).arg(method).output(),
                )
                .await
                {
                    Ok(Ok(out)) if out.status.success() => json!({ "success": true }),
                    Ok(Ok(out)) => {
                        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                        let msg = if stderr.is_empty() {
                            let code = out
                                .status
                                .code()
                                .map_or_else(|| "signal".to_string(), |c| c.to_string());
                            format!("init.d {method} exited with {code}")
                        } else {
                            stderr
                        };
                        json!({ "success": false, "error": msg })
                    }
                    Ok(Err(e)) => json!({ "success": false, "error": format!("{e}") }),
                    Err(_) => json!({
                        "success": false,
                        "error": format!("timeout running {} {method}", init_script.display())
                    }),
                }
            } else {
                json!({ "success": true })
            }
        }
        "apply_quick_fix" => {
            if rest.iter().any(|a| a == "--catalog") {
                let en = d.settings.lang.eq_ignore_ascii_case("en");
                json!({
                    "success": true,
                    "ok": true,
                    "items": crate::remediation::catalog_json_for_current_host(en),
                })
            } else if let Some(pos) = rest.iter().position(|a| a == "--status") {
                let job_id = rest.get(pos + 1).map(String::as_str).unwrap_or("");
                let now = crate::store::unix_now_u64();
                if let Ok(mut map) = quick_fix_jobs().lock() {
                    prune_quick_fix_jobs(&mut map, now);
                    match map.get(job_id) {
                        Some(entry) if entry.running => json!({
                            "success": true,
                            "running": true,
                            "job_id": job_id,
                        }),
                        Some(entry) => entry.result.clone().unwrap_or_else(|| {
                            json!({
                                "success": false,
                                "ok": false,
                                "running": false,
                                "message": "empty job result",
                            })
                        }),
                        None => json!({
                            "success": false,
                            "ok": false,
                            "running": false,
                            "message": "job not found",
                        }),
                    }
                } else {
                    json!({ "success": false, "ok": false, "running": false, "message": "job lock poisoned" })
                }
            } else {
                let force = rest.iter().any(|a| a == "--force");
                let dry_run = rest.iter().any(|a| a == "--dry-run");
                let is_async = rest.iter().any(|a| a == "--async");
                let fix_id = rest
                    .iter()
                    .map(String::as_str)
                    .find(|s| !s.is_empty() && !s.starts_with("--"))
                    .unwrap_or("restart_core")
                    .to_string();
                if is_async {
                    let job_id = next_quick_fix_job_id("qfix");
                    let now = crate::store::unix_now_u64();
                    if let Ok(mut map) = quick_fix_jobs().lock() {
                        prune_quick_fix_jobs(&mut map, now);
                        map.insert(
                            job_id.clone(),
                            QuickFixJobEntry {
                                running: true,
                                started_at: now,
                                result: None,
                            },
                        );
                    }
                    let st = Arc::clone(state);
                    let cm = Arc::clone(core);
                    let jid = job_id.clone();
                    let fid = fix_id.clone();
                    tokio::spawn(async move {
                        let out =
                            match Box::pin(diagnostics::apply_quick_fix_verified_with_trigger(
                                &st, &cm, &fid, dry_run, force, "ui",
                            ))
                            .await
                            {
                                Ok(res) => quick_fix_result_json(&res),
                                Err(e) => json!({
                                    "success": false,
                                    "ok": false,
                                    "fix_id": fid,
                                    "message": e.to_string(),
                                }),
                            };
                        let mut wrapped = out;
                        if let Some(obj) = wrapped.as_object_mut() {
                            obj.insert("running".to_string(), json!(false));
                            obj.insert("job_id".to_string(), json!(jid));
                        }
                        if let Ok(mut map) = quick_fix_jobs().lock()
                            && let Some(entry) = map.get_mut(&jid)
                        {
                            entry.running = false;
                            entry.result = Some(wrapped);
                        }
                    });
                    json!({
                        "success": true,
                        "async": true,
                        "running": true,
                        "job_id": job_id,
                    })
                } else {
                    match Box::pin(diagnostics::apply_quick_fix_verified_with_trigger(
                        state, core, &fix_id, dry_run, force, "ui",
                    ))
                    .await
                    {
                        Ok(res) => quick_fix_result_json(&res),
                        Err(e) => json!({
                            "success": false,
                            "ok": false,
                            "fix_id": fix_id,
                            "message": e.to_string(),
                        }),
                    }
                }
            }
        }
        "ai_doctor" | "ai_doctor_last" => {
            Box::pin(build_ubus_ai_doctor_payload(state, core, method, rest)).await
        }
        "service_health_check" => {
            let sub = rest.first().map(String::as_str).unwrap_or("get-targets");
            match sub {
                "get-targets" => {
                    let is_all = rest.get(1).map(String::as_str) == Some("all");
                    Value::Array(build_service_health_targets(
                        &d.sections,
                        &d.outbound_sources,
                        &d.conditions,
                        is_all,
                    ))
                }
                "check-custom" | "check-domain" | "check-single" => {
                    let arg = rest.get(1).map(String::as_str).unwrap_or("example.com");
                    let mut section = "Custom".to_string();
                    let mut explicit_rt: Option<String> = None;
                    let mut domain = arg.to_string();
                    if arg.trim_start().starts_with('{')
                        && let Ok(v) = serde_json::from_str::<Value>(arg)
                    {
                        if let Some(s) = v.get("section").and_then(Value::as_str) {
                            section = s.to_string();
                        }
                        if let Some(rt) = v
                            .get("route_type")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("auto"))
                        {
                            explicit_rt = Some(rt.to_string());
                        }
                        if let Some(dom) = v.get("domain").and_then(Value::as_str) {
                            domain = dom.to_string();
                        }
                    } else if sub == "check-single" && rest.len() >= 4 {
                        section = rest[1].clone();
                        let rt = rest[2].trim();
                        if !rt.is_empty() && !rt.eq_ignore_ascii_case("auto") {
                            explicit_rt = Some(rt.to_string());
                        }
                        domain = rest[3].clone();
                    }
                    let is_entware = crate::platform::is_entware();
                    let is_adguard_dnsmasq = if is_entware {
                        false
                    } else {
                        crate::net_stack::is_adguard_home_dnsmasq_active().await
                    };
                    let plan = resolve_service_probe_route(
                        d,
                        &domain,
                        explicit_rt.as_deref(),
                        is_entware,
                        is_adguard_dnsmasq,
                    );
                    if section == "Custom"
                        && let Some(ref lbl) = plan.matched_section_label
                        && !lbl.trim().is_empty()
                    {
                        section = lbl.clone();
                    }
                    let socks_proxy = resolve_service_probe_socks_proxy(state, d, &plan).await;
                    let fakeip_ranges =
                        (plan.expects_router_fakeip && socks_proxy.is_none()).then(|| {
                            (
                                d.settings.fakeip_inet4_range.clone(),
                                d.settings.fakeip_inet6_range.clone(),
                            )
                        });
                    let res = probe_service_target(
                        section,
                        plan.route_type,
                        domain,
                        socks_proxy,
                        fakeip_ranges,
                    )
                    .await;
                    Value::Array(vec![res])
                }
                "check-batch" | "run" => {
                    let is_all = rest.get(1).map(String::as_str) == Some("all");
                    let targets = build_service_health_targets(
                        &d.sections,
                        &d.outbound_sources,
                        &d.conditions,
                        is_all,
                    );
                    let is_entware = crate::platform::is_entware();
                    let is_adguard_dnsmasq = if is_entware {
                        false
                    } else {
                        crate::net_stack::is_adguard_home_dnsmasq_active().await
                    };
                    let fakeip_cfg = (
                        d.settings.fakeip_inet4_range.clone(),
                        d.settings.fakeip_inet6_range.clone(),
                    );
                    let mut planned = Vec::with_capacity(targets.len());
                    for t in &targets {
                        let sec = t
                            .get("section")
                            .and_then(Value::as_str)
                            .unwrap_or("Service")
                            .to_string();
                        let rt = t
                            .get("route_type")
                            .and_then(Value::as_str)
                            .unwrap_or("connection");
                        let dom = t
                            .get("domain")
                            .and_then(Value::as_str)
                            .unwrap_or("cp.cloudflare.com")
                            .to_string();
                        let plan = resolve_service_probe_route(
                            d,
                            &dom,
                            Some(rt),
                            is_entware,
                            is_adguard_dnsmasq,
                        );
                        let socks_proxy = resolve_service_probe_socks_proxy(state, d, &plan).await;
                        let fakeip_ranges = (plan.expects_router_fakeip && socks_proxy.is_none())
                            .then(|| fakeip_cfg.clone());
                        planned.push((sec, plan.route_type, dom, socks_proxy, fakeip_ranges));
                    }
                    let mut results = vec![Value::Null; planned.len()];
                    let mut set = tokio::task::JoinSet::new();
                    let mut next_idx = 0usize;
                    while next_idx < planned.len() || !set.is_empty() {
                        while set.len() < 4 && next_idx < planned.len() {
                            let idx = next_idx;
                            next_idx += 1;
                            let (sec, rt, dom, socks_proxy, fakeip_ranges) = planned[idx].clone();
                            set.spawn(async move {
                                (
                                    idx,
                                    probe_service_target(sec, rt, dom, socks_proxy, fakeip_ranges)
                                        .await,
                                )
                            });
                        }
                        if let Some(Ok((idx, val))) = set.join_next().await
                            && idx < results.len()
                        {
                            results[idx] = val;
                        }
                    }
                    Value::Array(results)
                }
                _ => json!([]),
            }
        }
        "leak_check_async" | "leak_check_status" | "leak_check" => {
            let jobs_dir = crate::store::runtime_state_dir().join("leak-jobs");
            let _ = std::fs::create_dir_all(&jobs_dir);
            if method == "leak_check_async" {
                let now = crate::store::unix_now_secs();
                let job_id = format!("rust-leak-{}", crate::store::unix_now_u64());
                let job_path = jobs_dir.join(format!("{job_id}.json"));
                let latest_path = jobs_dir.join("latest.json");
                let init_payload = json!({
                    "success": true,
                    "job_id": job_id,
                    "status": "running",
                    "running": true,
                    "progress": 10,
                    "stage": "probing",
                    "started_at": now,
                });
                let _ = crypto_gen::write_json_if_changed(&job_path, &init_payload);
                let _ = crypto_gen::write_json_if_changed(&latest_path, &init_payload);
                let state_c = Arc::clone(state);
                let core_c = Arc::clone(core);
                let job_id_bg = job_id.clone();
                tokio::spawn(async move {
                    let data = run_full_ubus_leak_check(&state_c, &core_c).await;
                    let finished = crate::store::unix_now_secs();
                    let done_payload = json!({
                        "success": true,
                        "job_id": job_id_bg,
                        "status": "done",
                        "running": false,
                        "progress": 100,
                        "stage": "done",
                        "started_at": now,
                        "finished_at": finished,
                        "data": data,
                    });
                    let _ = crypto_gen::write_json_if_changed(&job_path, &done_payload);
                    let _ = crypto_gen::write_json_if_changed(&latest_path, &done_payload);
                });
                init_payload
            } else if method == "leak_check_status" {
                let job_id = rest.first().map(String::as_str).unwrap_or("");
                let target_path = if !job_id.is_empty() && is_safe_sub_job_id(job_id) {
                    jobs_dir.join(format!("{job_id}.json"))
                } else {
                    jobs_dir.join("latest.json")
                };
                if let Ok(raw) = std::fs::read_to_string(&target_path)
                    && let Ok(val) = serde_json::from_str::<Value>(&raw)
                {
                    val
                } else {
                    json!({
                        "success": false,
                        "job_id": job_id,
                        "status": "not_found",
                        "running": false,
                        "progress": 0,
                        "error": "Leak check job not found"
                    })
                }
            } else {
                Box::pin(run_full_ubus_leak_check(state, core)).await
            }
        }
        _ => return None,
    };
    let s = serde_json::to_string(&out_val).unwrap_or_else(|_| "{}".to_string());
    Some((0, format!("{s}\n"), String::new()))
}

#[cfg(feature = "fuzzer")]
fn is_fuzzer_engine_arg(s: &str) -> bool {
    matches!(
        s.trim().to_ascii_lowercase().as_str(),
        "desync" | "zapret" | "zapret2" | "byedpi" | "all"
    )
}

#[cfg(feature = "fuzzer")]
fn is_fuzzer_target_arg(s: &str) -> bool {
    let lc = s.trim().to_ascii_lowercase();
    !lc.is_empty()
        && !is_fuzzer_engine_arg(&lc)
        && (lc.ends_with("_suite")
            || matches!(
                lc.as_str(),
                "youtube"
                    | "discord"
                    | "telegram"
                    | "twitch"
                    | "twitter"
                    | "instagram"
                    | "meta"
                    | "google"
                    | "ai"
                    | "custom"
            )
            || lc.starts_with("http://")
            || lc.starts_with("https://")
            || lc.starts_with("udp://"))
}

#[cfg(feature = "fuzzer")]
pub(crate) fn normalize_fuzzer_start_args<'a>(arg0: &'a str, arg1: &'a str) -> (&'a str, &'a str) {
    let a0 = arg0.trim();
    let a1 = arg1.trim();
    if is_fuzzer_target_arg(a0) && (a1.is_empty() || is_fuzzer_engine_arg(a1)) {
        let eng = if a1.is_empty() { "desync" } else { a1 };
        (eng, a0)
    } else {
        (
            if a0.is_empty() { "desync" } else { a0 },
            if a1.is_empty() { "youtube_suite" } else { a1 },
        )
    }
}

fn extract_non_empty_string_list(val: Option<&Value>) -> Vec<String> {
    let mut out = Vec::new();
    let push_unique = |out: &mut Vec<String>, s: &str| {
        let trimmed = s.trim();
        if !trimmed.is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(trimmed)) {
            out.push(trimmed.to_string());
        }
    };
    match val {
        Some(Value::Array(arr)) => {
            for item in arr {
                if let Some(s) = item.as_str() {
                    push_unique(&mut out, s);
                }
            }
        }
        Some(Value::String(s)) => {
            for part in s.split([',', ';', '\n']) {
                push_unique(&mut out, part);
            }
        }
        _ => {}
    }
    out
}

fn resolve_dns_benchmark_apply_recommendation(
    cache_path: &Path,
    dtype_arg: Option<&str>,
    daddr_arg: Option<&str>,
) -> Value {
    let arg_rec = dtype_arg
        .map(str::trim)
        .filter(|s| s.starts_with('{'))
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        .filter(Value::is_object);
    let effective_dtype_arg = if arg_rec.is_some() { None } else { dtype_arg };

    let cached_rec = std::fs::read_to_string(cache_path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|v| v.get("recommendation").cloned());

    let rec_str = |key: &str| -> Option<String> {
        arg_rec
            .as_ref()
            .and_then(|r| r.get(key))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| {
                cached_rec
                    .as_ref()
                    .and_then(|r| r.get(key))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            })
    };

    let dtype = effective_dtype_arg
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| rec_str("dns_type"))
        .unwrap_or_else(|| "doh".to_string());

    let upstream_mode = rec_str("dns_upstream_mode").unwrap_or_else(|| "parallel".to_string());

    let dns_servers = if let Some(addr) = daddr_arg.map(str::trim).filter(|s| !s.is_empty()) {
        vec![addr.to_string()]
    } else {
        let from_arg =
            extract_non_empty_string_list(arg_rec.as_ref().and_then(|r| r.get("dns_server")));
        let from_cache =
            extract_non_empty_string_list(cached_rec.as_ref().and_then(|r| r.get("dns_server")));
        if !from_arg.is_empty() {
            from_arg
        } else if !from_cache.is_empty() {
            from_cache
        } else {
            vec![
                "common.dot.dns.yandex.net/dns-query".to_string(),
                "dns.quad9.net/dns-query".to_string(),
            ]
        }
    };

    let bootstrap_servers = {
        let from_arg = extract_non_empty_string_list(
            arg_rec.as_ref().and_then(|r| r.get("bootstrap_dns_server")),
        );
        let from_cache = extract_non_empty_string_list(
            cached_rec
                .as_ref()
                .and_then(|r| r.get("bootstrap_dns_server")),
        );
        if !from_arg.is_empty() {
            from_arg
        } else if !from_cache.is_empty() {
            from_cache
        } else {
            vec!["77.88.8.8".to_string(), "9.9.9.9".to_string()]
        }
    };

    let fallback_servers = {
        let from_arg = extract_non_empty_string_list(
            arg_rec.as_ref().and_then(|r| r.get("dns_fallback_server")),
        );
        let from_cache = extract_non_empty_string_list(
            cached_rec
                .as_ref()
                .and_then(|r| r.get("dns_fallback_server")),
        );
        if !from_arg.is_empty() {
            from_arg
        } else if !from_cache.is_empty() {
            from_cache
        } else {
            bootstrap_servers.clone()
        }
    };

    let reason = rec_str("reason").unwrap_or_else(|| {
        "Отобраны резолверы с наименьшей измеренной задержкой отклика".to_string()
    });

    json!({
        "dns_type": dtype,
        "dns_upstream_mode": upstream_mode,
        "dns_server": dns_servers,
        "bootstrap_dns_server": bootstrap_servers,
        "dns_fallback_server": fallback_servers,
        "reason": reason
    })
}

fn apply_dns_benchmark_recommendation_to_section(sec: &mut Map<String, Value>, rec: &Value) {
    if let Some(dtype) = rec.get("dns_type").and_then(Value::as_str) {
        sec.insert("dns_type".to_string(), json!(dtype));
    }
    if let Some(mode) = rec.get("dns_upstream_mode").and_then(Value::as_str) {
        sec.insert("dns_upstream_mode".to_string(), json!(mode));
    }
    if let Some(servers) = rec.get("dns_server").filter(|v| v.is_array()) {
        sec.insert("dns_server".to_string(), servers.clone());
    }
    if let Some(boot) = rec.get("bootstrap_dns_server").filter(|v| v.is_array()) {
        sec.insert("bootstrap_dns_server".to_string(), boot.clone());
    }
    if let Some(fb) = rec.get("dns_fallback_server").filter(|v| v.is_array()) {
        sec.insert("dns_fallback_server".to_string(), fb.clone());
    }
    // Clear legacy single-value fallback so GlobalSettings::default() ("1.0.0.1")
    // does not leak into compiled dns-fallback servers.
    sec.insert("fallback_dns_server".to_string(), json!(""));
}

fn apply_dns_benchmark_recommendation_to_settings(
    settings: &mut crate::store::GlobalSettings,
    rec: &Value,
) {
    if let Some(dtype) = rec.get("dns_type").and_then(Value::as_str) {
        let trimmed = dtype.trim();
        if !trimmed.is_empty() {
            settings.dns_type = trimmed.to_string();
        }
    }
    if let Some(mode) = rec.get("dns_upstream_mode").and_then(Value::as_str) {
        let trimmed = mode.trim();
        if !trimmed.is_empty() {
            settings.dns_upstream_mode = trimmed.to_string();
        }
    }
    if let Some(servers) = rec.get("dns_server").and_then(Value::as_array) {
        let list: Vec<String> = servers
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        if !list.is_empty() {
            settings.dns_servers = list;
        }
    }
    if let Some(boot) = rec.get("bootstrap_dns_server").and_then(Value::as_array) {
        let list: Vec<String> = boot
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        if !list.is_empty() {
            settings.bootstrap_dns_servers = list;
        }
    }
    if let Some(fb) = rec.get("dns_fallback_server").and_then(Value::as_array) {
        let list: Vec<String> = fb
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        if !list.is_empty() {
            settings.dns_fallback_servers = list;
        }
    }
    settings.fallback_dns_server.clear();
}

pub(crate) fn read_dns_benchmark_status_cached() -> Value {
    let cache_path = crate::store::runtime_state_dir().join("dns-benchmark-cache.json");
    if let Ok(raw) = std::fs::read_to_string(&cache_path)
        && let Ok(val) = serde_json::from_str::<Value>(&raw)
    {
        return val;
    }
    json!({
        "success": true,
        "status": "idle",
        "running": false,
        "completed": false,
        "progress": 0,
        "current_server": "",
        "results": [],
        "recommendation": null
    })
}

async fn execute_cli_part_dns_fuzzer(
    method: &str,
    rest: &[String],
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> Option<CliExecOutput> {
    let out_val = match method {
        "dns_benchmark_async" | "dns_benchmark_status" | "dns_benchmark" => {
            let now = crate::store::unix_now_secs();
            let cache_path = crate::store::runtime_state_dir().join("dns-benchmark-cache.json");
            let cached_val = if method == "dns_benchmark_status" {
                std::fs::read_to_string(&cache_path)
                    .ok()
                    .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            } else {
                None
            };
            if let Some(cached) = cached_val {
                cached
            } else {
                let candidates: &[(&str, &str, &str, &str, &str, &str)] = &[
                    (
                        "yandex_udp",
                        "Yandex",
                        "Primary",
                        "udp",
                        "77.88.8.8",
                        "77.88.8.8",
                    ),
                    (
                        "yandex_udp2",
                        "Yandex",
                        "Secondary",
                        "udp",
                        "77.88.8.1",
                        "77.88.8.1",
                    ),
                    (
                        "yandex_doh",
                        "Yandex",
                        "DoH Unfiltered",
                        "doh",
                        "https://common.dot.dns.yandex.net/dns-query",
                        "77.88.8.8",
                    ),
                    (
                        "cloudflare_udp",
                        "Cloudflare",
                        "Primary",
                        "udp",
                        "1.1.1.1",
                        "1.1.1.1",
                    ),
                    (
                        "cloudflare_udp2",
                        "Cloudflare",
                        "Secondary",
                        "udp",
                        "1.0.0.1",
                        "1.0.0.1",
                    ),
                    (
                        "cloudflare_doh",
                        "Cloudflare",
                        "DoH Encrypted",
                        "doh",
                        "https://cloudflare-dns.com/dns-query",
                        "1.1.1.1",
                    ),
                    (
                        "google_udp",
                        "Google",
                        "Primary",
                        "udp",
                        "8.8.8.8",
                        "8.8.8.8",
                    ),
                    (
                        "google_udp2",
                        "Google",
                        "Secondary",
                        "udp",
                        "8.8.4.4",
                        "8.8.4.4",
                    ),
                    (
                        "google_doh",
                        "Google",
                        "DoH Encrypted",
                        "doh",
                        "https://dns.google/dns-query",
                        "8.8.8.8",
                    ),
                    (
                        "adguard_udp",
                        "AdGuard",
                        "Default",
                        "udp",
                        "94.140.14.14",
                        "94.140.14.14",
                    ),
                    (
                        "adguard_doh",
                        "AdGuard",
                        "DoH AdBlock",
                        "doh",
                        "https://dns.adguard-dns.com/dns-query",
                        "94.140.14.14",
                    ),
                    (
                        "comss_udp",
                        "Comss.one",
                        "Direct",
                        "udp",
                        "92.223.109.31",
                        "92.223.109.31",
                    ),
                    (
                        "comss_doh",
                        "Comss.one",
                        "DoH",
                        "doh",
                        "https://dns.comss.one/dns-query",
                        "92.223.109.31",
                    ),
                    (
                        "controld_udp",
                        "Control D",
                        "Unfiltered",
                        "udp",
                        "76.76.2.0",
                        "76.76.2.0",
                    ),
                    (
                        "controld_doh",
                        "Control D",
                        "DoH Encrypted",
                        "doh",
                        "https://freedns.controld.com/p0",
                        "76.76.2.0",
                    ),
                    ("quad9_udp", "Quad9", "Primary", "udp", "9.9.9.9", "9.9.9.9"),
                    (
                        "quad9_doh",
                        "Quad9",
                        "DoH Secure",
                        "doh",
                        "https://dns.quad9.net/dns-query",
                        "9.9.9.9",
                    ),
                    (
                        "mullvad_udp",
                        "Mullvad",
                        "Privacy",
                        "udp",
                        "194.242.2.2",
                        "194.242.2.2",
                    ),
                    (
                        "mullvad_doh",
                        "Mullvad",
                        "DoH Privacy",
                        "doh",
                        "https://dns.mullvad.net/dns-query",
                        "194.242.2.2",
                    ),
                    (
                        "opendns_udp",
                        "OpenDNS",
                        "Standard",
                        "udp",
                        "208.67.222.222",
                        "208.67.222.222",
                    ),
                    (
                        "opendns_doh",
                        "OpenDNS",
                        "DoH Encrypted",
                        "doh",
                        "https://doh.opendns.com/dns-query",
                        "208.67.222.222",
                    ),
                    (
                        "alidns_doh",
                        "AliDNS",
                        "DoH",
                        "doh",
                        "https://dns.alidns.com/dns-query",
                        "223.5.5.5",
                    ),
                    (
                        "dnssb_doh",
                        "DNS.SB",
                        "DoH",
                        "doh",
                        "https://doh.dns.sb/dns-query",
                        "185.222.222.222",
                    ),
                    (
                        "dnspod_doh",
                        "DNSPod",
                        "DoH",
                        "doh",
                        "https://dns.pub/dns-query",
                        "119.29.29.29",
                    ),
                    (
                        "nextdns_doh",
                        "NextDNS",
                        "DoH Unconfigured",
                        "doh",
                        "https://dns.nextdns.io",
                        "45.90.28.0",
                    ),
                    (
                        "dns4eu_doh",
                        "DNS4EU",
                        "DoH Unfiltered",
                        "doh",
                        "https://unfiltered.joindns4.eu/dns-query",
                        "86.54.11.100",
                    ),
                    (
                        "360_doh",
                        "360 DNS",
                        "DoH",
                        "doh",
                        "https://doh.360.cn/dns-query",
                        "101.226.4.6",
                    ),
                    (
                        "canadian_shield_doh",
                        "CIRA Canadian Shield",
                        "DoH Private",
                        "doh",
                        "https://private.canadianshield.cira.ca/dns-query",
                        "149.112.121.10",
                    ),
                    (
                        "digitale_gesellschaft_doh",
                        "Digitale Gesellschaft",
                        "DoH",
                        "doh",
                        "https://dns.digitale-gesellschaft.ch/dns-query",
                        "185.95.218.42",
                    ),
                    (
                        "restena_doh",
                        "Restena",
                        "DoH",
                        "doh",
                        "https://dnspub.restena.lu/dns-query",
                        "158.64.1.29",
                    ),
                    (
                        "iij_doh",
                        "IIJ",
                        "DoH",
                        "doh",
                        "https://public.dns.iij.jp/dns-query",
                        "103.2.57.5",
                    ),
                    (
                        "libredns_doh",
                        "LibreDNS",
                        "DoH",
                        "doh",
                        "https://doh.libredns.gr/dns-query",
                        "116.202.176.26",
                    ),
                    (
                        "switch_doh",
                        "SWITCH",
                        "DoH",
                        "doh",
                        "https://dns.switch.ch/dns-query",
                        "130.59.31.248",
                    ),
                    (
                        "applied_privacy_doh",
                        "Applied Privacy",
                        "DoH",
                        "doh",
                        "https://doh.applied-privacy.net/query",
                        "146.255.56.98",
                    ),
                    (
                        "uncensoreddns_doh",
                        "UncensoredDNS",
                        "DoH",
                        "doh",
                        "https://anycast.uncensoreddns.org/dns-query",
                        "91.239.100.100",
                    ),
                    (
                        "rethinkdns_doh",
                        "RethinkDNS",
                        "DoH",
                        "doh",
                        "https://sky.rethinkdns.com/dns-query",
                        "104.21.83.62",
                    ),
                    (
                        "xfinity_doh",
                        "Comcast Xfinity",
                        "DoH",
                        "doh",
                        "https://doh.xfinity.com/dns-query",
                        "75.75.75.75",
                    ),
                ];
                let mut join_set = tokio::task::JoinSet::new();
                for &(id, provider, tag, dtype, address, ip) in candidates {
                    let id_s = id.to_string();
                    let provider_s = provider.to_string();
                    let tag_s = tag.to_string();
                    let dtype_s = dtype.to_string();
                    let address_s = address.to_string();
                    let ip_s = ip.to_string();
                    join_set.spawn(async move {
                        let measured: Option<u64> = if dtype_s == "udp" {
                            probe_udp_dns_rtt_ms(&format!("{ip_s}:53"), "google.com")
                                .await
                                .ok()
                                .map(|ms| ms.round().max(1.0) as u64)
                        } else {
                            let target = format!("{ip_s}:443");
                            let start = std::time::Instant::now();
                            tokio::time::timeout(
                                Duration::from_millis(800),
                                crate::net_stack::connect_tcp_bypass_host(&target),
                            )
                            .await
                            .ok()
                            .and_then(|r| r.ok())
                            .map(|_| (start.elapsed().as_millis() as u64).max(1))
                        };
                        let ok = measured.is_some();
                        let latency = measured.unwrap_or(0);
                        let status = if !ok {
                            "unreachable"
                        } else if latency <= 35 {
                            "excellent"
                        } else if latency <= 85 {
                            "good"
                        } else {
                            "slow"
                        };
                        let score = if ok {
                            100u64.saturating_sub(latency / 2).max(20)
                        } else {
                            0
                        };
                        json!({
                            "id": id_s,
                            "name": provider_s,
                            "provider": provider_s,
                            "tag": tag_s,
                            "type": dtype_s,
                            "address": address_s,
                            "ip": ip_s,
                            "reachable": ok,
                            "latency": latency,
                            "latency_ms": latency,
                            "avg_ms": latency,
                            "min_ms": latency,
                            "max_ms": latency,
                            "lossPct": if ok { 0 } else { 100 },
                            "success_rate": if ok { 100 } else { 0 },
                            "status": status,
                            "score": score,
                            "recommended": false
                        })
                    });
                }
                let mut rows = Vec::with_capacity(candidates.len());
                while let Some(Ok(row)) = join_set.join_next().await {
                    rows.push(row);
                }
                rows.sort_by_key(|r| {
                    let ok = r.get("reachable").and_then(Value::as_bool).unwrap_or(false);
                    let lat = r.get("latency").and_then(Value::as_u64).unwrap_or(9999);
                    (if ok { 0 } else { 1 }, lat)
                });
                let fastest_doh: Vec<String> = rows
                    .iter()
                    .filter(|r| {
                        r.get("reachable").and_then(Value::as_bool) == Some(true)
                            && r.get("type").and_then(Value::as_str) == Some("doh")
                    })
                    .take(2)
                    .filter_map(|r| {
                        r.get("address")
                            .and_then(Value::as_str)
                            .map(|s| s.trim_start_matches("https://").to_string())
                    })
                    .collect();
                let fastest_udp: Vec<String> = rows
                    .iter()
                    .filter(|r| {
                        r.get("reachable").and_then(Value::as_bool) == Some(true)
                            && r.get("type").and_then(Value::as_str) == Some("udp")
                    })
                    .take(2)
                    .filter_map(|r| r.get("ip").and_then(Value::as_str).map(String::from))
                    .collect();
                if let Some(first_ok) = rows
                    .iter_mut()
                    .find(|r| r.get("reachable").and_then(Value::as_bool) == Some(true))
                    && let Some(obj) = first_ok.as_object_mut()
                {
                    obj.insert("recommended".to_string(), json!(true));
                }
                let rec_doh = if fastest_doh.is_empty() {
                    vec![
                        "common.dot.dns.yandex.net/dns-query".to_string(),
                        "dns.quad9.net/dns-query".to_string(),
                    ]
                } else {
                    fastest_doh
                };
                let rec_udp = if fastest_udp.is_empty() {
                    vec!["77.88.8.8".to_string(), "9.9.9.9".to_string()]
                } else {
                    fastest_udp
                };
                let rec_fallback = rec_udp.clone();
                let resp = json!({
                    "success": true,
                    "message": "Бенчмарк DNS выполнен",
                    "job_id": "rust-dns-bench-1",
                    "status": "completed",
                    "running": false,
                    "completed": true,
                    "progress": 100,
                    "current_server": "",
                    "started_at": now.saturating_sub(1),
                    "finished_at": now,
                    "error": null,
                    "results": rows,
                    "recommendation": {
                        "dns_type": "doh",
                        "dns_upstream_mode": "parallel",
                        "dns_server": rec_doh,
                        "bootstrap_dns_server": rec_udp,
                        "dns_fallback_server": rec_fallback,
                        "reason": "Отобраны резолверы с наименьшей измеренной задержкой отклика"
                    }
                });
                if let Some(parent) = cache_path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = crypto_gen::write_json_if_changed(&cache_path, &resp);
                resp
            }
        }
        "dns_speed_test_start" => {
            let payload_str = rest.first().map(String::as_str).unwrap_or("{}");
            let req: Value = serde_json::from_str(payload_str).unwrap_or_else(|_| json!({}));
            dns_speed_test_start(&req).await
        }
        "dns_speed_test_status" => dns_speed_test_status(),
        "dns_benchmark_stop" => json!({
            "success": true,
            "stopped": true
        }),
        "dns_benchmark_apply" => {
            let cache_path = crate::store::runtime_state_dir().join("dns-benchmark-cache.json");
            let dtype_arg = rest.first().map(|s| s.trim()).filter(|s| !s.is_empty());
            let daddr_arg = rest.get(1).map(|s| s.trim()).filter(|s| !s.is_empty());
            let rec = resolve_dns_benchmark_apply_recommendation(&cache_path, dtype_arg, daddr_arg);
            let dtype = rec
                .get("dns_type")
                .and_then(Value::as_str)
                .unwrap_or("doh")
                .to_string();
            let primary_addr = rec
                .get("dns_server")
                .and_then(Value::as_array)
                .and_then(|arr| arr.first())
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if let Ok(mut store) = json_sections_store().write() {
                if let Some(sec) = store.get_mut("settings").and_then(Value::as_object_mut) {
                    apply_dns_benchmark_recommendation_to_section(sec, &rec);
                }
                persist_json_sections(&store);
            }
            let mut candidate = state.data.read().await.clone();
            apply_dns_benchmark_recommendation_to_settings(&mut candidate.settings, &rec);
            if let Err(err) = transaction::commit_transaction(state, candidate).await {
                json!({
                    "success": false,
                    "error": format!("{err:#}")
                })
            } else {
                {
                    let committed = state.data.read().await;
                    sync_from_store_to_json_and_cache(&committed);
                }
                LAST_SYNCED_STORE_GEN.store(
                    state.store_generation(),
                    std::sync::atomic::Ordering::Release,
                );
                sync_legacy_uci_mirror_if_exists(&get_json_sections_snapshot());
                if !core.is_manually_stopped() {
                    if is_daemon_mode() {
                        let core_bg = Arc::clone(core);
                        tokio::spawn(async move {
                            let _ = core_bg.apply_or_reload().await;
                        });
                    } else {
                        let _ = Box::pin(core.apply_or_reload()).await;
                    }
                }
                json!({
                    "success": true,
                    "message": "Рекомендованная конфигурация DNS применена",
                    "dns_type": dtype,
                    "dns_server": primary_addr,
                    "recommendation": rec
                })
            }
        }
        "fuzzer_strategies" => {
            #[cfg(not(feature = "fuzzer"))]
            {
                let _ = rest;
                requires_full_json()
            }
            #[cfg(feature = "fuzzer")]
            {
                let mode = rest.first().map(String::as_str).unwrap_or("presets");
                let engine_filter = rest.get(1).map(String::as_str).unwrap_or("");
                let target = rest.get(2).map(String::as_str).unwrap_or("");
                let bin_path = core.resolve_bin_path().await;
                crate::fuzzer::get_strategies_catalog_for_target(
                    mode,
                    engine_filter,
                    target,
                    &bin_path,
                )
            }
        }
        "fuzzer_start" => {
            #[cfg(not(feature = "fuzzer"))]
            {
                let _ = rest;
                requires_full_json()
            }
            #[cfg(feature = "fuzzer")]
            {
                let raw0 = rest.first().map(String::as_str).unwrap_or("");
                let raw1 = rest.get(1).map(String::as_str).unwrap_or("");
                let (engine, target) = normalize_fuzzer_start_args(raw0, raw1);
                let custom_url = rest.get(2).map(String::as_str).unwrap_or("");
                let rule_section = rest.get(3).map(String::as_str).unwrap_or("");
                let custom_file = rest.get(4).map(String::as_str).unwrap_or("");
                let mode = rest.get(5).map(String::as_str).unwrap_or("presets");
                let timeout_secs =
                    crate::fuzzer::parse_fuzzer_timeout_secs(rest.get(6).map(String::as_str), 2700);
                let device_profile = rest.get(7).map(String::as_str).unwrap_or("auto");
                let bin_path = core.resolve_bin_path().await;
                Box::pin(crate::fuzzer::start_benchmark_with_profile(
                    bin_path,
                    engine,
                    target,
                    custom_url,
                    rule_section,
                    custom_file,
                    mode,
                    timeout_secs,
                    device_profile,
                ))
                .await
            }
        }
        "fuzzer_status" => {
            #[cfg(not(feature = "fuzzer"))]
            {
                requires_full_json()
            }
            #[cfg(feature = "fuzzer")]
            crate::fuzzer::get_status()
        }
        "fuzzer_stop" => {
            #[cfg(not(feature = "fuzzer"))]
            {
                requires_full_json()
            }
            #[cfg(feature = "fuzzer")]
            crate::fuzzer::stop().await
        }
        "desync_scoreboard" => Box::pin(crate::diagnostics::build_desync_scoreboard(core)).await,
        "speedtest_start" => {
            let size_mb = rest
                .first()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(25);
            let section = rest.get(1).map(String::as_str).unwrap_or("direct");
            let mirror = rest.get(2).map(String::as_str).unwrap_or("cloudflare");
            Box::pin(crate::diagnostics::start_speedtest_job(
                state, size_mb, section, mirror,
            ))
            .await
        }
        "speedtest_status" => crate::diagnostics::get_speedtest_status(),
        "speedtest_cancel" => crate::diagnostics::cancel_speedtest_job(),
        "mtu_auto_scan" => {
            let target = rest
                .first()
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty());
            Box::pin(crate::diagnostics::run_mtu_auto_scan(target)).await
        }
        "ticket_export" => Box::pin(crate::snapshots::build_client_transfer_ticket(state)).await,
        "ticket_import" => {
            let cur_secs = get_json_sections_snapshot();
            let raw_ticket = rest.first().map(String::as_str).unwrap_or("");
            match Box::pin(crate::snapshots::import_client_transfer_ticket(
                state, &cur_secs, raw_ticket,
            ))
            .await
            {
                crate::snapshots::ImportOutcome::ResponseOnly(v) => v,
                crate::snapshots::ImportOutcome::AppliedState {
                    response,
                    new_sections,
                } => {
                    set_json_sections_snapshot(new_sections);
                    {
                        let cur = state.data.read().await;
                        sync_section_cache(&cur);
                    }
                    let _ = Box::pin(core.apply_or_reload()).await;
                    state.live.write().await.push_event(
                        "info",
                        "snapshots",
                        "Применён клиентский билет переноса конфигурации",
                    );
                    response
                }
            }
        }
        "fuzzer_device_profiles" => {
            #[cfg(not(feature = "fuzzer"))]
            {
                requires_full_json()
            }
            #[cfg(feature = "fuzzer")]
            crate::fuzzer::get_device_profiles_catalog()
        }
        "fuzzer_apply_device" => {
            #[cfg(not(feature = "fuzzer"))]
            {
                let _ = rest;
                requires_full_json()
            }
            #[cfg(feature = "fuzzer")]
            {
                let raw_json = rest.first().map(String::as_str).unwrap_or("{}");
                let Ok(payload) = serde_json::from_str::<Value>(raw_json) else {
                    return Some((
                        0,
                        json!({
                            "success": false,
                            "error": "Некорректный JSON параметров привязки стратегии к устройству"
                        })
                        .to_string(),
                        String::new(),
                    ));
                };
                let _uci_guard = uci_mutex().lock().await;
                let apply_res = {
                    if let Ok(mut store) = json_sections_store().write() {
                        let res = apply_device_desync_strategy_to_store(&mut store, &payload);
                        if res.is_ok() {
                            persist_json_sections(&store);
                        }
                        res
                    } else {
                        Err("Внутренняя блокировка хранилища секций".to_string())
                    }
                };
                drop(_uci_guard);

                match apply_res {
                    Ok((sec_id, sec_label)) => {
                        if let Err(err) = Box::pin(sync_uci_to_rust_store(state, core)).await {
                            json!({
                                "success": false,
                                "error": err
                            })
                        } else {
                            let _ = Box::pin(core.apply_or_reload()).await;
                            json!({
                                "success": true,
                                "applied": true,
                                "section_id": sec_id,
                                "label": sec_label,
                                "message": format!("Создана или обновлена приоритетная секция «{sec_label}»")
                            })
                        }
                    }
                    Err(err) => json!({
                        "success": false,
                        "error": err
                    }),
                }
            }
        }
        "fuzzer_apply" | "fuzzer_auto_apply" => {
            #[cfg(not(feature = "fuzzer"))]
            {
                let _ = rest;
                requires_full_json()
            }
            #[cfg(feature = "fuzzer")]
            {
                let bin_path = core.resolve_bin_path().await;
                if method == "fuzzer_apply" {
                    let engine_arg = rest.first().map(String::as_str).unwrap_or("");
                    if let Err(err) = crate::fuzzer::validate_engine_request(engine_arg, &bin_path)
                    {
                        return Some((
                            0,
                            json!({
                                "success": false,
                                "error": err
                            })
                            .to_string(),
                            String::new(),
                        ));
                    }
                }

                let (args_str, target_rule, strat_name) = if method == "fuzzer_auto_apply" {
                    let target_rule = rest.first().map(String::as_str).unwrap_or("").trim();
                    let st = crate::fuzzer::get_status();
                    let best = st.get("best_strategy").cloned().or_else(|| {
                        st.get("results").and_then(Value::as_array).and_then(|arr| {
                            arr.iter()
                                .find(|r| r.get("success").and_then(Value::as_bool) == Some(true))
                                .cloned()
                        })
                    });
                    let Some(best_obj) = best else {
                        return Some((
                            0,
                            json!({
                                "success": false,
                                "error": "Нет проверенной рабочей стратегии для автоприменения"
                            })
                            .to_string(),
                            String::new(),
                        ));
                    };
                    let a = best_obj
                        .get("args")
                        .and_then(Value::as_str)
                        .unwrap_or("preset=auto")
                        .to_string();
                    let n = best_obj
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("Desync Profile")
                        .to_string();
                    (a, target_rule.to_string(), n)
                } else {
                    let a = rest
                        .get(1)
                        .map(String::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or("preset=auto")
                        .to_string();
                    let t = rest
                        .get(2)
                        .map(String::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    (a.clone(), t, a)
                };

                let _uci_guard = uci_mutex().lock().await;
                let apply_res = {
                    if let Ok(mut store) = json_sections_store().write() {
                        let res =
                            apply_desync_strategy_to_store(&mut store, &target_rule, &args_str);
                        if res.is_ok() {
                            persist_json_sections(&store);
                        }
                        res
                    } else {
                        Err("Внутренняя блокировка хранилища секций".to_string())
                    }
                };
                drop(_uci_guard);

                match apply_res {
                    Ok(applied_section) => {
                        if let Err(err) = Box::pin(sync_uci_to_rust_store(state, core)).await {
                            json!({
                                "success": false,
                                "error": err
                            })
                        } else {
                            let _ = Box::pin(core.apply_or_reload()).await;

                            json!({
                                "success": true,
                                "applied": true,
                                "engine": "desync",
                                "args": args_str,
                                "strategy_name": strat_name,
                                "target_rule": applied_section,
                                "message": "Профиль десинхронизации tachyon-core сохранён и применён"
                            })
                        }
                    }
                    Err(err) => json!({
                        "success": false,
                        "error": err
                    }),
                }
            }
        }
        "fuzzer_ai_synthesize" => {
            #[cfg(not(feature = "fuzzer"))]
            {
                let _ = rest;
                requires_full_json()
            }
            #[cfg(feature = "fuzzer")]
            {
                let first = rest.first().map(String::as_str).unwrap_or("");
                if first == "status" {
                    let target = "youtube_suite";
                    crate::fuzzer::synthesize_ai_strategies(target, "")
                } else if first == "async" {
                    let target = rest.get(2).map(String::as_str).unwrap_or("youtube_suite");
                    let prompt = rest.get(4).map(String::as_str).unwrap_or("");
                    crate::fuzzer::synthesize_ai_strategies(target, prompt)
                } else {
                    let target = rest.get(1).map(String::as_str).unwrap_or("youtube_suite");
                    let prompt = rest.get(3).map(String::as_str).unwrap_or("");
                    crate::fuzzer::synthesize_ai_strategies(target, prompt)
                }
            }
        }
        "fuzzer_get_patterns" => {
            #[cfg(not(feature = "fuzzer"))]
            {
                requires_full_json()
            }
            #[cfg(feature = "fuzzer")]
            crate::fuzzer::get_patterns()
        }
        "fuzzer_save_patterns" => {
            #[cfg(not(feature = "fuzzer"))]
            {
                let _ = rest;
                requires_full_json()
            }
            #[cfg(feature = "fuzzer")]
            {
                let arg = rest.first().map(String::as_str).unwrap_or("{}");
                crate::fuzzer::save_patterns(arg)
            }
        }
        "fuzzer_reset_patterns" => {
            #[cfg(not(feature = "fuzzer"))]
            {
                requires_full_json()
            }
            #[cfg(feature = "fuzzer")]
            crate::fuzzer::reset_patterns()
        }
        "fuzzer_detect_dpi" => {
            #[cfg(not(feature = "fuzzer"))]
            {
                let _ = rest;
                requires_full_json()
            }
            #[cfg(feature = "fuzzer")]
            {
                let target = rest.first().map(String::as_str).unwrap_or("youtube_suite");
                let custom_url = rest.get(1).map(String::as_str).unwrap_or("");
                let bin_path = core.resolve_bin_path().await;
                Box::pin(crate::fuzzer::detect_wan_filtering(
                    &bin_path, target, custom_url,
                ))
                .await
            }
        }
        "fuzzer_history" => {
            #[cfg(not(feature = "fuzzer"))]
            {
                requires_full_json()
            }
            #[cfg(feature = "fuzzer")]
            crate::fuzzer::get_history()
        }
        "fuzzer_clear_history" => {
            #[cfg(not(feature = "fuzzer"))]
            {
                requires_full_json()
            }
            #[cfg(feature = "fuzzer")]
            crate::fuzzer::clear_history()
        }
        "fuzzer_inspect_start" => {
            #[cfg(not(feature = "fuzzer"))]
            {
                let _ = rest;
                requires_full_json()
            }
            #[cfg(feature = "fuzzer")]
            {
                let target = rest.first().map(String::as_str).unwrap_or("youtube_suite");
                let custom_targets = rest.get(1).map(String::as_str).unwrap_or("");
                let brute = rest
                    .get(2)
                    .map(|s| {
                        s == "1"
                            || s.eq_ignore_ascii_case("true")
                            || s.eq_ignore_ascii_case("brute")
                    })
                    .unwrap_or(false);
                let verify_kb = rest
                    .get(3)
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(64);
                let probe_protocols = rest
                    .get(4)
                    .map(|s| !(s == "0" || s.eq_ignore_ascii_case("false")))
                    .unwrap_or(true);
                let bin_path = core.resolve_bin_path().await;
                let proxy_mode = { state.data.read().await.settings.proxy_mode.clone() };
                Box::pin(crate::fuzzer::start_inspect_audit(
                    bin_path,
                    target,
                    custom_targets,
                    brute,
                    verify_kb,
                    probe_protocols,
                    &proxy_mode,
                ))
                .await
            }
        }
        "fuzzer_inspect_status" => {
            #[cfg(not(feature = "fuzzer"))]
            {
                requires_full_json()
            }
            #[cfg(feature = "fuzzer")]
            crate::fuzzer::get_inspect_status()
        }
        "fuzzer_inspect_stop" => {
            #[cfg(not(feature = "fuzzer"))]
            {
                requires_full_json()
            }
            #[cfg(feature = "fuzzer")]
            crate::fuzzer::stop_inspect().await
        }
        _ => return None,
    };
    let s = serde_json::to_string(&out_val).unwrap_or_else(|_| "{}".to_string());
    Some((0, format!("{s}\n"), String::new()))
}

fn parse_route_explain_cli_args(method: &str, rest: &[String]) -> (String, String, u16, String) {
    let mut domain = String::new();
    let mut dest_ip = String::new();
    let mut source_ip = String::new();
    let mut port = 443u16;
    let mut protocol = "tcp".to_string();
    if method == "route_explain" && !rest.is_empty() && !rest[0].starts_with('-') {
        source_ip = rest.first().cloned().unwrap_or_default();
        domain = rest.get(1).cloned().unwrap_or_default();
        port = rest
            .get(2)
            .and_then(|p| p.parse::<u16>().ok())
            .filter(|&p| p > 0)
            .unwrap_or(443);
        protocol = rest
            .get(3)
            .filter(|p| !p.starts_with('-'))
            .cloned()
            .unwrap_or_else(|| "tcp".to_string());
    } else {
        let mut idx = 0usize;
        while idx < rest.len() {
            match rest[idx].as_str() {
                "--domain" => {
                    domain = rest.get(idx + 1).cloned().unwrap_or_default();
                    idx += 2;
                }
                "--dest-ip" | "--ip" => {
                    dest_ip = rest.get(idx + 1).cloned().unwrap_or_default();
                    idx += 2;
                }
                "--source-ip" | "--src-ip" => {
                    source_ip = rest.get(idx + 1).cloned().unwrap_or_default();
                    idx += 2;
                }
                "--port" | "--dport" => {
                    port = rest
                        .get(idx + 1)
                        .and_then(|p| p.parse::<u16>().ok())
                        .filter(|&p| p > 0)
                        .unwrap_or(443);
                    idx += 2;
                }
                "--protocol" | "--proto" => {
                    protocol = rest
                        .get(idx + 1)
                        .cloned()
                        .unwrap_or_else(|| "tcp".to_string());
                    idx += 2;
                }
                other => {
                    if domain.is_empty() && !other.starts_with('-') {
                        domain = other.to_string();
                    }
                    idx += 1;
                }
            }
        }
    }
    let target = if !domain.trim().is_empty() {
        domain.trim().to_string()
    } else if !dest_ip.trim().is_empty() {
        dest_ip.trim().to_string()
    } else {
        "example.com".to_string()
    };
    let client_ip = if source_ip.trim().is_empty() || source_ip.trim() == "0.0.0.0" {
        "192.168.1.100".to_string()
    } else {
        source_ip.trim().to_string()
    };
    (client_ip, target, port, protocol)
}

async fn execute_cli_part_routes_state(
    method: &str,
    rest: &[String],
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    d: &crate::store::RouterStoreData,
    live: &crate::store::LiveTelemetry,
) -> CliExecOutput {
    let out_val = match method {
        "trace_rules" | "route_explain" => {
            if method == "trace_rules"
                && let Some(first) = rest.first().map(String::as_str)
                && first.trim_start().starts_with('{')
                && let Ok(payload) = serde_json::from_str::<Value>(first)
            {
                crate::diagnostics::trace_rules_two_mode(d, &payload)
            } else {
                let (client_ip, target, port, protocol) =
                    parse_route_explain_cli_args(method, rest);
                Box::pin(crate::diagnostics::explain_route_with_engine(
                    core, d, &client_ip, &target, port, &protocol,
                ))
                .await
            }
        }
        "probe_outbound_url" => {
            let first = rest.first().map(|s| s.trim()).unwrap_or("");
            if first.starts_with("http://") || first.starts_with("https://") {
                let group_id = rest.get(1).map(|s| s.trim()).unwrap_or("all");
                let timeout_ms = rest
                    .get(2)
                    .and_then(|s| s.trim().parse::<u64>().ok())
                    .unwrap_or(3000)
                    .clamp(1000, 10_000);
                Box::pin(handle_probe_outbound_url_batch(
                    d, core, first, group_id, timeout_ms,
                ))
                .await
            } else {
                let tag = if first.is_empty() { "Main-out" } else { first };
                let url = rest
                    .get(1)
                    .map(String::as_str)
                    .unwrap_or("https://www.gstatic.com/generate_204");
                probe_outbound_url_single(core, tag, url, 5000).await
            }
        }
        "resolve_domain" => {
            let domain = rest
                .iter()
                .find(|s| !s.starts_with('-'))
                .map(String::as_str)
                .unwrap_or("example.com");
            let start = std::time::Instant::now();
            let mut addresses = Vec::new();
            if let Ok(iter) = tokio::net::lookup_host((domain, 443)).await {
                for sock in iter {
                    let ip_str = sock.ip().to_string();
                    if !addresses.contains(&ip_str) {
                        addresses.push(ip_str);
                    }
                }
            }
            let latency_ms = start.elapsed().as_millis() as u64;
            let records: Vec<Value> = addresses
                .iter()
                .map(|ip| {
                    json!({
                        "type": if ip.contains(':') { "AAAA" } else { "A" },
                        "address": ip,
                        "ttl": 300
                    })
                })
                .collect();
            json!({
                "success": true,
                "domain": domain,
                "resolved": !addresses.is_empty(),
                "addresses": addresses,
                "ips": addresses,
                "records": records,
                "latency_ms": latency_ms.max(2)
            })
        }
        "hosts_list_update" => {
            #[cfg(not(feature = "adguard-hosts"))]
            {
                requires_full_json()
            }
            #[cfg(feature = "adguard-hosts")]
            match Box::pin(crate::adguard_hosts::update_hosts_lists(state, core, true)).await {
                Ok(val) => val,
                Err(e) => json!({
                    "ok": false,
                    "success": false,
                    "status": "error",
                    "running": false,
                    "completed": true,
                    "error": e.to_string(),
                }),
            }
        }
        "hosts_list_status" => {
            #[cfg(not(feature = "adguard-hosts"))]
            {
                requires_full_json()
            }
            #[cfg(feature = "adguard-hosts")]
            crate::adguard_hosts::get_hosts_list_status(d)
        }
        "toggle_client_bypass" => {
            let ip = rest.first().map(String::as_str).unwrap_or("");
            let mode = rest.get(1).map(String::as_str).unwrap_or("toggle");
            let mut cand = Box::new(d.clone());
            let bypassed = if !ip.is_empty()
                && let Some(cond) = cand.conditions.first_mut()
            {
                if let Some(pos) = cond.exclude_client_ips.iter().position(|x| x == ip) {
                    if mode == "enable" {
                        true
                    } else {
                        cond.exclude_client_ips.remove(pos);
                        false
                    }
                } else if mode == "disable" {
                    false
                } else {
                    cond.exclude_client_ips.push(ip.to_string());
                    true
                }
            } else {
                false
            };
            if let Err(e) =
                Box::pin(transaction::commit_transaction_boxed(state, cand, "save")).await
            {
                json!({
                    "success": false,
                    "ip": ip,
                    "error": format!("{e:#}")
                })
            } else {
                {
                    let saved = state.data.read().await;
                    sync_from_store_to_json_and_cache(&saved);
                }
                let core_c = Arc::clone(core);
                tokio::spawn(async move {
                    let _ = Box::pin(core_c.apply_or_reload()).await;
                });
                let mode_str = if bypassed { "direct" } else { "proxied" };
                json!({
                    "success": true,
                    "ip": ip,
                    "bypassed": bypassed,
                    "mode": mode_str,
                    "message": if bypassed {
                        format!("Клиент {ip} переведен в режим прямого соединения")
                    } else {
                        format!("Клиент {ip} переведен в режим маршрутизации через Tachyon")
                    }
                })
            }
        }
        "watchdog" | "watchdog_start" | "watchdog_stop" => {
            Box::pin(handle_watchdog_command(method, rest, d, state, core)).await
        }
        "wan_failover_status" => Box::pin(crate::watchdog::wan_failover_status(state)).await,
        "wan_failover_check" => Box::pin(crate::watchdog::wan_failover_check_now(core)).await,
        "telegram" | "telegram_status" | "telegram_start" | "telegram_stop"
        | "telegram_diagnose" | "telegram_test" | "telegram_set_lang" => {
            #[cfg(not(feature = "tg-bot"))]
            {
                let _ = (method, rest, d, state, core);
                if method == "telegram_status"
                    || (method == "telegram"
                        && rest.first().map(String::as_str).unwrap_or("status") == "status")
                {
                    return (0, "stopped\n".to_string(), String::new());
                }
                requires_full_json()
            }
            #[cfg(feature = "tg-bot")]
            {
                let (tg_action, tg_args): (&str, &[String]) = if method == "telegram" {
                    match rest.first().map(String::as_str).unwrap_or("status") {
                        "start" | "start-runtime" => {
                            ("telegram_start", rest.get(1..).unwrap_or(&[]))
                        }
                        "stop" | "stop-runtime" => ("telegram_stop", rest.get(1..).unwrap_or(&[])),
                        "diagnose" => ("telegram_diagnose", rest.get(1..).unwrap_or(&[])),
                        "test" => ("telegram_test", rest.get(1..).unwrap_or(&[])),
                        "set_lang" | "set-lang" | "lang" => {
                            ("telegram_set_lang", rest.get(1..).unwrap_or(&[]))
                        }
                        _ => ("telegram_status", rest.get(1..).unwrap_or(&[])),
                    }
                } else {
                    (method, rest)
                };

                match tg_action {
                    "telegram_status" => {
                        if crate::tg_bot::is_bot_effectively_running(d)
                            && let Some(pid) = crate::tg_bot::read_live_bot_pid()
                        {
                            return (0, format!("running (pid {pid})\n"), String::new());
                        }
                        return (0, "stopped\n".to_string(), String::new());
                    }
                    "telegram_test" => {
                        return match Box::pin(crate::tg_bot::send_test_notification(state)).await {
                            Ok(sent) => (
                                0,
                                format!(
                                "{}\n",
                                serde_json::to_string(&json!({
                                    "success": true,
                                    "sent": sent,
                                    "message": format!("Тестовое уведомление отправлено ({sent})")
                                }))
                                .unwrap_or_default()
                            ),
                                String::new(),
                            ),
                            Err(e) => (
                                0,
                                format!(
                                    "{}\n",
                                    serde_json::to_string(&json!({
                                        "success": false,
                                        "error": format!("{e}"),
                                        "message": format!("{e}")
                                    }))
                                    .unwrap_or_default()
                                ),
                                String::new(),
                            ),
                        };
                    }
                    "telegram_diagnose" => {
                        Box::pin(crate::tg_bot::diagnose_bot_connection(state, core)).await
                    }
                    "telegram_set_lang" => {
                        let raw = tg_args.first().map(String::as_str).unwrap_or("ru");
                        let lang = if raw.trim().eq_ignore_ascii_case("en") {
                            "en"
                        } else {
                            "ru"
                        };
                        if d.telegram.language != lang {
                            let mut candidate = Box::new(d.clone());
                            candidate.telegram.language = lang.to_string();
                            let tg_copy = candidate.telegram.clone();
                            let _ = Box::pin(transaction::commit_transaction_boxed(
                                state, candidate, "save",
                            ))
                            .await;
                            sync_telegram_section_to_json(&tg_copy);
                            crate::tg_bot::notify_bot_wakeup();
                        }
                        json!({
                            "success": true,
                            "ok": true,
                            "language": lang
                        })
                    }
                    "telegram_start" | "telegram_stop" => {
                        let target = tg_action == "telegram_start";
                        crate::tg_bot::set_runtime_override(Some(target));
                        crate::tg_bot::notify_bot_wakeup();
                        let (running, configured) = if d.telegram.enabled != target {
                            let mut effective = Box::new(d.clone());
                            effective.telegram.enabled = target;
                            let tg_copy = effective.telegram.clone();
                            let run = crate::tg_bot::is_bot_effectively_running(&effective);
                            let cfgd = !effective.telegram.bot_token.trim().is_empty()
                                && !effective.telegram.admin_ids.is_empty();
                            if let Err(e) = Box::pin(transaction::commit_transaction_boxed(
                                state, effective, "save",
                            ))
                            .await
                            {
                                return (
                                    1,
                                    format!(
                                        "{}\n",
                                        serde_json::to_string(&json!({
                                            "success": false,
                                            "ok": false,
                                            "error": format!("{e}"),
                                        }))
                                        .unwrap_or_default()
                                    ),
                                    String::new(),
                                );
                            }
                            sync_telegram_section_to_json(&tg_copy);
                            (run, cfgd)
                        } else {
                            (
                                crate::tg_bot::is_bot_effectively_running(d),
                                !d.telegram.bot_token.trim().is_empty()
                                    && !d.telegram.admin_ids.is_empty(),
                            )
                        };
                        json!({
                            "success": true,
                            "ok": true,
                            "enabled": target,
                            "running": running,
                            "configured": configured,
                            "status": if running { "running" } else { "stopped" }
                        })
                    }
                    _ => json!({ "success": false }),
                }
            }
        }
        "snapshot_list" => crate::snapshots::snapshot_list(state),
        "snapshot_save" => {
            let name = rest
                .first()
                .map(String::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("manual");
            let cur_secs = get_json_sections_snapshot();
            Box::pin(crate::snapshots::snapshot_save(state, &cur_secs, name)).await
        }
        "snapshot_restore" => {
            let file_arg = rest.first().map(String::as_str).unwrap_or("");
            match Box::pin(crate::snapshots::snapshot_restore(state, file_arg)).await {
                Ok((prof, restored_secs)) => {
                    set_json_sections_snapshot(restored_secs);
                    {
                        let cur = state.data.read().await;
                        sync_section_cache(&cur);
                    }
                    let _ = Box::pin(core.apply_or_reload()).await;
                    state.live.write().await.push_event(
                        "info",
                        "snapshots",
                        &format!("Восстановлен снапшот '{}' ({})", prof.name, prof.stamp),
                    );
                    json!({
                        "success": true,
                        "name": prof.name,
                        "stamp": prof.stamp,
                        "counts": prof.counts
                    })
                }
                Err(e) => json!({
                    "success": false,
                    "message": format!("{e}")
                }),
            }
        }
        "snapshot_delete" => {
            let file_arg = rest.first().map(String::as_str).unwrap_or("");
            crate::snapshots::snapshot_delete(state, file_arg)
        }
        "snapshot_diff" => {
            let file_arg = rest.first().map(String::as_str).unwrap_or("");
            let cur_secs = get_json_sections_snapshot();
            Box::pin(crate::snapshots::snapshot_diff(state, &cur_secs, file_arg)).await
        }
        "snapshot_export" => {
            let cur_secs = get_json_sections_snapshot();
            Box::pin(crate::snapshots::snapshot_export(
                state,
                &cur_secs,
                rest.first().map(String::as_str),
            ))
            .await
        }
        "snapshot_import" => {
            let cur_secs = get_json_sections_snapshot();
            let preserve_subscriptions = rest.get(1).and_then(|s| match s.trim() {
                "preserve" | "preserve=true" | "preserve_subscriptions=true" | "true" | "1" => {
                    Some(true)
                }
                "no-preserve"
                | "preserve=false"
                | "preserve_subscriptions=false"
                | "false"
                | "0" => Some(false),
                _ => None,
            });
            match Box::pin(crate::snapshots::snapshot_import_with_options(
                state,
                &cur_secs,
                rest.first().map(String::as_str),
                preserve_subscriptions,
            ))
            .await
            {
                crate::snapshots::ImportOutcome::ResponseOnly(v) => v,
                crate::snapshots::ImportOutcome::AppliedState {
                    response,
                    new_sections,
                } => {
                    set_json_sections_snapshot(new_sections);
                    {
                        let cur = state.data.read().await;
                        sync_section_cache(&cur);
                    }
                    let _ = Box::pin(core.apply_or_reload()).await;
                    state.live.write().await.push_event(
                        "info",
                        "snapshots",
                        "Применён код переноса конфигурации",
                    );
                    response
                }
            }
        }
        "reset_settings" => {
            let cur_secs = get_json_sections_snapshot();
            match Box::pin(crate::snapshots::reset_settings_to_defaults(
                state, &cur_secs,
            ))
            .await
            {
                Ok((resp, default_secs)) => {
                    set_json_sections_snapshot(default_secs);
                    {
                        let cur = state.data.read().await;
                        sync_section_cache(&cur);
                    }
                    let _ = Box::pin(core.apply_or_reload()).await;
                    state.live.write().await.push_event(
                        "warn",
                        "settings",
                        "Настройки сброшены к заводским значениям",
                    );
                    resp
                }
                Err(e) => json!({
                    "success": false,
                    "message": format!("{e}")
                }),
            }
        }
        "event_query" | "event_tail" => {
            let limit = rest
                .first()
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(50)
                .clamp(1, 200);
            let mut items: Vec<Value> = live
                .events
                .iter()
                .enumerate()
                .rev()
                .take(limit)
                .map(|(idx, ev)| {
                    json!({
                        "id": format!("evt-{}-{idx}", ev.timestamp),
                        "ts": ev.timestamp,
                        "event": format!("{}.{}", ev.subsystem, ev.level),
                        "severity": ev.level,
                        "source": ev.subsystem,
                        "message": ev.message
                    })
                })
                .collect();
            if items.is_empty() {
                let now = crate::store::unix_now_secs();
                items.push(json!({
                    "id": "evt-0",
                    "ts": now,
                    "event": "service.running",
                    "severity": "info",
                    "source": "tachyon-core",
                    "message": format!("tachyon-core {} active", live.core_version)
                }));
            }
            Value::Array(items)
        }
        "event_stats" => {
            let now = crate::store::unix_now_secs();
            let count = live.events.len();
            let bytes: usize = live
                .events
                .iter()
                .map(|e| e.message.len() + e.subsystem.len() + 32)
                .sum();
            let oldest = live.events.first().map(|e| e.timestamp).unwrap_or(now);
            let newest = live.events.last().map(|e| e.timestamp).unwrap_or(now);
            json!({
                "count": count,
                "bytes": bytes,
                "oldest_ts": oldest,
                "newest_ts": newest
            })
        }
        "event_record" => {
            let now = crate::store::unix_now_secs();
            let ev_name = rest.first().map(String::as_str).unwrap_or("custom.event");
            let sev = rest.get(2).map(String::as_str).unwrap_or("info");
            let src = rest.get(3).map(String::as_str).unwrap_or("tachyon");
            let msg = rest.get(4).map(String::as_str).unwrap_or(ev_name);
            state.live.write().await.push_event(sev, src, msg);
            json!({
                "id": format!("evt-{now}"),
                "ts": now,
                "event": ev_name,
                "severity": sev,
                "source": src,
                "message": msg
            })
        }
        "event_clear" => {
            state.live.write().await.events.clear();
            json!({ "success": true })
        }
        "job_list" => {
            let items: Vec<Value> = live
                .jobs
                .iter()
                .rev()
                .map(|j| {
                    json!({
                        "id": j.id,
                        "kind": j.kind,
                        "action": j.kind,
                        "phase": j.status,
                        "status": j.status,
                        "progress": j.progress_pct,
                        "message": j.logs.last().map(String::as_str).unwrap_or(""),
                        "created_at": j.created_at,
                        "started_at": j.created_at,
                        "finished_at": j.updated_at
                    })
                })
                .collect();
            Value::Array(items)
        }
        "job_query" => {
            let jid = rest.first().map(String::as_str).unwrap_or("");
            if let Some(j) = live.jobs.iter().find(|x| x.id == jid) {
                json!({
                    "id": j.id,
                    "found": true,
                    "kind": j.kind,
                    "action": j.kind,
                    "phase": j.status,
                    "status": j.status,
                    "progress": j.progress_pct,
                    "message": j.logs.last().map(String::as_str).unwrap_or("OK"),
                    "logs": j.logs,
                    "result": j.result,
                    "created_at": j.created_at,
                    "started_at": j.created_at,
                    "finished_at": j.updated_at
                })
            } else {
                json!({
                    "id": jid,
                    "found": false,
                    "status": "not_found",
                    "phase": "not_found",
                    "progress": 0,
                    "message": "Job not found",
                    "error": "Job not found"
                })
            }
        }
        "job_cancel" | "job_request_cancel" | "job_gc" => {
            let mut removed = 0usize;
            {
                let mut l = state.live.write().await;
                if method == "job_gc" {
                    let before = l.jobs.len();
                    l.jobs.retain(|j| j.status == "running");
                    removed = before.saturating_sub(l.jobs.len());
                } else if let Some(jid) = rest.first().map(String::as_str)
                    && let Some(j) = l.jobs.iter_mut().find(|x| x.id == jid)
                {
                    j.status = "cancelled".to_string();
                    j.updated_at = crate::store::unix_now_secs();
                }
            }
            json!({
                "ok": true,
                "requested": true,
                "removed": removed
            })
        }
        "known_good" | "known_good_list" => {
            let now = crate::store::unix_now_secs();
            let has_lkg = state.lkg_path.is_file();
            let lkg_bytes = std::fs::read(&state.lkg_path).unwrap_or_default();
            let cur_bytes = std::fs::read(&state.path).unwrap_or_default();
            let lkg_sha = if has_lkg {
                crypto_gen::sha256_bytes_hex(&lkg_bytes)
            } else {
                String::new()
            };
            let is_same = has_lkg && lkg_bytes == cur_bytes;
            let mtime = std::fs::metadata(&state.lkg_path)
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(now);
            let checks_passed = u32::from(has_lkg)
                + u32::from(live.core_running)
                + u32::from(live.nft_table_active)
                + u32::from(!live.lkg_observing)
                + u32::from(is_same);
            json!({
                "has_known_good": has_lkg,
                "is_active_config_known_good": is_same,
                "history_count": usize::from(has_lkg),
                "manifest": {
                    "promoted_at": mtime,
                    "promoted_at_iso": crate::snapshots::unix_secs_to_stamp(mtime),
                    "promotion_reason": "verified_runtime",
                    "engine": "tachyon-core",
                    "sha256": lkg_sha
                },
                "observation": {
                    "status": if live.lkg_observing { "observing" } else if live.core_running { "healthy" } else { "degraded" },
                    "reason": if live.lkg_observing { "observation_window" } else if live.core_running { "all_probes_passed" } else { "core_stopped" },
                    "started_at": now.saturating_sub(60),
                    "window_seconds": live.lkg_remaining_secs.max(120),
                    "remaining_seconds": live.lkg_remaining_secs,
                    "checks_passed": checks_passed,
                    "all_passed": !live.lkg_observing && live.core_running && live.nft_table_active
                }
            })
        }
        "known_good_promote" | "known_good_save" => {
            let ok = transaction::promote_to_known_good(&state.lkg_path, d).is_ok();
            if ok {
                let active_id = {
                    let mut live = state.live.write().await;
                    live.lkg_observing = false;
                    live.lkg_remaining_secs = 0;
                    live.last_auto_rollback_reason.clear();
                    live.last_auto_rollback_ts = 0;
                    live.push_event(
                        "info",
                        "known_good",
                        "Manual promotion to Last Known Good snapshot",
                    );
                    live.active_revision_id.clone()
                };
                let _target_opt = if active_id.trim().is_empty() {
                    None
                } else {
                    Some(active_id.as_str())
                };
                #[cfg(feature = "config-history")]
                let _ = crate::config_history::mark_revision_status(
                    _target_opt,
                    "working",
                    "Подтверждён вручную (LKG)",
                );
            }
            json!({ "success": ok, "ok": ok })
        }
        "known_good_restore" => {
            if let Ok(restored) = transaction::load_known_good(&state.lkg_path) {
                if let Err(e) = Box::pin(transaction::commit_transaction_boxed(
                    state,
                    Box::new(restored),
                    "save",
                ))
                .await
                {
                    json!({ "success": false, "ok": false, "error": format!("{e:#}") })
                } else {
                    {
                        let cur = state.data.read().await;
                        sync_from_store_to_json_and_cache(&cur);
                    }
                    let _ = Box::pin(core.apply_or_reload()).await;
                    json!({ "success": true, "ok": true })
                }
            } else {
                json!({ "success": false, "ok": false, "error": "Снимок Last Known Good не найден" })
            }
        }
        "known_good_clear" => {
            let _ = std::fs::remove_file(&state.lkg_path);
            json!({ "success": true, "ok": true })
        }
        "escalation_status" => {
            let mut reasons = Vec::new();
            let mut level = 0u32;
            if live.emergency_bypass_active {
                level = 2;
                reasons.push("emergency_direct_bypass");
            } else if !live.core_running {
                level = 1;
                reasons.push("core_not_running");
            } else if !live.nft_table_active {
                level = 1;
                reasons.push("nft_table_inactive");
            }
            let level_name = match level {
                0 => "nominal",
                1 => "elevated",
                _ => "critical",
            };
            json!({
                "level": level,
                "level_name": level_name,
                "active": level > 0,
                "reasons": reasons,
                "cooldown_remaining": live.lkg_remaining_secs
            })
        }
        "emergency_status" => {
            let recovery_attempts = live
                .events
                .iter()
                .filter(|e| e.subsystem == "recovery" || e.subsystem == "watchdog")
                .count();
            json!({
                "active": live.emergency_bypass_active,
                "enabled": d.settings.emergency_direct_bypass,
                "since": live.emergency_bypass_since,
                "reason": live.emergency_bypass_reason,
                "failsafe_active": live.emergency_bypass_active || !live.core_running,
                "recovery_attempts": recovery_attempts
            })
        }
        "server_stats" | "server_query" | "server_best" => {
            let now = crate::store::unix_now_secs();
            let mut entries = Vec::new();
            let mut sec_counts = Map::new();
            let mut proto_counts = Map::new();
            let mut sum_lat = 0u64;
            let mut measured_cnt = 0usize;
            let mut seen_tags = std::collections::HashSet::new();
            let mut best_cand: Option<(String, u32, String, String)> = None;
            let all_built = crate::config_gen::build_all_source_outbounds(d);

            for (owner_sec, src, _) in collect_section_sources_with_owner(d, "all") {
                let nodes = all_built.get(&src.id).map(Vec::as_slice).unwrap_or(&[]);
                if nodes.is_empty() {
                    let tag = src.id.clone();
                    if !seen_tags.insert(tag.clone()) {
                        continue;
                    }
                    let ms_opt = live.node_latencies_ms.get(&tag).copied();
                    let ms = ms_opt.unwrap_or(0);
                    if ms > 0 {
                        sum_lat += u64::from(ms);
                        measured_cnt += 1;
                        if best_cand.as_ref().is_none_or(|b| ms < b.1) {
                            best_cand =
                                Some((tag.clone(), ms, owner_sec.clone(), src.source_type.clone()));
                        }
                    }
                    let proto = if src.source_type.is_empty() {
                        "vless".to_string()
                    } else {
                        src.source_type.clone()
                    };
                    *sec_counts
                        .entry(owner_sec.clone())
                        .or_insert_with(|| json!(0)) = json!(
                        sec_counts
                            .get(&owner_sec)
                            .and_then(Value::as_u64)
                            .unwrap_or(0)
                            + 1
                    );
                    *proto_counts
                        .entry(proto.clone())
                        .or_insert_with(|| json!(0)) = json!(
                        proto_counts
                            .get(&proto)
                            .and_then(Value::as_u64)
                            .unwrap_or(0)
                            + 1
                    );
                    entries.push(json!({
                        "tag": tag,
                        "name": if src.name.is_empty() { &src.id } else { &src.name },
                        "type": proto,
                        "section": owner_sec,
                        "last_status": if ms_opt.is_some() { "ok" } else { "untested" },
                        "last_latency": ms,
                        "last_checked": now,
                        "last_error": "",
                        "total_probes": usize::from(ms_opt.is_some()),
                        "successful_probes": usize::from(ms > 0),
                        "failed_probes": 0,
                        "consecutive_failures": 0,
                        "avg_latency": ms,
                        "min_latency": ms,
                        "max_latency": ms,
                        "jitter": 0,
                        "success_rate": if ms > 0 { 100 } else { 0 }
                    }));
                } else {
                    for (tag, out_val, _) in nodes {
                        if !seen_tags.insert(tag.clone()) {
                            continue;
                        }
                        let ms_opt = live.node_latencies_ms.get(tag).copied();
                        let ms = ms_opt.unwrap_or(0);
                        let raw_type = out_val
                            .get("type")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| {
                                if src.source_type.is_empty() {
                                    "vless"
                                } else {
                                    &src.source_type
                                }
                            });
                        let (proto, protocol_label) = if raw_type == "wireguard" {
                            let (canonical, label) =
                                classify_wireguard_family_protocol(src, out_val);
                            (canonical.to_string(), Some(label))
                        } else {
                            (raw_type.to_string(), None)
                        };
                        if ms > 0 {
                            sum_lat += u64::from(ms);
                            measured_cnt += 1;
                            if best_cand.as_ref().is_none_or(|b| ms < b.1) {
                                best_cand =
                                    Some((tag.clone(), ms, owner_sec.clone(), proto.clone()));
                            }
                        }
                        *sec_counts
                            .entry(owner_sec.clone())
                            .or_insert_with(|| json!(0)) = json!(
                            sec_counts
                                .get(&owner_sec)
                                .and_then(Value::as_u64)
                                .unwrap_or(0)
                                + 1
                        );
                        *proto_counts
                            .entry(proto.clone())
                            .or_insert_with(|| json!(0)) = json!(
                            proto_counts
                                .get(&proto)
                                .and_then(Value::as_u64)
                                .unwrap_or(0)
                                + 1
                        );
                        let mut entry = json!({
                            "tag": tag,
                            "name": tag,
                            "type": proto,
                            "section": owner_sec,
                            "last_status": if ms_opt.is_some() { "ok" } else { "untested" },
                            "last_latency": ms,
                            "last_checked": now,
                            "last_error": "",
                            "total_probes": usize::from(ms_opt.is_some()),
                            "successful_probes": usize::from(ms > 0),
                            "failed_probes": 0,
                            "consecutive_failures": 0,
                            "avg_latency": ms,
                            "min_latency": ms,
                            "max_latency": ms,
                            "jitter": 0,
                            "success_rate": if ms > 0 { 100 } else { 0 }
                        });
                        if let (Some(lbl), Some(obj)) = (protocol_label, entry.as_object_mut()) {
                            obj.insert("protocol_label".to_string(), json!(lbl));
                        }
                        entries.push(entry);
                    }
                }
            }
            if method == "server_query" || method == "server_best" {
                Value::Array(entries)
            } else {
                let total = entries.len();
                let avg_lat = if measured_cnt > 0 {
                    sum_lat / (measured_cnt as u64)
                } else {
                    0
                };
                let best_srv = best_cand.map(|(tag, ms, sec, p)| {
                    json!({
                        "tag": tag,
                        "latency_ms": ms,
                        "section": sec,
                        "type": p
                    })
                });
                json!({
                    "total_servers": total,
                    "healthy_count": measured_cnt,
                    "unhealthy_count": 0,
                    "untested_count": total.saturating_sub(measured_cnt),
                    "avg_latency_ms": avg_lat,
                    "best_server": best_srv,
                    "worst_server": best_srv,
                    "sections": sec_counts,
                    "protocols": proto_counts,
                    "last_updated": now,
                    "servers": entries
                })
            }
        }
        "server_probe" => {
            let tag = rest.first().map(String::as_str).unwrap_or("Main-out");
            let encoded_tag = url_encode_component(tag);
            let test_url = url_encode_component(&d.settings.latency_test_url);
            let path = format!("/proxies/{encoded_tag}/delay?url={test_url}&timeout=2500");
            match core.clash_request("GET", &path, None).await {
                Ok(val) => {
                    let ms = val.get("delay").and_then(Value::as_u64).unwrap_or(0) as u32;
                    if ms > 0 {
                        let mut l = state.live.write().await;
                        if l.node_latencies_ms.len() < crate::store::MAX_NODE_LATENCIES {
                            l.node_latencies_ms.insert(tag.to_string(), ms);
                        }
                    }
                    json!({
                        "tag": tag,
                        "status": if ms > 0 { "ok" } else { "failed" },
                        "latency_ms": ms,
                        "avg_latency_ms": ms,
                        "success_rate": if ms > 0 { 100 } else { 0 },
                        "error": if ms > 0 { "" } else { "timeout" }
                    })
                }
                Err(e) => json!({
                    "tag": tag,
                    "status": "failed",
                    "latency_ms": 0,
                    "avg_latency_ms": 0,
                    "success_rate": 0,
                    "error": format!("{e}")
                }),
            }
        }
        "server_probe_all" => {
            let test_url = url_encode_component(&d.settings.latency_test_url);
            let mut targets: Vec<(String, String, String)> = Vec::new();
            let mut seen = std::collections::HashSet::new();
            let all_built = crate::config_gen::build_all_source_outbounds(d);
            for (owner_sec, src, _) in collect_section_sources_with_owner(d, "all") {
                for (tag, out_val, _) in all_built.get(&src.id).map(Vec::as_slice).unwrap_or(&[]) {
                    if seen.insert(tag.clone()) {
                        let p = out_val
                            .get("type")
                            .and_then(Value::as_str)
                            .unwrap_or("vless")
                            .to_string();
                        targets.push((tag.clone(), owner_sec.clone(), p));
                    }
                }
            }
            let mut results = Vec::new();
            let mut ok_count = 0usize;
            for (tag, owner_sec, proto) in targets {
                let encoded_tag = url_encode_component(&tag);
                let path = format!("/proxies/{encoded_tag}/delay?url={test_url}&timeout=2500");
                let (ok, ms, err_msg) = match core.clash_request("GET", &path, None).await {
                    Ok(v) => {
                        let d_ms = v.get("delay").and_then(Value::as_u64).unwrap_or(0) as u32;
                        if d_ms > 0 {
                            ok_count += 1;
                            let mut l = state.live.write().await;
                            if l.node_latencies_ms.len() < crate::store::MAX_NODE_LATENCIES {
                                l.node_latencies_ms.insert(tag.clone(), d_ms);
                            }
                            (true, d_ms, String::new())
                        } else {
                            (false, 0, "timeout".to_string())
                        }
                    }
                    Err(e) => (false, 0, format!("{e}")),
                };
                results.push(json!({
                    "tag": tag,
                    "section": owner_sec,
                    "type": proto,
                    "ok": ok,
                    "latency_ms": ms,
                    "error": err_msg
                }));
            }
            let count = results.len();
            json!({
                "total_probed": count,
                "successful": ok_count,
                "failed": count.saturating_sub(ok_count),
                "results": results
            })
        }
        "server_stats_reset" => {
            state.live.write().await.node_latencies_ms.clear();
            json!({ "success": true })
        }
        "stability_report" | "stability_status" => {
            let now = crate::store::unix_now_secs();
            let sys = sys_info::collect_host_info();
            let is_entware = crate::platform::is_entware();
            let dnsmasq = if is_entware {
                None
            } else {
                Some(sys_info::collect_dnsmasq_status())
            };
            let daemon_up = sys_info::daemon_uptime_secs();
            let total_srv = d.outbound_sources.len();
            let healthy_srv = live.node_latencies_ms.values().filter(|&&v| v > 0).count();
            let used_pct = (sys.memory_used_mb * 100)
                .checked_div(sys.memory_total_mb)
                .unwrap_or(0) as u32;
            let pressure = if used_pct >= 90 {
                "critical"
            } else if used_pct >= 75 {
                "elevated"
            } else {
                "normal"
            };
            let uptime_pretty = format_uptime_pretty(sys.host_uptime_secs);
            let avg_lat: u64 = if live.node_latencies_ms.is_empty() {
                0
            } else {
                live.node_latencies_ms
                    .values()
                    .map(|&v| u64::from(v))
                    .sum::<u64>()
                    / (live.node_latencies_ms.len() as u64)
            };
            let (watchdog_restarts, engine_crashes, wan_flaps, dns_failovers, config_rollbacks) =
                compute_stability_event_counters(&live.events);
            let mut score: i32 = 100;
            let mut penalties: Vec<&str> = Vec::new();
            if !live.core_running {
                score -= 35;
                penalties.push("core_stopped");
            }
            if !live.nft_table_active {
                score -= 15;
                penalties.push("nft_inactive");
            }
            if used_pct >= 90 {
                score -= 15;
                penalties.push("high_memory_pressure");
            }
            let score = score.clamp(0, 100) as u32;
            let grade = if score >= 90 {
                "optimal"
            } else if score >= 65 {
                "degraded"
            } else {
                "critical"
            };
            #[cfg_attr(not(feature = "monitoring-full"), allow(unused_mut))]
            let mut out = if method == "stability_status" {
                #[allow(unused_mut)]
                let mut res = json!({
                    "timestamp": now,
                    "score": score,
                    "grade": grade,
                    "system_uptime": uptime_pretty,
                    "wan_flaps": wan_flaps,
                    "watchdog_restarts": watchdog_restarts,
                    "engine_crashes": engine_crashes,
                    "dns_failovers": dns_failovers,
                    "config_rollbacks": config_rollbacks,
                    "memory_used_pct": used_pct,
                    "memory_pressure": pressure,
                    "healthy_servers": healthy_srv,
                    "total_servers": total_srv,
                    "avg_latency_ms": avg_lat
                });
                #[cfg(feature = "monitoring-full")]
                if let Some(map) = res.as_object_mut() {
                    map.insert("service_health".to_string(), json!(live.service_health));
                    map.insert(
                        "adaptive_probes".to_string(),
                        json!(live.adaptive_probe_stats),
                    );
                }
                res
            } else {
                let mut sec_counts = Map::new();
                for sec in &d.sections {
                    let cnt = collect_section_sources_with_owner(d, &sec.id).len();
                    sec_counts.insert(sec.id.clone(), json!(cnt));
                }
                let best_srv = live
                    .node_latencies_ms
                    .iter()
                    .filter(|&(_, &ms)| ms > 0)
                    .min_by_key(|&(_, &ms)| ms)
                    .map(|(tag, &ms)| {
                        json!({
                            "tag": tag,
                            "latency_ms": ms
                        })
                    });
                let total_kb = sys.memory_total_mb * 1024;
                let used_kb = sys.memory_used_mb * 1024;
                let free_kb = total_kb.saturating_sub(used_kb);
                let core_fds = sys_info::count_open_fds(live.core_pid);
                let daemon_fds = sys_info::count_open_fds(None);
                let (sys_fd_alloc, sys_fd_max) = std::fs::read_to_string("/proc/sys/fs/file-nr")
                    .ok()
                    .and_then(|raw| {
                        let mut it = raw.split_whitespace();
                        let alloc = it.next()?.parse::<u64>().ok()?;
                        let _unused = it.next()?;
                        let max = it.next()?.parse::<u64>().ok()?;
                        Some((alloc, max.max(1)))
                    })
                    .unwrap_or(((core_fds + daemon_fds) as u64, 65536));
                let sys_fd_pct = ((sys_fd_alloc * 100) / sys_fd_max.max(1)) as u32;
                let running_jobs = live.jobs.iter().filter(|j| j.status == "running").count();
                let failed_jobs = live.jobs.iter().filter(|j| j.status == "failed").count();
                let cancelled_jobs = live.jobs.iter().filter(|j| j.status == "cancelled").count();
                let recent_incidents: Vec<Value> = live
                    .events
                    .iter()
                    .rev()
                    .filter(|e| e.level == "warn" || e.level == "error")
                    .take(10)
                    .map(|e| {
                        json!({
                            "ts": e.timestamp,
                            "severity": e.level,
                            "subsystem": e.subsystem,
                            "message": e.message
                        })
                    })
                    .collect();

                let mut daemons_map = serde_json::Map::new();
                daemons_map.insert(
                    "tachyon-core".to_string(),
                    json!({
                        "running": live.core_running,
                        "pid": live.core_pid,
                        "uptime_seconds": live.core_uptime_secs,
                        "pretty": format_uptime_pretty(live.core_uptime_secs)
                    }),
                );
                let wd_running = core.is_watchdog_effectively_running().await;
                daemons_map.insert(
                    "watchdog".to_string(),
                    json!({
                        "running": wd_running,
                        "pid": wd_running.then(std::process::id),
                        "uptime_seconds": daemon_up,
                        "pretty": format_uptime_pretty(daemon_up)
                    }),
                );
                if let Some(ref dm) = dnsmasq {
                    daemons_map.insert(
                        "dnsmasq".to_string(),
                        json!({
                            "running": dm.running,
                            "pid": dm.pid,
                            "uptime_seconds": dm.uptime_secs,
                            "pretty": if dm.running { format_uptime_pretty(dm.uptime_secs) } else { String::new() }
                        }),
                    );
                }

                #[allow(unused_mut)]
                let mut report = json!({
                    "timestamp": now,
                    "health": {
                        "score": score,
                        "grade": grade,
                        "penalties": penalties
                    },
                    "uptimes": {
                        "system": {
                            "seconds": sys.host_uptime_secs,
                            "pretty": uptime_pretty
                        },
                        "daemons": Value::Object(daemons_map)
                    },
                    "restarts_and_flaps": {
                        "wan_flaps": wan_flaps,
                        "watchdog_restarts": watchdog_restarts,
                        "engine_crashes": engine_crashes,
                        "dnsmasq_restarts": 0,
                        "dns_failovers": dns_failovers,
                        "config_rollbacks": config_rollbacks
                    },
                    "resources": {
                        "memory": {
                            "total_kb": total_kb,
                            "free_kb": free_kb,
                            "available_kb": free_kb,
                            "used_kb": used_kb,
                            "used_pct": used_pct,
                            "pressure_level": pressure,
                            "swap_total_kb": sys.zram_total_bytes / 1024,
                            "swap_free_kb": sys.zram_total_bytes.saturating_sub(sys.zram_used_bytes) / 1024,
                            "swap_used_kb": sys.zram_used_bytes / 1024,
                            "daemons_rss_kb": {
                                "tachyon-core": live.core_rss_bytes / 1024,
                                "tachyon": sys.panel_rss_bytes / 1024
                            }
                        },
                        "file_descriptors": {
                            "system_allocated": sys_fd_alloc,
                            "system_max": sys_fd_max,
                            "system_used_pct": sys_fd_pct,
                            "daemons": {
                                "tachyon-core": core_fds,
                                "tachyon": daemon_fds
                            }
                        },
                        "orphans": {
                            "count": 0,
                            "orphans": []
                        }
                    },
                    "jobs": {
                        "total_jobs": live.jobs.len(),
                        "running_jobs": running_jobs,
                        "failed_jobs": failed_jobs,
                        "cancelled_jobs": cancelled_jobs,
                        "last_failed_job": null
                    },
                    "server_fleet": {
                        "total_servers": total_srv,
                        "healthy_count": healthy_srv,
                        "unhealthy_count": 0,
                        "untested_count": total_srv.saturating_sub(healthy_srv),
                        "avg_latency_ms": avg_lat,
                        "best_server": best_srv,
                        "sections": sec_counts
                    },
                    "recent_incidents": recent_incidents
                });
                #[cfg(feature = "monitoring-full")]
                if let Some(map) = report.as_object_mut() {
                    map.insert("service_health".to_string(), json!(live.service_health));
                    map.insert(
                        "adaptive_probes".to_string(),
                        json!(live.adaptive_probe_stats),
                    );
                }
                report
            };
            #[cfg(feature = "monitoring-full")]
            if let Some(obj) = out.as_object_mut() {
                let views = crate::temp_overrides::list_views_in(
                    &crate::temp_overrides::temp_overrides_dir_for_state(state),
                    d,
                    now,
                );
                obj.insert("temp_overrides".to_string(), json!(views));
            }
            out
        }
        _ => json!({
            "success": false,
            "error": format!("Unsupported method: {method}")
        }),
    };

    let s = serde_json::to_string(&out_val).unwrap_or_else(|_| "{}".to_string());
    (0, format!("{s}\n"), String::new())
}

async fn handle_service_action_async(
    act: &str,
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> Value {
    let act = act.to_string();
    let job_id = format!("rust-svc-{}", crate::store::unix_now_u64());
    let jobs_dir = crate::store::runtime_state_dir().join("service-jobs");
    let _ = std::fs::create_dir_all(&jobs_dir);
    let job_path = jobs_dir.join(format!("{job_id}.json"));
    let sync_err = if act == "stop" {
        core.set_manual_stop(true);
        sync_uci_to_rust_store_with_reload(state, core, false)
            .await
            .err()
    } else {
        sync_uci_to_rust_store(state, core).await.err()
    };
    let action_res: Result<(), String> = if let Some(err) = sync_err {
        Err(err)
    } else {
        match act.as_str() {
            "stop" => core.stop().await.map_err(|e| format!("{e:#}")),
            "start" => core.start().await.map_err(|e| format!("{e:#}")),
            "restart" => core.restart().await.map_err(|e| format!("{e:#}")),
            _ => core.apply_or_reload().await.map_err(|e| format!("{e:#}")),
        }
    };
    let payload = match action_res {
        Ok(()) => {
            let d_now = state.data.read().await.clone();
            sync_section_cache(&d_now);
            json!({
                "success": true,
                "job_id": job_id,
                "kind": "service",
                "action": act,
                "status": "completed",
                "running": false,
                "completed": true,
                "exit_code": 0,
                "message": "OK"
            })
        }
        Err(err) => json!({
            "success": false,
            "job_id": job_id,
            "kind": "service",
            "action": act,
            "status": "failed",
            "running": false,
            "completed": true,
            "exit_code": 1,
            "error": err,
            "message": err
        }),
    };
    let _ = crypto_gen::write_json_if_changed(&job_path, &payload);
    payload
}

pub(crate) async fn handle_watchdog_command(
    method: &str,
    rest: &[String],
    d: &crate::store::RouterStoreData,
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> Value {
    let sub = rest.first().map(String::as_str).unwrap_or("status");
    let effective_action = if method == "watchdog_start" {
        "start"
    } else if method == "watchdog_stop" {
        "stop"
    } else {
        sub
    };
    let mut cleared_backoffs = 0usize;
    let enabled = if effective_action == "start" || effective_action == "stop" {
        let target = effective_action == "start";
        let mut candidate = d.clone();
        candidate.settings.enable_watchdog = target;
        let _ = transaction::commit_transaction(state, candidate).await;
        if target {
            core.set_manual_stop(false);
        }
        if let Ok(mut store) = json_sections_store().write() {
            if let Some(sec) = store.get_mut("settings").and_then(Value::as_object_mut) {
                sec.insert(
                    "watchdog_enable".to_string(),
                    json!(if target { "1" } else { "0" }),
                );
            }
            persist_json_sections(&store);
        }
        target
    } else if effective_action == "reset_backoff" {
        let mut wd = core.watchdog.lock().await;
        cleared_backoffs = wd.self_heal.backoffs.len();
        wd.self_heal.reset_all_backoffs();
        wd.proxy_health_fail_streak = 0;
        d.settings.enable_watchdog
    } else {
        d.settings.enable_watchdog
    };
    let running = enabled && !core.is_manually_stopped();
    let live = state.live.read().await.clone();
    let now = crate::store::unix_now_secs();
    let (restarts_10m, active_backoffs) = {
        let wd = core.watchdog.lock().await;
        let r10 = wd
            .restart_timestamps
            .iter()
            .filter(|&&t| now.saturating_sub(t) <= 600)
            .count();
        let backs: Vec<Value> = wd.self_heal.active_backoffs_json(now);
        (r10, backs)
    };
    json!({
        "success": true,
        "enabled": enabled,
        "running": running,
        "pid": running.then(std::process::id),
        "uptime_seconds": sys_info::daemon_uptime_secs(),
        "status": if running { "running" } else { "stopped" },
        "self_heal_mode": d.settings.self_heal_mode,
        "watchdog_state": live.watchdog_state,
        "last_action": live.watchdog_last_action,
        "last_action_ts": live.watchdog_last_action_ts,
        "restarts_10m": restarts_10m,
        "emergency_bypass_active": live.emergency_bypass_active,
        "emergency_bypass_reason": live.emergency_bypass_reason,
        "flash_writes_1h": live.self_heal_flash_writes_1h,
        "actions_10m": live.self_heal_actions_10m,
        "active_backoffs": active_backoffs,
        "cleared_backoffs": cleared_backoffs,
    })
}

fn mask_subscription_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Some(scheme_end) = trimmed.find("://") {
        let after_scheme = &trimmed[scheme_end + 3..];
        let host_part = if let Some(rel) = after_scheme.find(['/', '?', '#']) {
            &trimmed[..scheme_end + 3 + rel]
        } else {
            trimmed
        };
        return format!("{host_part}/[REDACTED]");
    }
    "[REDACTED]".to_string()
}

fn redact_non_empty_string_field(obj: &mut Map<String, Value>, key: &str) {
    if let Some(Value::String(s)) = obj.get_mut(key)
        && !s.is_empty()
    {
        *s = "[REDACTED]".to_string();
    }
}

fn redact_non_empty_string_array(obj: &mut Map<String, Value>, key: &str) {
    if let Some(Value::Array(arr)) = obj.get_mut(key) {
        for item in arr.iter_mut() {
            if let Value::String(s) = item
                && !s.is_empty()
            {
                *s = "[REDACTED]".to_string();
            }
        }
    }
}

#[inline(never)]
pub(crate) fn format_show_config_value(
    data: &crate::store::RouterStoreData,
    want_raw: bool,
) -> Value {
    let mut val = serde_json::to_value(data).unwrap_or_else(|_| json!({}));
    if want_raw {
        return val;
    }

    if let Some(sources) = val
        .get_mut("outbound_sources")
        .and_then(Value::as_array_mut)
    {
        for src_val in sources.iter_mut() {
            let Some(src_obj) = src_val.as_object_mut() else {
                continue;
            };
            if let Some(Value::Array(nodes)) = src_obj.get("cached_nodes")
                && !nodes.is_empty()
            {
                let total = nodes.len();
                let urltest_groups = nodes
                    .iter()
                    .filter(|n| {
                        n.get("protocol").and_then(Value::as_str) == Some("urltest")
                            || n.get("outbound_json")
                                .and_then(|o| o.get("type"))
                                .and_then(Value::as_str)
                                == Some("urltest")
                    })
                    .count();
                let hidden_members = nodes
                    .iter()
                    .filter(|n| {
                        n.get("raw_uri")
                            .and_then(Value::as_str)
                            .is_some_and(|u| u.starts_with("json:hidden"))
                    })
                    .count();
                let mut by_protocol: BTreeMap<String, usize> = BTreeMap::new();
                let mut sample_tags: Vec<String> = Vec::new();
                for n in nodes {
                    let proto = n
                        .get("protocol")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("unknown");
                    *by_protocol.entry(proto.to_string()).or_insert(0) += 1;
                    if sample_tags.len() < 10
                        && let Some(tag) = n
                            .get("tag")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                    {
                        sample_tags.push(tag.to_string());
                    }
                }
                src_obj.insert("cached_nodes_count".into(), json!(total));
                src_obj.insert(
                    "cached_nodes_summary".into(),
                    json!({
                        "total": total,
                        "urltest_groups": urltest_groups,
                        "hidden_members": hidden_members,
                        "by_protocol": by_protocol,
                        "sample_tags": sample_tags,
                    }),
                );
                src_obj.remove("cached_nodes");
            }

            if let Some(Value::Array(urls)) = src_obj.get_mut("subscription_urls") {
                for item in urls.iter_mut() {
                    if let Value::String(s) = item
                        && !s.is_empty()
                    {
                        *s = mask_subscription_url(s);
                    }
                }
            }
            for key in [
                "hwid",
                "amnezia_conf_text",
                "amnezia_premium_key",
                "amnezia_premium_public_key",
                "amnezia_wg_privkey",
                "amnezia_xray_uuid",
                "amnezia_device_uuid",
                "proxy_links_text",
                "outbound_json",
                "masque_private_key",
                "masque_public_key",
                "wg_private_key",
                "warp_private_key",
            ] {
                redact_non_empty_string_field(src_obj, key);
            }
            for key in [
                "amnezia_configs",
                "masque_configs",
                "proxy_links",
                "outbound_jsons",
            ] {
                redact_non_empty_string_array(src_obj, key);
            }
        }
    }

    for array_key in ["servers", "inbound_servers"] {
        if let Some(servers) = val.get_mut(array_key).and_then(Value::as_array_mut) {
            for srv_val in servers.iter_mut() {
                if let Some(srv_obj) = srv_val.as_object_mut() {
                    for key in [
                        "password",
                        "private_key",
                        "tls_key",
                        "reality_short_id",
                        "reality_public_key",
                        "reality_private_key",
                        "openconnect_cookie",
                        "mtproto_secret",
                        "awg_private_key",
                        "awg_client_private_key",
                        "awg_preshared_key",
                        "awg_header_protection_key",
                        "tailscale_auth_key",
                        "inbound_json",
                    ] {
                        redact_non_empty_string_field(srv_obj, key);
                    }
                }
            }
        }
    }

    crypto_gen::redact_json_value(&val)
}

#[inline(never)]
async fn build_show_config_payload(state: &Arc<AppState>, want_raw: bool) -> String {
    let snapshot = { state.data.read().await.clone() };
    let val = format_show_config_value(&snapshot, want_raw);
    serde_json::to_string_pretty(&val).unwrap_or_else(|_| "{}".to_string())
}

#[inline(never)]
async fn build_show_config_yaml_payload(state: &Arc<AppState>, want_raw: bool) -> String {
    let snapshot = { state.data.read().await.clone() };
    let val = if want_raw {
        format_show_config_value(&snapshot, true)
    } else {
        let mut raw = format_show_config_value(&snapshot, true);
        if let Some(sources) = raw
            .get_mut("outbound_sources")
            .and_then(Value::as_array_mut)
        {
            for src_val in sources.iter_mut() {
                if let Some(src_obj) = src_val.as_object_mut()
                    && let Some(Value::Array(nodes)) = src_obj.remove("cached_nodes")
                {
                    src_obj.insert("cached_nodes_count".into(), json!(nodes.len()));
                }
            }
        }
        crypto_gen::redact_json_value_stars(&raw)
    };
    crate::yaml_codec::to_yaml_string(&val)
        .trim_end()
        .to_string()
}

/// Synchronize pure-Rust JSON sections (`config_sections.json`) into `TachyonStore` (`tachyon.json`) and reload core.
pub async fn sync_uci_to_rust_store(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> Result<(), String> {
    Box::pin(sync_uci_to_rust_store_inner(state, core, true, true)).await
}

pub async fn sync_uci_to_rust_store_with_reload(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    trigger_reload: bool,
) -> Result<(), String> {
    Box::pin(sync_uci_to_rust_store_inner(
        state,
        core,
        trigger_reload,
        true,
    ))
    .await
}

fn apply_entware_dns_from_json_sections(
    snapshot: &Map<String, Value>,
    candidate: &mut crate::store::RouterStoreData,
) {
    let Some(settings_obj) = snapshot.get("settings").and_then(Value::as_object) else {
        return;
    };
    if let Some(raw_mode) = settings_obj.get("entware_dns_mode").and_then(Value::as_str) {
        candidate.settings.entware_dns_mode = normalize_entware_dns_mode(raw_mode).to_string();
    }
    if let Some(port_val) = settings_obj.get("entware_dns_port") {
        let parsed = match port_val {
            Value::Number(n) => n.as_u64().and_then(|v| u16::try_from(v).ok()),
            Value::String(s) => s.trim().parse::<u16>().ok(),
            _ => None,
        };
        if let Some(p) = parsed.filter(|&p| p >= 1) {
            candidate.settings.entware_dns_port = p;
        }
    }
    if let Some(enabled_val) = settings_obj.get("stream_enabled") {
        let parsed = match enabled_val {
            Value::Bool(b) => Some(*b),
            Value::Number(n) => n.as_u64().map(|v| v != 0),
            Value::String(s) => Some(matches!(
                s.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )),
            _ => None,
        };
        if let Some(en) = parsed {
            candidate.settings.stream_enabled = en;
        }
    }
    if let Some(port_val) = settings_obj.get("stream_port") {
        let parsed = match port_val {
            Value::Number(n) => n.as_u64().and_then(|v| u16::try_from(v).ok()),
            Value::String(s) => s.trim().parse::<u16>().ok(),
            _ => None,
        };
        if let Some(p) = parsed.filter(|&p| p >= 1) {
            candidate.settings.stream_port = p;
        }
    }
}

async fn sync_uci_to_rust_store_inner(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    trigger_reload: bool,
    log_on_err: bool,
) -> Result<(), String> {
    Box::pin(async move {
        let snapshot = get_json_sections_snapshot();
        let (current_val, mut candidate) = {
            let d = state.data.read().await;
            (serde_json::to_value(&*d).ok(), d.clone())
        };
        let prev_active_tags: std::collections::HashMap<String, String> = candidate
            .sections
            .iter()
            .map(|s| (s.id.clone(), s.active_selected_tag.trim().to_string()))
            .collect();
        #[cfg(feature = "tg-bot")]
        let old_telegram = candidate.telegram.clone();
        let prev_launcher = (
            candidate.settings.listen_port,
            candidate.settings.web_base_path.clone(),
            candidate.settings.luci_launcher_url.clone(),
            candidate.settings.luci_launcher_auto_open,
        );
        let prev_update_channel =
            crate::updater::normalize_update_channel(&candidate.settings.component_update_channel);
        let prev_subs: std::collections::HashMap<String, crate::store::OutboundSource> = candidate
            .outbound_sources
            .iter()
            .filter(|s| s.source_type == "subscription")
            .map(|s| (s.id.clone(), s.clone()))
            .collect();
        let imported = candidate.import_from_json_sections(&snapshot);
        apply_entware_dns_from_json_sections(&snapshot, &mut candidate);
        drop(snapshot);
        crate::keenetic_policy::apply_cached(&mut candidate, &state.path);
        if imported > 0 {
            let changed_sub_ids = collect_changed_subscription_ids(&prev_subs, &candidate);
            let unchanged = current_val
                .as_ref()
                .zip(serde_json::to_value(&candidate).ok())
                .is_some_and(|(cur, next)| cur == &next);
            drop(current_val);
            if unchanged {
                if trigger_reload
                    && PENDING_CORE_RELOAD.swap(false, std::sync::atomic::Ordering::AcqRel)
                    && !core.is_manually_stopped()
                {
                    let mut extra = drain_pending_sub_refresh_ids();
                    extra.extend(changed_sub_ids);
                    let refresh_sub_ids = collect_subscription_refresh_ids(&candidate, extra);
                    let core_clone = Arc::clone(core);
                    tokio::spawn(async move {
                        if !core_clone.is_manually_stopped()
                            && let Err(e) = core_clone.apply_or_reload().await
                        {
                            eprintln!("[tachyon] apply_or_reload after uci sync failed: {e:#}");
                        }
                        if !refresh_sub_ids.is_empty() && !core_clone.is_manually_stopped() {
                            for sid in refresh_sub_ids {
                                let _ = core_clone.refresh_subscription_source(&sid).await;
                            }
                        }
                    });
                }
                return Ok(());
            }
            #[cfg(feature = "tg-bot")]
            let tg_changed = {
                let changed = candidate.telegram != old_telegram;
                drop(old_telegram);
                changed
            };
            #[cfg(not(feature = "tg-bot"))]
            let tg_changed = false;
            if let Err(e) = transaction::commit_transaction(state, candidate.clone()).await {
                let msg = format!("{e:#}");
                if log_on_err {
                    eprintln!("[tachyon] sync_uci_to_rust_store failed: {msg}");
                    let mut live = state.live.write().await;
                    live.push_event(
                        "error",
                        "uci",
                        &format!("Ошибка синхронизации конфигурации: {msg}"),
                    );
                }
                return Err(msg);
            }
            let mut updated_active_tags: Vec<(&str, &str)> = Vec::new();
            for sec in &candidate.sections {
                let next_sel = sec.active_selected_tag.trim();
                let prev_sel = prev_active_tags
                    .get(&sec.id)
                    .map(String::as_str)
                    .unwrap_or("");
                if next_sel != prev_sel {
                    #[cfg(feature = "monitoring-full")]
                    {
                        let _ = crate::temp_overrides::cancel_override_for_state(state, &sec.id);
                    }
                    if !next_sel.is_empty() {
                        CoreManager::save_selector_choice(&format!("sel-{}", sec.id), next_sel);
                        updated_active_tags.push((sec.id.as_str(), next_sel));
                    }
                }
            }
            if !updated_active_tags.is_empty()
                && let Ok(mut store) = json_sections_store().write()
            {
                let mut dirty = false;
                for (sec_id, next_sel) in updated_active_tags {
                    if let Some(sec_obj) = store.get_mut(sec_id).and_then(Value::as_object_mut) {
                        let already_matches = sec_obj
                            .get("active_selected_tag")
                            .and_then(Value::as_str)
                            .is_some_and(|cur| cur.trim() == next_sel);
                        let has_alias = sec_obj.contains_key("selected_node_tag");
                        if !already_matches || has_alias {
                            sec_obj.insert("active_selected_tag".to_string(), json!(next_sel));
                            sec_obj.remove("selected_node_tag");
                            dirty = true;
                        }
                    }
                }
                if dirty {
                    persist_json_sections(&store);
                }
            }
            #[cfg(feature = "warp-auto")]
            crate::warp_auto::prune_orphan_state_files(state, &candidate);
            sync_section_cache(&candidate);
            let next_update_channel = crate::updater::normalize_update_channel(
                &candidate.settings.component_update_channel,
            );
            if next_update_channel != prev_update_channel {
                crate::updater::invalidate_all_update_caches();
            }
            let next_launcher = (
                candidate.settings.listen_port,
                candidate.settings.web_base_path.clone(),
                candidate.settings.luci_launcher_url.clone(),
                candidate.settings.luci_launcher_auto_open,
            );
            if next_launcher != prev_launcher && !crate::platform::is_entware() {
                sync_router_luci_launcher(
                    next_launcher.0,
                    &next_launcher.1,
                    &next_launcher.2,
                    next_launcher.3,
                )
                .await;
            }
            #[cfg(feature = "tg-bot")]
            if tg_changed {
                crate::tg_bot::set_runtime_override(None);
                crate::tg_bot::notify_bot_wakeup();
            }
            #[cfg(not(feature = "tg-bot"))]
            let _ = tg_changed;
            if trigger_reload {
                PENDING_CORE_RELOAD.store(false, std::sync::atomic::Ordering::Release);
                let mut extra = drain_pending_sub_refresh_ids();
                extra.extend(changed_sub_ids);
                let refresh_sub_ids = collect_subscription_refresh_ids(&candidate, extra);
                if !core.is_manually_stopped() {
                    let core_clone = Arc::clone(core);
                    tokio::spawn(async move {
                        if !core_clone.is_manually_stopped()
                            && let Err(e) = core_clone.apply_or_reload().await
                        {
                            eprintln!("[tachyon] apply_or_reload after uci sync failed: {e:#}");
                        }
                        if !refresh_sub_ids.is_empty() && !core_clone.is_manually_stopped() {
                            for sid in refresh_sub_ids {
                                let _ = core_clone.refresh_subscription_source(&sid).await;
                            }
                        }
                    });
                }
            } else {
                queue_pending_sub_refresh_ids(&changed_sub_ids);
                PENDING_CORE_RELOAD.store(true, std::sync::atomic::Ordering::Release);
            }
        }
        Ok(())
    })
    .await
}

#[cfg(feature = "fuzzer")]
fn apply_desync_strategy_to_store(
    store: &mut Map<String, Value>,
    target_rule: &str,
    args_str: &str,
) -> Result<String, String> {
    let trimmed = target_rule.trim();
    let lower = trimmed.to_ascii_lowercase();
    if trimmed.is_empty() || matches!(lower.as_str(), "global" | "default" | "custom") {
        return Err(
            "Укажите конкретную существующую секцию или источник (global/default/custom запрещены)"
                .to_string(),
        );
    }

    let Some(sec_snapshot) = store.get(trimmed).and_then(Value::as_object).cloned() else {
        return Err(format!(
            "Целевая секция или источник '{trimmed}' не найдена"
        ));
    };

    let is_global = sec_snapshot
        .get("match_all")
        .and_then(Value::as_str)
        .is_some_and(|v| v == "1")
        || sec_snapshot
            .get("is_global")
            .and_then(Value::as_str)
            .is_some_and(|v| v == "1");
    if is_global {
        return Err("Нельзя применять стратегию к глобальной секции match-all".to_string());
    }

    let sec_type = sec_snapshot
        .get(".type")
        .and_then(Value::as_str)
        .unwrap_or("");

    if sec_type == "outbound_source" {
        let cur_source_type = sec_snapshot
            .get("source_type")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !cur_source_type.is_empty() && cur_source_type != "desync" {
            return Err(format!(
                "Источник '{trimmed}' имеет тип '{cur_source_type}', несовместимый с desync"
            ));
        }
        if let Some(sec_obj) = store.get_mut(trimmed).and_then(Value::as_object_mut) {
            sec_obj.insert("source_type".into(), json!("desync"));
            sec_obj.insert("enabled".into(), json!("1"));
            crate::fuzzer::apply_desync_args_to_section_map(sec_obj, args_str);
        }
        let sec_keys: Vec<String> = store.keys().cloned().collect();
        for k in sec_keys {
            let Some(obj) = store.get_mut(&k).and_then(Value::as_object_mut) else {
                continue;
            };
            if obj.get(".type").and_then(Value::as_str) != Some("section") {
                continue;
            }
            let refs = extract_string_list(obj.get("outbound_source_refs"));
            if refs.iter().any(|r| r == trimmed) {
                crate::fuzzer::apply_desync_args_to_section_map(obj, args_str);
            }
        }
        return Ok(trimmed.to_string());
    }

    let cur_action = sec_snapshot
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("");
    if cur_action == "connection" {
        let refs = extract_string_list(sec_snapshot.get("outbound_source_refs"));
        let mut matched_sources = Vec::new();
        for r in &refs {
            if let Some(src_obj) = store.get(r).and_then(Value::as_object)
                && src_obj.get("source_type").and_then(Value::as_str) == Some("desync")
            {
                matched_sources.push(r.clone());
            }
        }
        if matched_sources.is_empty() {
            return Err(format!(
                "Секция '{trimmed}' не содержит подключённого источника десинхронизации (desync)"
            ));
        }
        for src_id in matched_sources {
            if let Some(src_obj) = store.get_mut(&src_id).and_then(Value::as_object_mut) {
                crate::fuzzer::apply_desync_args_to_section_map(src_obj, args_str);
            }
        }
        if let Some(sec_obj) = store.get_mut(trimmed).and_then(Value::as_object_mut) {
            crate::fuzzer::apply_desync_args_to_section_map(sec_obj, args_str);
        }
        return Ok(trimmed.to_string());
    }

    if cur_action == "desync" || cur_action.is_empty() {
        if let Some(sec_obj) = store.get_mut(trimmed).and_then(Value::as_object_mut) {
            sec_obj.insert("action".into(), json!("desync"));
            crate::fuzzer::apply_desync_args_to_section_map(sec_obj, args_str);
        }
        return Ok(trimmed.to_string());
    }

    Err(format!(
        "Секция '{trimmed}' использует действие '{cur_action}', несовместимое с desync"
    ))
}

#[cfg(feature = "fuzzer")]
fn sanitize_device_section_slug(raw: &str) -> String {
    let mut out = String::new();
    let mut last_us = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_us = false;
        } else if !last_us && !out.is_empty() {
            out.push('_');
            last_us = true;
        }
        if out.len() >= 28 {
            break;
        }
    }
    out.trim_matches('_').to_string()
}

#[cfg(feature = "fuzzer")]
fn apply_device_desync_strategy_to_store(
    store: &mut Map<String, Value>,
    payload: &Value,
) -> Result<(String, String), String> {
    let args_str = payload
        .get("args")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("preset=auto");
    let device_label = payload
        .get("device_label")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let raw_profile = crate::fuzzer::normalize_device_profile(
        payload
            .get("device_profile")
            .and_then(Value::as_str)
            .unwrap_or("auto"),
    );
    let profile = if raw_profile == "auto" && !device_label.is_empty() {
        crate::fuzzer::infer_device_profile_from_hint(device_label, "", "")
    } else {
        raw_profile
    };
    let target = payload
        .get("target")
        .and_then(Value::as_str)
        .unwrap_or("youtube_suite")
        .trim();
    let base_section_id = payload
        .get("base_section_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();

    let source_ips = extract_string_list(payload.get("source_ips"));
    let source_macs = extract_string_list(payload.get("source_macs"));
    if source_ips.is_empty() && source_macs.is_empty() {
        return Err(
            "Выберите хотя бы одно устройство (IP или MAC) для привязки стратегии".to_string(),
        );
    }

    let seed = if !device_label.is_empty() {
        format!("{profile}_{device_label}")
    } else if let Some(mac) = source_macs.first() {
        format!("{profile}_{mac}")
    } else if let Some(ip) = source_ips.first() {
        format!("{profile}_{ip}")
    } else {
        profile.to_string()
    };
    let slug = sanitize_device_section_slug(&seed);
    let sec_id = if slug.is_empty() {
        format!("desync_dev_{profile}")
    } else {
        format!("desync_dev_{slug}")
    };

    let target_human = if target.contains("youtube") {
        "YouTube"
    } else {
        "Desync"
    };
    let dev_human = if !device_label.is_empty() {
        device_label.to_string()
    } else {
        profile.to_string()
    };
    let label = format!("{target_human} ({dev_human})");

    let mut sec_obj = store
        .get(&sec_id)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    sec_obj.insert(".type".into(), json!("section"));
    sec_obj.insert(".name".into(), json!(sec_id));
    sec_obj.insert("enabled".into(), json!("1"));
    sec_obj.insert("action".into(), json!("desync"));
    sec_obj.insert("connection_type".into(), json!("desync"));
    sec_obj.insert("label".into(), json!(label));
    sec_obj.insert("match_all".into(), json!("0"));
    if !source_ips.is_empty() {
        sec_obj.insert("source_ip_cidr".into(), json!(source_ips));
    } else {
        sec_obj.remove("source_ip_cidr");
    }
    if !source_macs.is_empty() {
        sec_obj.insert("source_macs".into(), json!(source_macs));
    } else {
        sec_obj.remove("source_macs");
    }

    let target_keys = [
        "community_lists",
        "domains",
        "user_domains",
        "rule_set",
        "geosite_codes",
        "ports",
    ];
    if !base_section_id.is_empty()
        && let Some(base_obj) = store.get(base_section_id).and_then(Value::as_object)
    {
        for key in target_keys {
            if !sec_obj.contains_key(key)
                && let Some(v) = base_obj.get(key)
            {
                sec_obj.insert(key.into(), v.clone());
            }
        }
    }
    let has_any_domain_target = target_keys
        .iter()
        .any(|k| !extract_string_list(sec_obj.get(*k)).is_empty());
    if !has_any_domain_target && target.to_ascii_lowercase().contains("youtube") {
        sec_obj.insert("community_lists".into(), json!(["youtube"]));
    }

    crate::fuzzer::apply_desync_args_to_section_map(&mut sec_obj, args_str);
    if matches!(profile, "smart_tv" | "console") {
        sec_obj.insert("desync_block_quic".into(), json!("1"));
    }

    store.insert(sec_id.clone(), Value::Object(sec_obj));
    Ok((sec_id, label))
}

#[cfg(feature = "fuzzer")]
fn extract_string_list(val: Option<&Value>) -> Vec<String> {
    match val {
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(|v| v.as_str().map(str::trim))
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect(),
        Some(Value::String(s)) => s.split_whitespace().map(String::from).collect(),
        _ => Vec::new(),
    }
}

fn resolve_dns_bench_target(srv_val: &str, proto: &str) -> String {
    let trimmed = srv_val.trim();
    let lower = trimmed.to_ascii_lowercase();
    let stripped = trimmed.split_once("://").map_or(trimmed, |(_, rest)| rest);
    let authority_with_userinfo = stripped.split(['/', '?', '#']).next().unwrap_or(stripped);
    let host_port = authority_with_userinfo
        .rsplit_once('@')
        .map_or(authority_with_userinfo, |(_, hp)| hp);
    let default_port = if proto == "doh"
        || lower.starts_with("https://")
        || lower.starts_with("h3://")
        || lower.starts_with("tdns://")
        || lower.starts_with("doh://")
        || stripped.contains('/')
    {
        443
    } else if proto == "dot"
        || proto == "doq"
        || lower.starts_with("tls://")
        || lower.starts_with("dot://")
        || lower.starts_with("quic://")
        || lower.starts_with("doq://")
    {
        853
    } else {
        53
    };
    let host = crate::config_gen::extract_host_only(host_port);
    let port = crate::config_gen::extract_host_port(host_port, default_port);
    let uri_host = crate::config_gen::format_uri_host_only(&host);
    format!("{uri_host}:{port}")
}

fn build_dns_bench_stats_json(vals: &mut [f64], total_doms: usize) -> Value {
    vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let ok_cnt = vals.len();
    if ok_cnt == 0 {
        return json!({
            "success": 0,
            "total": total_doms,
            "status": "unreachable",
            "min": null,
            "median": null,
            "avg": null,
            "max": null
        });
    }
    let min_v = vals[0];
    let max_v = vals[ok_cnt - 1];
    let sum_v: f64 = vals.iter().sum();
    let avg_v = ((sum_v / ok_cnt as f64) * 100.0).round() / 100.0;
    let median_v = if ok_cnt % 2 == 1 {
        vals[ok_cnt / 2]
    } else {
        (((vals[ok_cnt / 2 - 1] + vals[ok_cnt / 2]) / 2.0) * 100.0).round() / 100.0
    };
    let srv_status = if ok_cnt < total_doms {
        "degraded"
    } else {
        "healthy"
    };
    json!({
        "success": ok_cnt,
        "total": total_doms,
        "status": srv_status,
        "min": min_v,
        "median": median_v,
        "avg": avg_v,
        "max": max_v
    })
}

async fn resolve_dns_bench_socket_addr(
    target: &str,
    bootstrap_ips: &[std::net::IpAddr],
) -> Option<std::net::SocketAddr> {
    if let Ok(sock) = target.parse::<std::net::SocketAddr>() {
        return Some(sock);
    }
    let (raw_host, port_str) = target.rsplit_once(':')?;
    let port = port_str.parse::<u16>().ok()?;
    let host = raw_host.trim_matches(|c| c == '[' || c == ']');
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return Some(std::net::SocketAddr::new(ip, port));
    }
    for ns in bootstrap_ips {
        #[cfg(feature = "fuzzer")]
        let queried = crate::fuzzer::query_dns_a_udp(*ns, host).await;
        #[cfg(not(feature = "fuzzer"))]
        let queried: Option<std::net::IpAddr> = {
            let _ = ns;
            None
        };
        if let Some(ip) = queried {
            if let std::net::IpAddr::V4(v4) = ip
                && (v4.is_loopback() || (v4.octets()[0] == 198 && (v4.octets()[1] & 0xfe) == 18))
            {
                continue;
            }
            return Some(std::net::SocketAddr::new(ip, port));
        }
    }
    #[cfg(not(feature = "fuzzer"))]
    if let Ok(iter) = tokio::net::lookup_host((host, port)).await {
        for sock in iter {
            let ip = sock.ip();
            if let std::net::IpAddr::V4(v4) = ip
                && (v4.is_loopback() || (v4.octets()[0] == 198 && (v4.octets()[1] & 0xfe) == 18))
            {
                continue;
            }
            return Some(sock);
        }
    }
    None
}

fn resolve_outbound_tag_with_telemetry_fallback(
    requested: &str,
    candidates: &[String],
) -> Option<String> {
    let req = requested.trim();
    if req.is_empty() {
        return None;
    }
    if let Some(exact) = candidates.iter().find(|c| c.as_str() == req) {
        return Some(exact.clone());
    }
    if let Some(ci) = candidates.iter().find(|c| c.eq_ignore_ascii_case(req)) {
        return Some(ci.clone());
    }
    let req_stripped = crate::config_gen::strip_dynamic_server_telemetry(req);
    if !req_stripped.is_empty() {
        if let Some(m) = candidates
            .iter()
            .find(|c| crate::config_gen::strip_dynamic_server_telemetry(c) == req_stripped)
        {
            return Some(m.clone());
        }
        if let Some(m) = candidates.iter().find(|c| {
            crate::config_gen::strip_dynamic_server_telemetry(c).eq_ignore_ascii_case(&req_stripped)
        }) {
            return Some(m.clone());
        }
    }
    None
}

fn is_probeable_leaf_proxy(tag: &str, entry: &Value) -> bool {
    let t = tag.trim();
    if t.is_empty()
        || matches!(
            t,
            "direct" | "DIRECT" | "block" | "BLOCK" | "reject" | "REJECT" | "dns-out" | "GLOBAL"
        )
        || t.starts_with("desync-")
        || t.starts_with("srv-")
    {
        return false;
    }
    if entry
        .get("all")
        .and_then(Value::as_array)
        .is_some_and(|a| !a.is_empty())
    {
        return false;
    }
    let ty = entry
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    !matches!(
        ty.as_str(),
        "selector"
            | "urltest"
            | "fallback"
            | "loadbalance"
            | "direct"
            | "block"
            | "reject"
            | "dns"
            | "desync"
    )
}

fn collect_probe_outbound_url_targets(
    store: &crate::store::RouterStoreData,
    proxies_map: &Map<String, Value>,
    group_id: &str,
) -> Vec<String> {
    let mut leaf_pool: Vec<String> = proxies_map
        .iter()
        .filter(|&(k, v)| is_probeable_leaf_proxy(k, v))
        .map(|(k, _)| k.clone())
        .collect();
    leaf_pool.sort_unstable();

    let gid = group_id.trim();
    if gid.is_empty() || gid.eq_ignore_ascii_case("all") {
        return leaf_pool;
    }

    let prepared = config_gen::PreparedSources::build(store);
    let mut matched = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let push_tag = |raw_tag: &str,
                    matched: &mut Vec<String>,
                    seen: &mut std::collections::HashSet<String>| {
        if let Some(live_tag) = resolve_outbound_tag_with_telemetry_fallback(raw_tag, &leaf_pool) {
            if seen.insert(live_tag.clone()) {
                matched.push(live_tag);
            }
            return;
        }
        for member in collect_clash_leaf_members(proxies_map, raw_tag) {
            if leaf_pool.iter().any(|p| p == &member) && seen.insert(member.clone()) {
                matched.push(member);
            }
        }
    };

    if let Some(src_id) = gid.strip_prefix("src:") {
        if let Some(pairs) = prepared.all_built.get(src_id) {
            for (tag, _, _) in pairs {
                push_tag(tag, &mut matched, &mut seen);
            }
        }
    } else if let Some(bal_id) = gid.strip_prefix("bal:") {
        let exact_bal = format!("bal-{bal_id}");
        let suffix_bal = format!("-{bal_id}");
        let mut keys: Vec<&String> = proxies_map
            .keys()
            .filter(|k| {
                k.as_str() == bal_id
                    || k.as_str() == exact_bal
                    || (k.starts_with("bal-") && k.ends_with(&suffix_bal))
            })
            .collect();
        keys.sort_unstable();
        for k in keys {
            push_tag(k, &mut matched, &mut seen);
        }
        if matched.is_empty()
            && let Some(bal) = store.balancers.iter().find(|b| b.id == bal_id)
        {
            for grp_id in &bal.outbound_group_levels {
                if let Some(member_tags) = prepared.raw_group_tag_map.get(grp_id) {
                    for raw_tag in member_tags {
                        push_tag(raw_tag, &mut matched, &mut seen);
                    }
                }
            }
            for raw_tag in &bal.balancer_pool {
                push_tag(raw_tag, &mut matched, &mut seen);
            }
        }
    } else if let Some(member_tags) = prepared.raw_group_tag_map.get(gid) {
        for raw_tag in member_tags {
            push_tag(raw_tag, &mut matched, &mut seen);
        }
    }

    if matched.is_empty() {
        for m in collect_clash_leaf_members(proxies_map, gid) {
            if leaf_pool.iter().any(|p| p == &m) && seen.insert(m.clone()) {
                matched.push(m);
            }
        }
    }
    matched
}

pub(crate) async fn probe_outbound_url_single(
    core: &Arc<CoreManager>,
    tag: &str,
    url: &str,
    timeout_ms: u64,
) -> Value {
    let eff_timeout = timeout_ms.clamp(1000, 10_000);
    let encoded_url = url_encode_component(url);
    let mut effective_tag = tag.to_string();
    let mut latency_ms: Option<u64> = None;
    let mut last_err = String::new();
    let direct_path = format!(
        "/proxies/{}/delay?url={encoded_url}&timeout={eff_timeout}",
        url_encode_component(tag)
    );
    match core.clash_request("GET", &direct_path, None).await {
        Ok(val) => {
            latency_ms = val.get("delay").and_then(Value::as_u64);
        }
        Err(e) => {
            last_err = format!("{e:#}");
            if let Ok(proxies_val) = core.clash_request("GET", "/proxies", None).await
                && let Some(proxies_map) = proxies_val.get("proxies").and_then(Value::as_object)
            {
                let candidates: Vec<String> = proxies_map.keys().cloned().collect();
                if let Some(matched) =
                    resolve_outbound_tag_with_telemetry_fallback(tag, &candidates)
                {
                    let retry_path = format!(
                        "/proxies/{}/delay?url={encoded_url}&timeout={eff_timeout}",
                        url_encode_component(&matched)
                    );
                    effective_tag = matched;
                    match core.clash_request("GET", &retry_path, None).await {
                        Ok(val) => {
                            latency_ms = val.get("delay").and_then(Value::as_u64);
                            last_err.clear();
                        }
                        Err(e2) => last_err = format!("{e2:#}"),
                    }
                }
            }
        }
    }
    if let Some(ms) = latency_ms
        && ms > 0
    {
        json!({
            "success": true,
            "status": "ok",
            "tag": effective_tag,
            "requested_tag": tag,
            "target_url": url,
            "http_code": 204,
            "latency_ms": ms
        })
    } else {
        json!({
            "success": false,
            "status": "failed",
            "tag": effective_tag,
            "requested_tag": tag,
            "target_url": url,
            "http_code": 0,
            "latency_ms": 0,
            "error": if last_err.is_empty() { "timeout".to_string() } else { last_err }
        })
    }
}

pub(crate) async fn handle_probe_outbound_url_batch(
    store: &crate::store::RouterStoreData,
    core: &Arc<CoreManager>,
    target_url: &str,
    group_id: &str,
    timeout_ms: u64,
) -> Value {
    let Ok(proxies_val) = core.clash_request("GET", "/proxies", None).await else {
        return json!({
            "success": false,
            "error": "tachyon-core Clash API is unreachable"
        });
    };
    let Some(proxies_map) = proxies_val.get("proxies").and_then(Value::as_object) else {
        return json!({
            "success": false,
            "error": "invalid /proxies response"
        });
    };

    let targets = collect_probe_outbound_url_targets(store, proxies_map, group_id);
    let meta = read_pure_rust_outbound_metadata(store, "all");
    let names_map = meta.get("names").and_then(Value::as_object);
    let countries_map = meta.get("countries").and_then(Value::as_object);
    let prefixes_map = meta.get("prefixes").and_then(Value::as_object);
    let sources_map = meta.get("source_names").and_then(Value::as_object);

    let mut delays: std::collections::HashMap<String, Option<u64>> =
        std::collections::HashMap::new();
    let eff_timeout = timeout_ms.clamp(1000, 10_000);
    let encoded_url = url_encode_component(target_url);

    for chunk in targets.chunks(24) {
        let body = json!({
            "names": chunk,
            "url": target_url,
            "timeout": eff_timeout,
        })
        .to_string();
        if let Ok(batch_resp) = core
            .clash_request("POST", "/tachyon/delay-batch", Some(&body))
            .await
            && let Some(res_map) = batch_resp.get("results").and_then(Value::as_object)
        {
            for tag in chunk {
                let ms = res_map
                    .get(tag)
                    .and_then(|v| v.get("delay"))
                    .and_then(Value::as_u64)
                    .filter(|&d| d > 0);
                delays.insert(tag.clone(), ms);
            }
            continue;
        }
        // Fallback for cores without /tachyon/delay-batch
        let mut set = tokio::task::JoinSet::new();
        for tag in chunk {
            let core_c = Arc::clone(core);
            let tag_c = tag.clone();
            let path = format!(
                "/proxies/{}/delay?url={encoded_url}&timeout={eff_timeout}",
                url_encode_component(tag)
            );
            set.spawn(async move {
                let ms = core_c
                    .clash_request("GET", &path, None)
                    .await
                    .ok()
                    .and_then(|v| v.get("delay").and_then(Value::as_u64))
                    .filter(|&d| d > 0);
                (tag_c, ms)
            });
        }
        while let Some(Ok((tag_c, ms))) = set.join_next().await {
            delays.insert(tag_c, ms);
        }
    }

    let mut rows: Vec<(bool, u64, String, Value)> = Vec::with_capacity(targets.len());
    let mut reachable_count = 0usize;
    for tag in &targets {
        let delay_opt = delays.get(tag).copied().flatten();
        let reachable = delay_opt.is_some();
        if reachable {
            reachable_count += 1;
        }
        let delay_ms = delay_opt.unwrap_or(0);
        let display_name = names_map
            .and_then(|m| m.get(tag))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(tag.as_str());
        let country = countries_map
            .and_then(|m| m.get(tag))
            .and_then(Value::as_str)
            .unwrap_or("");
        let prefix = prefixes_map
            .and_then(|m| m.get(tag))
            .and_then(Value::as_str)
            .unwrap_or("");
        let source = sources_map
            .and_then(|m| m.get(tag))
            .and_then(Value::as_str)
            .unwrap_or("");
        rows.push((
            reachable,
            delay_ms,
            display_name.to_string(),
            json!({
                "tag": tag,
                "name": display_name,
                "country": country,
                "prefix": prefix,
                "source": source,
                "reachable": reachable,
                "delay_ms": delay_ms,
            }),
        ));
    }
    rows.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    let results: Vec<Value> = rows.into_iter().map(|r| r.3).collect();

    json!({
        "success": true,
        "status": "ok",
        "url": target_url,
        "group": if group_id.is_empty() { "all" } else { group_id },
        "reachable_count": reachable_count,
        "total_count": results.len(),
        "results": results,
    })
}

pub fn sync_from_store_to_json_and_cache(store: &crate::store::RouterStoreData) {
    let existing = Value::Object(get_json_sections_snapshot());
    if let Value::Object(new_map) =
        crate::store::sync_store_to_json_sections(store, Some(&existing))
    {
        set_json_sections_snapshot(new_map);
    }
    sync_section_cache(store);
}

pub(crate) async fn dns_speed_test_start(req: &Value) -> Value {
    let now = crate::store::unix_now_secs();
    let state_path = crate::store::runtime_state_dir().join("dns-speed-test.json");
    let protocol = req
        .get("protocol")
        .and_then(Value::as_str)
        .unwrap_or("udp")
        .to_string();
    let mut domains: Vec<String> = req
        .get("domains")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    if domains.is_empty() {
        domains = vec![
            "google.com".to_string(),
            "youtube.com".to_string(),
            "cloudflare.com".to_string(),
        ];
    }
    let mut server_entries: Vec<(String, String)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    if let Some(arr) = req.get("servers").and_then(Value::as_array) {
        for item in arr.iter().filter_map(Value::as_str) {
            let s = item.trim().to_string();
            if !s.is_empty() && seen.insert(s.clone()) {
                server_entries.push((s, protocol.clone()));
            }
        }
    }
    if let Some(arr) = req.get("udp_servers").and_then(Value::as_array) {
        for item in arr.iter().filter_map(Value::as_str) {
            let s = item.trim().to_string();
            if !s.is_empty() && seen.insert(s.clone()) {
                server_entries.push((s, "udp".to_string()));
            }
        }
    }
    if server_entries.is_empty() {
        return json!({
            "success": false,
            "error": "Choose between 1 and 24 DNS servers."
        });
    }
    let mut bootstrap_ips: Vec<std::net::IpAddr> = Vec::new();
    for (srv, proto) in &server_entries {
        if proto == "udp"
            && let Some(ip_str) = srv.trim().split(':').next()
            && let Ok(ip) = ip_str
                .trim_matches(|c| c == '[' || c == ']')
                .parse::<std::net::IpAddr>()
            && !bootstrap_ips.contains(&ip)
        {
            bootstrap_ips.push(ip);
        }
    }
    for fallback in ["77.88.8.8", "1.1.1.1", "8.8.8.8"] {
        if let Ok(ip) = fallback.parse::<std::net::IpAddr>()
            && !bootstrap_ips.contains(&ip)
        {
            bootstrap_ips.push(ip);
        }
    }
    let mut join_set = tokio::task::JoinSet::new();
    for (srv_idx, (srv_val, proto)) in server_entries.iter().cloned().enumerate() {
        let doms = domains.clone();
        let boot_ips = bootstrap_ips.clone();
        join_set.spawn(async move {
            let lower_srv = srv_val.trim().to_ascii_lowercase();
            let use_udp = proto == "udp"
                && !lower_srv.starts_with("tdns://")
                && !lower_srv.starts_with("https://")
                && !lower_srv.starts_with("http://")
                && !lower_srv.starts_with("tls://")
                && !lower_srv.starts_with("dot://")
                && !lower_srv.starts_with("quic://")
                && !lower_srv.starts_with("doq://")
                && !lower_srv.starts_with("h3://")
                && !lower_srv.starts_with("doh://");
            let target = resolve_dns_bench_target(&srv_val, &proto);
            let resolved_sock = if !use_udp {
                resolve_dns_bench_socket_addr(&target, &boot_ips).await
            } else {
                None
            };
            let mut samples = Vec::with_capacity(doms.len());
            let mut vals = Vec::with_capacity(doms.len());
            for dom in &doms {
                let res: Result<f64, Value> = if use_udp {
                    probe_udp_dns_rtt_ms(&target, dom)
                        .await
                        .map_err(|err_msg| dns_speed_test_error_json(None, &err_msg))
                } else {
                    let t0 = std::time::Instant::now();
                    let connect_fut = async {
                        if let Some(sock) = resolved_sock {
                            crate::net_stack::connect_tcp_bypass(sock).await
                        } else {
                            crate::net_stack::connect_tcp_bypass_host(&target).await
                        }
                    };
                    match tokio::time::timeout(Duration::from_millis(1500), connect_fut).await {
                        Ok(Ok(_)) => Ok((t0.elapsed().as_secs_f64() * 1000.0).max(0.5)),
                        Ok(Err(e)) => {
                            Err(dns_speed_test_error_json(e.raw_os_error(), &e.to_string()))
                        }
                        Err(_) => Err(dns_speed_test_error_json(None, "timeout")),
                    }
                };
                match res {
                    Ok(ms) => {
                        let rounded = (ms * 100.0).round() / 100.0;
                        vals.push(rounded);
                        samples.push(json!({
                            "domain": dom,
                            "ok": true,
                            "ms": rounded,
                            "error": null
                        }));
                    }
                    Err(err_val) => {
                        samples.push(json!({
                            "domain": dom,
                            "ok": false,
                            "ms": null,
                            "error": err_val
                        }));
                    }
                }
            }
            let stats = build_dns_bench_stats_json(&mut vals, doms.len());
            (
                srv_idx,
                json!({
                    "server": srv_val,
                    "samples": samples,
                    "stats": stats
                }),
            )
        });
    }
    let mut indexed_results = Vec::with_capacity(server_entries.len());
    while let Some(Ok(item)) = join_set.join_next().await {
        indexed_results.push(item);
    }
    indexed_results.sort_by_key(|(idx, _)| *idx);
    let results: Vec<Value> = indexed_results.into_iter().map(|(_, v)| v).collect();
    let servers_list: Vec<String> = server_entries.into_iter().map(|(s, _)| s).collect();
    let job_id = format!("rust-speed-{now}");
    let state_json = json!({
        "success": true,
        "id": job_id,
        "running": false,
        "progress": 100,
        "started_at": now,
        "finished_at": crate::store::unix_now_secs(),
        "domains": domains,
        "servers": servers_list,
        "results": results,
        "error": null
    });
    if let Some(parent) = state_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = crypto_gen::write_json_if_changed(&state_path, &state_json);
    json!({
        "success": true,
        "id": job_id
    })
}

pub(crate) fn dns_speed_test_status() -> Value {
    let state_path = crate::store::runtime_state_dir().join("dns-speed-test.json");
    std::fs::read_to_string(&state_path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .unwrap_or_else(|| {
            json!({
                "success": true,
                "id": "",
                "running": false,
                "progress": 0,
                "domains": [],
                "servers": [],
                "results": [],
                "error": null
            })
        })
}

fn dns_speed_test_error_json(raw_os_error: Option<i32>, message: &str) -> Value {
    if message == "timeout" {
        return json!({
            "kind": "transport",
            "code": 28,
            "message": message
        });
    }
    if message == "invalid DNS response" {
        return json!({
            "kind": "dns",
            "code": 0,
            "message": message
        });
    }
    json!({
        "kind": "transport",
        "code": raw_os_error.unwrap_or(0),
        "message": message
    })
}

async fn probe_udp_dns_rtt_ms(target: &str, domain: &str) -> Result<f64, String> {
    let mut pkt = Vec::with_capacity(64);
    let tx_id: u16 = 0x5441;
    pkt.extend_from_slice(&tx_id.to_be_bytes());
    pkt.extend_from_slice(&0x0100u16.to_be_bytes()); // standard query, recursion desired
    pkt.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT = 1
    pkt.extend_from_slice(&[0u8; 6]); // AN/NS/AR = 0
    for label in domain.trim_end_matches('.').split('.') {
        let bytes = label.as_bytes();
        if bytes.is_empty() || bytes.len() > 63 {
            return Err("invalid domain label".to_string());
        }
        pkt.push(bytes.len() as u8);
        pkt.extend_from_slice(bytes);
    }
    pkt.push(0); // root label
    pkt.extend_from_slice(&1u16.to_be_bytes()); // QTYPE = A
    pkt.extend_from_slice(&1u16.to_be_bytes()); // QCLASS = IN

    let bind_addr = if target.starts_with('[') {
        "[::]:0"
    } else {
        "0.0.0.0:0"
    };
    let sock = tokio::net::UdpSocket::bind(bind_addr)
        .await
        .map_err(|e| e.to_string())?;
    let _ = crate::net_stack::set_bypass_fwmark(&sock);
    sock.connect(target).await.map_err(|e| e.to_string())?;
    let t0 = std::time::Instant::now();
    sock.send(&pkt).await.map_err(|e| e.to_string())?;
    let mut buf = [0u8; 512];
    let n = tokio::time::timeout(Duration::from_millis(900), sock.recv(&mut buf))
        .await
        .map_err(|_| "timeout".to_string())?
        .map_err(|e| e.to_string())?;
    if n < 12 || u16::from_be_bytes([buf[0], buf[1]]) != tx_id {
        return Err("invalid DNS response".to_string());
    }
    Ok((t0.elapsed().as_secs_f64() * 1000.0).max(0.5))
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct LeakCheckSettingsSnapshot {
    fakeip_inet4_range: String,
    fakeip_enabled: bool,
    lang: String,
    dns_type: String,
    dns_server: String,
}

impl LeakCheckSettingsSnapshot {
    fn from_store(store: &crate::store::RouterStoreData) -> Self {
        let settings = &store.settings;
        Self {
            fakeip_inet4_range: settings.fakeip_inet4_range.clone(),
            fakeip_enabled: settings.fakeip_enabled,
            lang: settings.lang.clone(),
            dns_type: settings.dns_type.clone(),
            dns_server: settings
                .dns_servers
                .first()
                .cloned()
                .unwrap_or_else(|| "1.1.1.1".to_string()),
        }
    }
}

fn first_dns_address(dns_probe: &Value) -> String {
    dns_probe
        .get("addresses")
        .and_then(Value::as_array)
        .and_then(|addresses| addresses.first())
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

#[allow(clippy::too_many_arguments)]
fn finalize_ubus_leak_check_payload(
    base_report: Value,
    settings: &LeakCheckSettingsSnapshot,
    wan_ip: &str,
    exit_ip: &str,
    exit_country: &str,
    exit_org: &str,
    resolved_first: &str,
    core_running: bool,
) -> Value {
    let mut out = match base_report {
        Value::Object(object) => object,
        _ => Map::new(),
    };
    let ip_leaked = !wan_ip.is_empty() && !exit_ip.is_empty() && wan_ip == exit_ip;
    let dns_reachable = out
        .get("dns_listener_reachable")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let fakeip_v4 = if settings.fakeip_inet4_range.trim().is_empty() {
        "198.18.0.0/15"
    } else {
        settings.fakeip_inet4_range.trim()
    };
    let ipv6_leaked = out
        .get("ipv6_leaked")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let dns_leaked = !dns_reachable
        || (settings.fakeip_enabled
            && !resolved_first.is_empty()
            && !resolved_first.starts_with("198.18.")
            && !resolved_first.starts_with("198.19."));

    let en = settings.lang.trim().eq_ignore_ascii_case("en");
    let mut warnings = Vec::new();
    if !core_running {
        warnings.push(if en {
            "tachyon-core is not running"
        } else {
            "Ядро tachyon-core не запущено"
        });
    }
    if ip_leaked {
        warnings.push(if en {
            "External IP matches the ISP WAN address"
        } else {
            "Внешний IP совпадает с WAN-адресом провайдера"
        });
    }
    if dns_leaked {
        warnings.push(if en {
            "DNS resolver is not responding through the protected path"
        } else {
            "DNS-резолвер не отвечает через защищённый контур"
        });
    }
    if ipv6_leaked {
        warnings.push(if en {
            "Potential IPv6 leak detected"
        } else {
            "Обнаружена возможная утечка IPv6"
        });
    }

    let overall = if !warnings.is_empty() {
        "warning"
    } else {
        "safe"
    };
    out.insert(
        "ip_leak".to_string(),
        json!({
            "direct_ip": wan_ip,
            "direct_country": "WAN",
            "direct_isp": "Router WAN Interface",
            "proxy_ip": exit_ip,
            "proxy_country": exit_country,
            "proxy_org": exit_org,
            "leaked": ip_leaked,
            "proxy_online": core_running && !exit_ip.is_empty(),
            "details": if exit_ip.is_empty() {
                vec![if en {
                    "Failed to determine the outbound exit IP"
                } else {
                    "Не удалось определить внешний IP выходного узла"
                }]
            } else if ip_leaked {
                vec![if en {
                    "External IP matches the WAN address"
                } else {
                    "Внешний IP совпадает с WAN-адресом"
                }]
            } else {
                vec![if en {
                    "Outbound exit IP differs from direct WAN address"
                } else {
                    "Внешний IP выходного узла отличается от прямого WAN-адреса"
                }]
            }
        }),
    );
    out.insert(
        "dns_leak".to_string(),
        json!({
            "leaked": dns_leaked,
            "fakeip_working": settings.fakeip_enabled && dns_reachable,
            "fakeip_enabled": settings.fakeip_enabled,
            "fakeip_subnet": fakeip_v4,
            "resolved_ip": resolved_first,
            "dns_through_tunnel": dns_reachable && core_running,
            "dns_servers": [{ "ip": settings.dns_server.as_str(), "type": settings.dns_type.as_str() }],
            "router_dns_servers": [{ "ip": "127.0.0.42#53", "organization": "Tachyon Core DNS" }],
            "details": [out.get("verdict").and_then(Value::as_str).unwrap_or("")]
        }),
    );
    out.insert(
        "summary".to_string(),
        json!({
            "overall": overall,
            "warnings": warnings,
            "recommendations": []
        }),
    );
    Value::Object(out)
}

async fn run_full_ubus_leak_check(state: &Arc<AppState>, core: &Arc<CoreManager>) -> Value {
    let base_report = diagnostics::run_leak_check(state, Some(core)).await;

    let (_lan_ip, wan_ip) = tokio::task::spawn_blocking(sys_info::detect_router_ips)
        .await
        .unwrap_or_default();
    let dns_probe = diagnostics::run_dns_check_with_engine(core, "www.youtube.com").await;
    let proxies_val = core.clash_request("GET", "/proxies", None).await.ok();
    let proxies_map = proxies_val
        .as_ref()
        .and_then(|value| value.get("proxies"))
        .and_then(Value::as_object);

    let (mut exit_tag, settings) = {
        let store = state.data.read().await;
        let exit_tag = resolve_clash_group_for_target(&store, proxies_map, "Main");
        let settings = LeakCheckSettingsSnapshot::from_store(&store);
        (exit_tag, settings)
    };
    let core_running = { state.live.read().await.core_running };

    if let Some(map) = proxies_map
        && let Some(now_node) = map
            .get(&exit_tag)
            .and_then(|value| value.get("now"))
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
    {
        exit_tag = now_node.to_string();
    }

    let exit_info = if core_running && !exit_tag.is_empty() {
        core.probe_node_exit_ip(&exit_tag).await
    } else {
        json!({ "ok": false })
    };
    let exit_ip = exit_info
        .get("ip")
        .or_else(|| exit_info.get("query"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let exit_country = exit_info
        .get("country")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let exit_org = exit_info
        .get("org")
        .or_else(|| exit_info.get("isp"))
        .and_then(Value::as_str)
        .unwrap_or(exit_tag.as_str())
        .to_string();
    let resolved_first = first_dns_address(&dns_probe);

    finalize_ubus_leak_check_payload(
        base_report,
        &settings,
        &wan_ip,
        &exit_ip,
        &exit_country,
        &exit_org,
        &resolved_first,
        core_running,
    )
}

fn pick_first_free_port(candidates: &[u16], busy: &[u16]) -> u16 {
    candidates
        .iter()
        .copied()
        .find(|p| !busy.contains(p))
        .unwrap_or_else(|| candidates.first().copied().unwrap_or(443))
}

fn choose_recommended_ports(busy_tcp: &[u16], busy_udp: &[u16]) -> Value {
    json!({
        "vless": pick_first_free_port(&[443, 8443, 2053, 2083, 2087, 2096, 4443], busy_tcp),
        "trojan": pick_first_free_port(&[443, 8443, 2053, 2083, 2087, 2096, 4443], busy_tcp),
        "shadowtls": pick_first_free_port(&[443, 8443, 2053, 2083, 2087, 2096, 4443], busy_tcp),
        "naive": pick_first_free_port(&[443, 8443, 9443, 4443], busy_tcp),
        "trusttunnel": pick_first_free_port(&[9443, 8443, 443, 10443], busy_tcp),
        "openconnect": pick_first_free_port(&[12443, 4443, 8443, 443], busy_tcp),
        "fptn": pick_first_free_port(&[443, 8443, 4443], busy_tcp),
        "hysteria2": pick_first_free_port(&[443, 8443, 2053, 2083, 4443], busy_udp),
        "tuic": pick_first_free_port(&[8443, 443, 4443, 2053], busy_udp),
        "awg": pick_first_free_port(&[51820, 51821, 4500, 1194, 51822], busy_udp),
        "masque": pick_first_free_port(&[11443, 8443, 4443], busy_udp),
        "wdtt": pick_first_free_port(&[46000, 46001, 46002], busy_udp),
    })
}

fn detect_busy_listen_ports() -> (Vec<u16>, Vec<u16>) {
    #[cfg(target_os = "linux")]
    {
        let mut tcp: Vec<u16> = proc_net_listen_ports("tcp")
            .into_iter()
            .filter(|(addr, _)| !addr.starts_with("127.") && addr != "::1")
            .map(|(_, port)| port)
            .collect();
        tcp.sort_unstable();
        tcp.dedup();

        let mut udp: Vec<u16> = proc_net_listen_ports("udp")
            .into_iter()
            .filter(|(addr, _)| !addr.starts_with("127.") && addr != "::1")
            .map(|(_, port)| port)
            .collect();
        udp.sort_unstable();
        udp.dedup();

        (tcp, udp)
    }
    #[cfg(not(target_os = "linux"))]
    {
        (Vec::new(), Vec::new())
    }
}
