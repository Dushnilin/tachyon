//! Autonomous Diagnostics Engine:
//! - Local Rule Doctor (17 subsystem checks) & 25 automated Quick Fixes (`apply_quick_fix`)
//! - AI Doctor v3.0 with privacy redaction, RAG knowledge base search, and LLM provider client
//! - Packet path simulator (`route_explain`) + `tachyon-core` `/tachyon/route-check` bridge
//! - Parallel Native Desync Strategy Fuzzer
//! - Parallel SNI Scanner (`scan_sni_domains`)
//! - Service Availability & Unlock Probe (`run_unlock_probe`)
//! - DNS Speed Test & Leak / FakeIP Verifier (`run_leak_check`)
//! - Router `/proc/net/nf_conntrack` session reader for Monitoring
//! - Redacted Support Bundle generator

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::process::Command;

use crate::core_mgr::CoreManager;
use crate::crypto_gen;
use crate::net_stack;
use crate::snapshots;
use crate::store::{AppState, IncidentRecord, OutboundSource, RouterStoreData, unix_now_secs};
use crate::sys_info;
use crate::transaction;
use crate::watchdog;

pub const MAX_INCIDENTS: usize = 30;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DoctorFinding {
    pub id: String,
    pub severity: String,
    pub subsystem: String,
    pub title: String,
    pub detail: String,
    pub quick_fix_id: String,
    pub quick_fix_label: String,
    #[serde(default)]
    pub root_cause: bool,
    #[serde(default)]
    pub suppressed_by: Option<String>,
    #[serde(default)]
    pub risk_tier: String,
    #[serde(default)]
    pub evidence: Value,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DoctorReport {
    pub healthy: bool,
    pub timestamp: i64,
    pub checks_total: usize,
    pub checks_passed: usize,
    pub subsystems: Vec<Value>,
    pub findings: Vec<DoctorFinding>,
    pub summary: String,
    #[serde(default)]
    pub pipeline_nodes: Vec<Value>,
    #[serde(default)]
    pub root_causes: Vec<String>,
    #[cfg(feature = "monitoring-full")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dns_path: Option<crate::dns_doctor::DnsPathReport>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VerifiedFixResult {
    pub ok: bool,
    pub fix_id: String,
    pub risk_tier: String,
    pub dry_run: bool,
    pub message: String,
    pub before_healthy: bool,
    pub after_healthy: bool,
    pub before_findings: usize,
    pub after_findings: usize,
    pub rolled_back: bool,
    pub cooldown_blocked: bool,
    pub duration_ms: u64,
    #[serde(default)]
    pub target_resolved: bool,
    #[serde(default)]
    pub cooldown_remaining_secs: i64,
    #[serde(default)]
    pub new_critical_findings: usize,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub trigger: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteExplainResult {
    pub client_ip: String,
    pub target: String,
    pub port: u16,
    pub protocol: String,
    pub matched_section_id: String,
    pub matched_section_label: String,
    pub matched_section: String,
    pub matched_condition_id: String,
    pub matched_reason: String,
    pub resolved_outbound: String,
    pub selected_outbound: String,
    pub dns_strategy: String,
    pub connection_type: String,
    pub steps: Vec<String>,
    pub trace_steps: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DnsBenchmarkEntry {
    pub server: String,
    pub protocol: String,
    pub latency_ms: u32,
    pub reachable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FuzzerStrategyResult {
    pub preset: String,
    pub label: String,
    pub success: bool,
    pub latency_ms: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SniScanEntry {
    pub domain: String,
    pub reachable: bool,
    pub latency_ms: u32,
    pub tls13: bool,
    pub recommended: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnlockProbeEntry {
    pub service: String,
    pub category: String,
    pub host: String,
    pub reachable: bool,
    pub latency_ms: u32,
}

fn is_en_lang(lang: &str) -> bool {
    lang.trim().eq_ignore_ascii_case("en")
}

pub fn evaluate_odhcpd_ipv6_dns(dhcp_conf_raw: &str, odhcpd_present: bool) -> (bool, String) {
    evaluate_odhcpd_ipv6_dns_lang(dhcp_conf_raw, odhcpd_present, false)
}

fn evaluate_odhcpd_ipv6_dns_lang(
    dhcp_conf_raw: &str,
    odhcpd_present: bool,
    en: bool,
) -> (bool, String) {
    if !odhcpd_present {
        return (
            true,
            if en {
                "odhcpd is not installed (IPv6 DNS check not required)"
            } else {
                "odhcpd не установлен (проверка IPv6 DNS не требуется)"
            }
            .to_string(),
        );
    }
    let mut in_lan = false;
    let mut dhcpv6 = String::new();
    let mut ra_dns = String::new();
    let mut dns_list: Vec<String> = Vec::new();
    let unquote = |raw: &str| -> String {
        let mut s = raw.trim();
        if s.len() >= 2
            && ((s.starts_with('\'') && s.ends_with('\''))
                || (s.starts_with('"') && s.ends_with('"')))
        {
            s = &s[1..s.len() - 1];
        }
        s.trim().to_string()
    };

    for raw_line in dhcp_conf_raw.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("config ") {
            let mut parts = rest.split_whitespace();
            let kind = parts.next().map(unquote).unwrap_or_default();
            let sec_name = parts.next().map(unquote).unwrap_or_default();
            in_lan = kind == "dhcp" && sec_name == "lan";
            continue;
        }
        if !in_lan {
            continue;
        }
        if let Some(rest) = line.strip_prefix("option ") {
            let mut parts = rest.splitn(2, char::is_whitespace);
            let key = parts.next().map(unquote).unwrap_or_default();
            let val = parts.next().map(unquote).unwrap_or_default();
            match key.as_str() {
                "dhcpv6" => dhcpv6 = val,
                "ra_dns" => ra_dns = val,
                "dns" => {
                    for tok in val.split_whitespace() {
                        if !tok.is_empty() && !dns_list.iter().any(|d| d == tok) {
                            dns_list.push(tok.to_string());
                        }
                    }
                }
                _ => {}
            }
        } else if let Some(rest) = line.strip_prefix("list ") {
            let mut parts = rest.splitn(2, char::is_whitespace);
            let key = parts.next().map(unquote).unwrap_or_default();
            let val = parts.next().map(unquote).unwrap_or_default();
            if key == "dns" && !val.is_empty() && !dns_list.iter().any(|d| d == &val) {
                dns_list.push(val);
            }
        }
    }

    if !dhcpv6.eq_ignore_ascii_case("server") {
        return (
            true,
            if en {
                "odhcpd DHCPv6 server on LAN is inactive"
            } else {
                "DHCPv6-сервер odhcpd на lan неактивен"
            }
            .to_string(),
        );
    }
    if ra_dns == "1" || !dns_list.is_empty() {
        let detail = if !dns_list.is_empty() {
            if en {
                format!("DHCPv6 DNS configured ({})", dns_list.join(", "))
            } else {
                format!("DHCPv6 DNS настроен ({})", dns_list.join(", "))
            }
        } else if en {
            "DHCPv6 RA DNS active (ra_dns=1)".to_string()
        } else {
            "DHCPv6 RA DNS активен (ra_dns=1)".to_string()
        };
        return (true, detail);
    }
    (
        false,
        if en {
            "dhcp.lan.dhcpv6='server' is enabled without ra_dns='1' or list dns"
        } else {
            "При включённом dhcp.lan.dhcpv6='server' не заданы ra_dns='1' и list dns"
        }
        .to_string(),
    )
}

pub fn quick_fix_risk_tier(fix_id: &str) -> &'static str {
    crate::remediation::risk_tier_str(fix_id)
}

pub fn is_known_quick_fix(fix_id: &str) -> bool {
    crate::remediation::is_known_fix(fix_id)
}

/// Pure causal dependency graph: suppress downstream secondary symptoms when an upstream
/// root cause (WAN offline, severe clock skew, missing/stopped core) explains them.
///
/// `dns_resolving_ok` neutralizes per-upstream DNS error counters while the local
/// resolver still answers probes (FakeIP/cache keep resolving alive): an upstream
/// that is unreachable through the tunnel is not a resolver failure by itself.
pub fn apply_causal_suppression(
    findings: &mut [DoctorFinding],
    dns_resolving_ok: bool,
) -> Vec<String> {
    for f in findings.iter_mut() {
        if f.risk_tier.is_empty() {
            f.risk_tier = quick_fix_risk_tier(&f.quick_fix_id).to_string();
        }
        f.suppressed_by = None;
        f.root_cause = false;
    }

    let has_wan_down = findings.iter().any(|f| f.id == "wan_down");
    let has_clock_skew = findings.iter().any(|f| f.id == "clock_skew");
    #[cfg(feature = "monitoring-full")]
    let has_dns_root = !has_wan_down
        && findings.iter().any(|f| {
            matches!(
                f.id.as_str(),
                "dns_bootstrap_fakeip_loop"
                    | "dns_bootstrap_unreachable"
                    | "dns_path_servfail"
                    | "dns_path_refused"
                    | "dns_path_timeout"
                    | "dns_path_truncated"
            )
        });
    let core_blocker = findings
        .iter()
        .find(|f| {
            matches!(
                f.id.as_str(),
                "core_binary_corrupt" | "core_stopped" | "core_unresponsive"
            )
        })
        .map(|f| f.id.clone());
    let has_legacy_notrack = findings
        .iter()
        .any(|f| f.id == "legacy_bypass_notrack_active");

    for f in findings.iter_mut() {
        if let Some(ref blocker) = core_blocker
            && matches!(
                f.id.as_str(),
                "config_drift" | "dns_unhealthy" | "failover_on_backup"
            )
        {
            f.suppressed_by = Some(blocker.clone());
            continue;
        }
        #[cfg(feature = "monitoring-full")]
        if let Some(ref blocker) = core_blocker
            && matches!(
                f.id.as_str(),
                "dns_bootstrap_fakeip_loop"
                    | "dns_bootstrap_unreachable"
                    | "dns_path_servfail"
                    | "dns_path_refused"
                    | "dns_path_timeout"
                    | "dns_path_truncated"
                    | "dns_path_nxdomain"
                    | "dns_path_malformed"
            )
        {
            f.suppressed_by = Some(blocker.clone());
            continue;
        }
        if let Some(ref blocker) = core_blocker
            && (f.id.starts_with("outbound_") || f.id.starts_with("anomalies_"))
        {
            f.suppressed_by = Some(blocker.clone());
            continue;
        }
        #[cfg(feature = "monitoring-full")]
        if has_wan_down
            && matches!(
                f.id.as_str(),
                "dns_bootstrap_fakeip_loop"
                    | "dns_bootstrap_unreachable"
                    | "dns_path_servfail"
                    | "dns_path_refused"
                    | "dns_path_timeout"
                    | "dns_path_truncated"
                    | "dns_path_nxdomain"
                    | "dns_path_malformed"
            )
        {
            f.suppressed_by = Some("wan_down".to_string());
            continue;
        }
        if has_wan_down
            && (f.id == "dns_unhealthy"
                || f.id == "dns_upstream_errors"
                || f.id == "failover_on_backup"
                || f.id.starts_with("outbound_")
                || f.id.starts_with("anomalies_")
                || f.id.starts_with("sub_empty_"))
        {
            f.suppressed_by = Some("wan_down".to_string());
            continue;
        }
        #[cfg(feature = "monitoring-full")]
        if core_blocker.is_none() && has_dns_root && f.id.starts_with("outbound_err_dns_fail_") {
            f.suppressed_by = Some("dns_path_root_cause".to_string());
            continue;
        }
        if has_clock_skew
            && (f.id.contains("tls_handshake_fail") || f.id.contains("reality_auth_fail"))
        {
            f.suppressed_by = Some("clock_skew".to_string());
            continue;
        }
        if has_legacy_notrack
            && (f.id == "dns_upstream_errors" || f.id.starts_with("outbound_err_"))
        {
            f.suppressed_by = Some("legacy_bypass_notrack_active".to_string());
            continue;
        }
        if dns_resolving_ok && f.id == "dns_upstream_errors" {
            f.suppressed_by = Some("dns_resolving_ok".to_string());
            continue;
        }
    }

    let mut root_causes = Vec::new();
    for f in findings.iter_mut() {
        if f.suppressed_by.is_some() {
            continue;
        }
        #[cfg(feature = "monitoring-full")]
        let is_dns_root_finding = matches!(
            f.id.as_str(),
            "dns_bootstrap_fakeip_loop"
                | "dns_bootstrap_unreachable"
                | "dns_path_servfail"
                | "dns_path_refused"
                | "dns_path_timeout"
                | "dns_path_truncated"
        );
        #[cfg(not(feature = "monitoring-full"))]
        let is_dns_root_finding = false;
        let is_primary = f.severity == "critical"
            || is_dns_root_finding
            || matches!(
                f.id.as_str(),
                "wan_down"
                    | "clock_skew"
                    | "core_binary_corrupt"
                    | "core_stopped"
                    | "core_unresponsive"
                    | "core_duplicate_process"
                    | "config_drift"
                    | "nft_missing"
                    | "routing_table_drift"
                    | "dnsmasq_cascade_broken"
                    | "legacy_bypass_notrack_active"
                    | "flow_offloading_conflict"
                    | "dns_unhealthy"
                    | "dns_upstream_errors"
                    | "low_memory"
                    | "core_memory_pressure"
                    | "fd_exhaustion"
                    | "fakeip_saturation"
            )
            || f.id.starts_with("outbound_");
        if is_primary {
            f.root_cause = true;
            root_causes.push(f.title.clone());
        }
    }
    if root_causes.is_empty()
        && let Some(first_active) = findings
            .iter_mut()
            .find(|f| f.suppressed_by.is_none() && f.severity != "info")
    {
        first_active.root_cause = true;
        root_causes.push(first_active.title.clone());
    }
    root_causes
}

fn format_anomalies_detail(anom_hosts: &[Value]) -> String {
    let mut parts = Vec::new();
    let mut all_direct = !anom_hosts.is_empty();
    let mut has_proxy = false;

    for item in anom_hosts.iter().take(5) {
        let host = item
            .get("host")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let outbound = item
            .get("last_outbound")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let err_class = item
            .get("last_err_class")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let fails = item.get("fail_count").and_then(Value::as_u64).unwrap_or(0);
        let rate = item
            .get("fail_rate_pct")
            .and_then(Value::as_u64)
            .unwrap_or(0);

        if outbound.is_empty() {
            all_direct = false;
        } else if outbound != "direct" && outbound != "direct-out" {
            all_direct = false;
            has_proxy = true;
        }

        let mut meta = Vec::new();
        if !outbound.is_empty() {
            meta.push(format!("outbound: {outbound}"));
        }
        if !err_class.is_empty() {
            meta.push(format!("ошибка: {err_class}"));
        }
        if fails > 0 {
            meta.push(format!("отказов: {fails} ({rate}%)"));
        }
        if meta.is_empty() {
            parts.push(host.to_string());
        } else {
            parts.push(format!("{host} ({})", meta.join(", ")));
        }
    }

    let extra = if anom_hosts.len() > 5 {
        format!(" и ещё {}", anom_hosts.len() - 5)
    } else {
        String::new()
    };
    let hint = if all_direct {
        " Хосты идут напрямую — проверьте правила маршрутизации (списки/секции) или IPv6."
    } else if has_proxy {
        " Проверьте состояние или транспорт выбранного узла."
    } else {
        ""
    };

    format!(
        "Отказы в 5-минутном окне: {}{}.{}",
        parts.join("; "),
        extra,
        hint
    )
}

/// Returns `true` only when a failover-capable group is actually degraded/on backup,
/// ignoring `Selector` manual choices and `URLTest` auto-selection balancers.
pub fn has_true_failover_backup(failover_val: Option<&Value>) -> bool {
    let Some(val) = failover_val else {
        return false;
    };
    if let Some(groups) = val.get("groups").and_then(Value::as_array) {
        return groups.iter().any(|g| {
            let on_backup = g.get("on_backup").and_then(Value::as_bool).unwrap_or(false);
            if !on_backup {
                return false;
            }
            let mode = g
                .get("mode")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let gtype = g
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            if mode == "selector" || gtype == "selector" {
                return false;
            }
            if matches!(mode.as_str(), "failover" | "priority" | "fallback")
                || matches!(gtype.as_str(), "failover" | "priority" | "fallback")
            {
                return true;
            }
            if mode.is_empty() && gtype != "urltest" {
                let primary_healthy = g
                    .get("primary_healthy")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                let primary_failures = g
                    .get("primary_failures")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let primary_quarantine = g
                    .get("primary_quarantine_rem_s")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                return !primary_healthy || primary_failures > 0 || primary_quarantine > 0;
            }
            false
        });
    }
    val.get("any_on_backup")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// Refresh live Core/nftables telemetry directly (used by standalone CLI/MCP processes).
pub async fn refresh_live_telemetry(state: &Arc<AppState>, core: &Arc<CoreManager>) {
    let (health_res, nft_active) = tokio::join!(
        Box::pin(core.get_core_health()),
        Box::pin(net_stack::check_nft_table_active()),
    );

    let fallback_proc = sys_info::find_running_process_by_name("tachyon-core");

    let mut live = state.live.write().await;
    live.nft_table_active = nft_active;

    match health_res {
        Ok(health) => {
            let pid_opt = health
                .pointer("/config_state/pid")
                .or_else(|| health.get("pid"))
                .and_then(Value::as_u64)
                .and_then(|v| u32::try_from(v).ok())
                .or_else(|| fallback_proc.map(|(p, _)| p))
                .or(live.core_pid);
            let uptime = health
                .get("uptime_secs")
                .and_then(Value::as_u64)
                .unwrap_or(live.core_uptime_secs);
            let rss = health
                .pointer("/memory/rss_bytes")
                .and_then(Value::as_u64)
                .unwrap_or_else(|| pid_opt.map(sys_info::process_rss_bytes).unwrap_or(0));
            let active_conns = health
                .pointer("/connections/active")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
            let version = health
                .get("version")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let edition = health
                .get("edition")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());

            live.core_running = true;
            live.core_pid = pid_opt;
            live.core_uptime_secs = uptime;
            live.core_rss_bytes = rss;
            live.active_connections = active_conns;
            if let Some(ver) = version {
                live.core_version = ver.to_string();
            }
            if let Some(ed) = edition {
                live.core_edition = ed.to_string();
            }
            if health.get("dns").is_some()
                && health
                    .pointer("/dns/errors_total")
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
                    < 5
            {
                live.dns_healthy = true;
            }
        }
        Err(_) => {
            if let Some((pid, uptime)) = fallback_proc {
                live.core_running = true;
                live.core_pid = Some(pid);
                live.core_uptime_secs = uptime;
                live.core_rss_bytes = sys_info::process_rss_bytes(pid);
            } else {
                live.core_running = false;
                live.core_pid = None;
                live.core_uptime_secs = 0;
                live.core_rss_bytes = 0;
                live.active_connections = 0;
            }
        }
    }
}

#[inline(never)]
fn build_doctor_report_boxed<'a>(
    state: &'a Arc<AppState>,
    resolved_bin_path: Option<&'a str>,
    health_val: Option<Value>,
    anomalies_val: Option<Value>,
    flight_val: Option<Value>,
    failover_val: Option<Value>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = DoctorReport> + Send + 'a>> {
    Box::pin(build_doctor_report(
        state,
        resolved_bin_path,
        health_val,
        anomalies_val,
        flight_val,
        failover_val,
    ))
}

/// Run Local Doctor without querying live Clash endpoints directly (uses stored telemetry).
pub async fn run_local_doctor(state: &Arc<AppState>) -> DoctorReport {
    build_doctor_report_boxed(state, None, None, None, None, None).await
}

/// Full causal Local Doctor querying live `tachyon-core` health, anomalies, Flight failures, and failover.
#[inline(never)]
pub async fn run_local_doctor_with_core(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> DoctorReport {
    if !state.live.read().await.core_running {
        Box::pin(refresh_live_telemetry(state, core)).await;
    }
    let core_up = state.live.read().await.core_running;
    let (health, anomalies, flight_failures, failover) = if core_up {
        let (h, a, f, fo) = tokio::join!(
            Box::pin(core.get_core_health()),
            Box::pin(core.get_core_anomalies()),
            Box::pin(core.get_core_flight_filtered(true, None, 20)),
            Box::pin(core.get_core_failover()),
        );
        (h.ok(), a.ok(), f.ok(), Some(fo))
    } else {
        (None, None, None, None)
    };
    let bin_path = core.resolve_bin_path().await;
    build_doctor_report_boxed(
        state,
        Some(bin_path.as_str()),
        health,
        anomalies,
        flight_failures,
        failover,
    )
    .await
}

/// Platform-specific environment signals evaluated by Local Doctor (pure & testable).
#[derive(Debug, Clone)]
pub struct PlatformDoctorContext {
    pub platform: crate::platform::PlatformKind,
    pub firewall_kind: crate::platform::FirewallKind,
    pub storage: crate::platform::StorageInfo,
    pub runtime_dir: PathBuf,
    pub runtime_tmpfs_ok: bool,
    pub has_iptables: bool,
    pub has_ipset: bool,
    pub has_dev_tun: bool,
}

fn bin_available_in_system(bin: &str) -> bool {
    if let Ok(path_env) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_env) {
            if dir.join(bin).is_file() {
                return true;
            }
        }
    }
    for dir in [
        "/usr/sbin",
        "/sbin",
        "/usr/bin",
        "/bin",
        "/opt/sbin",
        "/opt/bin",
    ] {
        if Path::new(dir).join(bin).is_file() {
            return true;
        }
    }
    false
}

impl PlatformDoctorContext {
    pub fn detect_live() -> Self {
        let platform = crate::platform::detect_platform();
        let firewall_kind = crate::platform::firewall_kind();
        let storage = crate::platform::detect_storage_info(&crate::platform::paths().data_dir);
        let runtime_dir = crate::store::runtime_state_dir();
        let runtime_tmpfs_ok = sys_info::is_runtime_dir_on_tmpfs(&runtime_dir);
        #[cfg(target_os = "linux")]
        let (has_iptables, has_ipset, has_dev_tun) = (
            bin_available_in_system("iptables"),
            bin_available_in_system("ipset"),
            Path::new("/dev/net/tun").exists(),
        );
        #[cfg(not(target_os = "linux"))]
        let (has_iptables, has_ipset, has_dev_tun) = (true, true, true);
        Self {
            platform,
            firewall_kind,
            storage,
            runtime_dir,
            runtime_tmpfs_ok,
            has_iptables,
            has_ipset,
            has_dev_tun,
        }
    }
}

/// Keep only fields consumed by Local Doctor and its firewall/DNS helpers.
/// Lists used solely through `is_empty()` are represented by one empty sentinel.
fn build_doctor_store_snapshot(store: &RouterStoreData) -> (RouterStoreData, usize) {
    let settings = crate::store::GlobalSettings {
        lang: store.settings.lang.clone(),
        core_bin_path: store.settings.core_bin_path.clone(),
        core_config_path: store.settings.core_config_path.clone(),
        proxy_mode: store.settings.proxy_mode.clone(),
        smart_queue: store.settings.smart_queue,
        smart_detect: store.settings.smart_detect,
        smart_detect_mode: store.settings.smart_detect_mode.clone(),
        selective_tproxy: crate::net_stack::selective_tproxy_active(store),
        routing_strategy: store.settings.routing_strategy.clone(),
        bootstrap_dns_servers: if store.settings.bootstrap_dns_servers.is_empty() {
            Vec::new()
        } else {
            vec![String::new()]
        },
        fakeip_enabled: store.settings.fakeip_enabled,
        enable_watchdog: store.settings.enable_watchdog,
        dont_touch_dhcp: store.settings.dont_touch_dhcp,
        entware_dns_mode: store.settings.entware_dns_mode.clone(),
        entware_dns_port: store.settings.entware_dns_port,
        fakeip_inet4_range: store.settings.fakeip_inet4_range.clone(),
        fakeip_inet6_range: store.settings.fakeip_inet6_range.clone(),
        dns_type: store.settings.dns_type.clone(),
        dns_strategy: store.settings.dns_strategy.clone(),
        ipv6_mode: store.settings.ipv6_mode.clone(),
        ipv6_leak_guard: store.settings.ipv6_leak_guard,
        enable_ipv6: store.settings.enable_ipv6,
        tun_interface: store.settings.tun_interface.clone(),
        ..Default::default()
    };

    let needs_fakeip_matchers = |section: &crate::store::RoutingSection| {
        section.enabled
            && section.disable_fakeip
            && !matches!(
                section.action.trim().to_ascii_lowercase().as_str(),
                "dns" | "direct" | "bypass" | "block" | "reject" | "hosts"
            )
    };
    let condition_ids: HashSet<&str> = store
        .sections
        .iter()
        .filter(|section| needs_fakeip_matchers(section))
        .flat_map(|section| section.condition_refs.iter().map(String::as_str))
        .collect();
    let sections = store
        .sections
        .iter()
        .map(|section| {
            let include_matchers = needs_fakeip_matchers(section);
            crate::store::RoutingSection {
                id: section.id.clone(),
                enabled: section.enabled,
                match_all: section.match_all,
                label: section.label.clone(),
                action: section.action.clone(),
                connection_type: section.connection_type.clone(),
                disable_fakeip: section.disable_fakeip,
                condition_refs: if include_matchers {
                    section.condition_refs.clone()
                } else {
                    Vec::new()
                },
                domains: if include_matchers && !section.domains.is_empty() {
                    vec![String::new()]
                } else {
                    Vec::new()
                },
                community_lists: if include_matchers && !section.community_lists.is_empty() {
                    vec![String::new()]
                } else {
                    Vec::new()
                },
                rule_set_urls: if include_matchers && !section.rule_set_urls.is_empty() {
                    vec![String::new()]
                } else {
                    Vec::new()
                },
                active_selected_tag: section.active_selected_tag.clone(),
                ..Default::default()
            }
        })
        .collect();
    let conditions = store
        .conditions
        .iter()
        .filter(|condition| condition_ids.contains(condition.id.as_str()))
        .map(|condition| crate::store::TrafficCondition {
            id: condition.id.clone(),
            enabled: condition.enabled,
            domains: if condition.domains.is_empty() {
                Vec::new()
            } else {
                vec![String::new()]
            },
            user_domains: if condition.user_domains.is_empty() {
                Vec::new()
            } else {
                vec![String::new()]
            },
            community_lists: if condition.community_lists.is_empty() {
                Vec::new()
            } else {
                vec![String::new()]
            },
            remote_domain_lists: if condition.remote_domain_lists.is_empty() {
                Vec::new()
            } else {
                vec![String::new()]
            },
            ..Default::default()
        })
        .collect();
    let outbound_sources = store
        .outbound_sources
        .iter()
        .map(|source| crate::store::OutboundSource {
            id: source.id.clone(),
            enabled: source.enabled,
            name: source.name.clone(),
            source_type: source.source_type.clone(),
            proxy_links: if source.proxy_links.is_empty() {
                Vec::new()
            } else {
                vec![String::new()]
            },
            cached_nodes: if source.cached_nodes.is_empty() {
                Vec::new()
            } else {
                vec![Default::default()]
            },
            ..Default::default()
        })
        .collect();

    #[cfg(feature = "server-inbounds")]
    let servers = store
        .servers
        .iter()
        .map(|server| crate::store::InboundServer {
            id: server.id.clone(),
            enabled: server.enabled,
            label: server.label.clone(),
            country: server.country.clone(),
            protocol: server.protocol.clone(),
            listen: server.listen.clone(),
            listen_port: server.listen_port,
            listen_port_range: server.listen_port_range.clone(),
            public_host: server.public_host.clone(),
            public_port: server.public_port,
            open_firewall_port: server.open_firewall_port,
            behind_reverse_proxy: server.behind_reverse_proxy,
            routing_mode: server.routing_mode.clone(),
            routing_section: server.routing_section.clone(),
            security: server.security.clone(),
            vless_flow: server.vless_flow.clone(),
            transport: server.transport.clone(),
            transport_xhttp_mode: server.transport_xhttp_mode.clone(),
            isolate_lan_for_users: server.isolate_lan_for_users,
            clients_managed: server.clients_managed,
            ..Default::default()
        })
        .collect();
    #[cfg(not(feature = "server-inbounds"))]
    let servers = Vec::new();

    let balancers_count = store.balancers.len();
    let snapshot = RouterStoreData {
        settings,
        sections,
        conditions,
        outbound_sources,
        servers,
        ..RouterStoreData::empty_base()
    };
    (snapshot, balancers_count)
}

#[derive(Debug, Clone, Default)]
struct QuicNodeAuditMeta {
    tag: String,
    protocol: String,
    up_mbps: u64,
    down_mbps: u64,
    masque_mtu: u16,
}

#[derive(Debug, Clone, Default)]
struct UrltestBalancerAuditMeta {
    id: String,
    name: String,
    check_interval: u32,
    urltest_active_check_interval_secs: Option<u32>,
    tolerance: u32,
    compiled_tags: Vec<String>,
}

#[derive(Debug, Clone, Default)]
struct QuicConfigAuditSnapshot {
    proxy_mode: String,
    tun_mtu: u16,
    /// Active enabled outbound tag -> normalized protocol (`hysteria2`, `tuic`, `masque`, etc.).
    node_protocols: HashMap<String, String>,
    /// Active Hysteria2 outbounds with `up_mbps` or `down_mbps` > 1000 Mbps.
    excessive_brutal_nodes: Vec<QuicNodeAuditMeta>,
    /// Active MASQUE outbounds with MTU > 1420 or 1..1200.
    bad_masque_mtu_nodes: Vec<QuicNodeAuditMeta>,
    /// Enabled `urltest` balancers whose resolved candidate pool includes QUIC/Hysteria2 nodes.
    quic_urltest_balancers: Vec<UrltestBalancerAuditMeta>,
}

fn is_quic_protocol(raw: &str) -> bool {
    matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "hysteria2" | "hy2" | "tuic" | "tuic5" | "masque"
    )
}

fn normalize_proto_label(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "hy2" => "hysteria2".to_string(),
        "tuic5" => "tuic".to_string(),
        other => other.to_string(),
    }
}

fn json_u64_flexible(val: Option<&Value>) -> Option<u64> {
    match val? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => {
            let digits = s
                .trim()
                .trim_end_matches(|c: char| !c.is_ascii_digit())
                .trim();
            (!digits.is_empty())
                .then(|| digits.parse::<u64>().ok())
                .flatten()
        }
        _ => None,
    }
}

fn parse_probe_interval_secs(raw: &str) -> Option<u32> {
    let lc = raw.trim().to_ascii_lowercase();
    if lc.is_empty() {
        return None;
    }
    if let Some(ms_raw) = lc.strip_suffix("ms") {
        let ms: u64 = ms_raw.trim().parse().ok()?;
        return Some((ms / 1000).min(u32::MAX as u64) as u32);
    }
    if let Some(s_raw) = lc.strip_suffix('s') {
        return s_raw.trim().parse::<u32>().ok();
    }
    if let Some(m_raw) = lc.strip_suffix('m') {
        return m_raw
            .trim()
            .parse::<u32>()
            .ok()
            .map(|v| v.saturating_mul(60));
    }
    if let Some(h_raw) = lc.strip_suffix('h') {
        return h_raw
            .trim()
            .parse::<u32>()
            .ok()
            .map(|v| v.saturating_mul(3600));
    }
    if lc.bytes().all(|b| b.is_ascii_digit()) {
        return lc.parse::<u32>().ok();
    }
    None
}

fn protocol_passes_filter(proto: &str, include: &[String], exclude: &[String]) -> bool {
    let norm = normalize_proto_label(proto);
    if exclude
        .iter()
        .any(|ex| normalize_proto_label(ex) == norm && !norm.is_empty())
    {
        return false;
    }
    if !include.is_empty()
        && !include
            .iter()
            .any(|inc| normalize_proto_label(inc) == norm && !norm.is_empty())
    {
        return false;
    }
    true
}

fn inspect_outbound_json_quic_fields(
    obj: &Value,
    fallback_tag: &str,
    fallback_proto: &str,
    audit: &mut QuicConfigAuditSnapshot,
    source_nodes: &mut Vec<(String, String)>,
) {
    let raw_proto = obj
        .get("type")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(fallback_proto);
    let proto = normalize_proto_label(raw_proto);
    if proto.is_empty() {
        return;
    }
    let tag = obj
        .get("tag")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_tag)
        .to_string();
    if tag.is_empty() {
        return;
    }
    if audit.node_protocols.len() < 2048 {
        audit
            .node_protocols
            .entry(tag.clone())
            .or_insert_with(|| proto.clone());
    }
    if source_nodes.len() < 2048 {
        source_nodes.push((tag.clone(), proto.clone()));
    }
    if proto == "hysteria2" {
        let up_mbps = json_u64_flexible(obj.get("up_mbps")).unwrap_or(0);
        let down_mbps = json_u64_flexible(obj.get("down_mbps")).unwrap_or(0);
        if (up_mbps > 1000 || down_mbps > 1000)
            && audit.excessive_brutal_nodes.len() < 16
            && !audit.excessive_brutal_nodes.iter().any(|n| n.tag == tag)
        {
            audit.excessive_brutal_nodes.push(QuicNodeAuditMeta {
                tag,
                protocol: proto,
                up_mbps,
                down_mbps,
                masque_mtu: 0,
            });
        }
    } else if proto == "masque" {
        let mtu = json_u64_flexible(obj.get("mtu"))
            .and_then(|v| u16::try_from(v).ok())
            .unwrap_or(0);
        if (mtu > 1420 || (mtu > 0 && mtu < 1200))
            && audit.bad_masque_mtu_nodes.len() < 16
            && !audit.bad_masque_mtu_nodes.iter().any(|n| n.tag == tag)
        {
            audit.bad_masque_mtu_nodes.push(QuicNodeAuditMeta {
                tag,
                protocol: proto,
                up_mbps: 0,
                down_mbps: 0,
                masque_mtu: mtu,
            });
        }
    }
}

fn extract_quic_config_audit_snapshot(store: &RouterStoreData) -> QuicConfigAuditSnapshot {
    let mut audit = QuicConfigAuditSnapshot {
        proxy_mode: store.settings.proxy_mode.clone(),
        tun_mtu: store.settings.tun_mtu,
        ..Default::default()
    };
    let mut nodes_by_source: HashMap<&str, Vec<(String, String)>> =
        HashMap::with_capacity(store.outbound_sources.len());

    for src in &store.outbound_sources {
        if !src.enabled {
            continue;
        }
        let mut src_nodes: Vec<(String, String)> = Vec::new();
        let st = src.source_type.trim().to_ascii_lowercase();
        if st == "masque" {
            if !src.masque_configs.is_empty() {
                for (idx, raw) in src.masque_configs.iter().take(64).enumerate() {
                    if let Ok(val) = serde_json::from_str::<Value>(raw.trim()) {
                        let fallback = if idx == 0 {
                            format!("masque-{}", src.id)
                        } else {
                            format!("masque-{}-{idx}", src.id)
                        };
                        inspect_outbound_json_quic_fields(
                            &val,
                            &fallback,
                            "masque",
                            &mut audit,
                            &mut src_nodes,
                        );
                    }
                }
            } else if !src.server.trim().is_empty() {
                let tag = format!("masque-{}", src.id);
                if audit.node_protocols.len() < 2048 {
                    audit
                        .node_protocols
                        .entry(tag.clone())
                        .or_insert_with(|| "masque".to_string());
                }
                src_nodes.push((tag.clone(), "masque".to_string()));
                if (src.masque_mtu > 1420 || (src.masque_mtu > 0 && src.masque_mtu < 1200))
                    && audit.bad_masque_mtu_nodes.len() < 16
                    && !audit.bad_masque_mtu_nodes.iter().any(|n| n.tag == tag)
                {
                    audit.bad_masque_mtu_nodes.push(QuicNodeAuditMeta {
                        tag,
                        protocol: "masque".to_string(),
                        up_mbps: 0,
                        down_mbps: 0,
                        masque_mtu: src.masque_mtu,
                    });
                }
            }
        } else if matches!(st.as_str(), "hysteria2" | "tuic") && !src.server.trim().is_empty() {
            let tag = format!("{st}-{}", src.id);
            if audit.node_protocols.len() < 2048 {
                audit
                    .node_protocols
                    .entry(tag.clone())
                    .or_insert_with(|| st.clone());
            }
            src_nodes.push((tag, st));
        }

        let mut seen_raw_uris: HashSet<&str> = HashSet::new();
        for node in &src.cached_nodes {
            let raw = node.raw_uri.trim();
            if !raw.is_empty() {
                seen_raw_uris.insert(raw);
            }
            let fallback_proto = normalize_proto_label(&node.protocol);
            inspect_outbound_json_quic_fields(
                &node.outbound_json,
                node.tag.trim(),
                &fallback_proto,
                &mut audit,
                &mut src_nodes,
            );
        }
        for (idx, link) in src.proxy_links.iter().enumerate() {
            let trimmed = link.trim();
            if trimmed.is_empty() || seen_raw_uris.contains(trimmed) {
                continue;
            }
            let lc = trimmed.to_ascii_lowercase();
            if (lc.starts_with("hysteria2://")
                || lc.starts_with("hy2://")
                || lc.starts_with("tuic://")
                || lc.starts_with("tuic5://")
                || lc.starts_with("masque://"))
                && let Some(node) = crate::config_gen::parse_proxy_uri(trimmed, idx)
            {
                let fallback_proto = normalize_proto_label(&node.protocol);
                inspect_outbound_json_quic_fields(
                    &node.outbound_json,
                    node.tag.trim(),
                    &fallback_proto,
                    &mut audit,
                    &mut src_nodes,
                );
            }
        }
        for (idx, raw_json) in src
            .outbound_jsons
            .iter()
            .chain((!src.custom_json.trim().is_empty()).then_some(&src.custom_json))
            .take(64)
            .enumerate()
        {
            let trimmed = raw_json.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
                let fallback_tag = if idx == 0 {
                    format!("custom-{}", src.id)
                } else {
                    format!("custom-{}-{idx}", src.id)
                };
                match parsed {
                    Value::Array(items) => {
                        for (sub_idx, item) in items.iter().take(64).enumerate() {
                            let sub_tag = format!("custom-{}-{idx}-{sub_idx}", src.id);
                            inspect_outbound_json_quic_fields(
                                item,
                                &sub_tag,
                                "",
                                &mut audit,
                                &mut src_nodes,
                            );
                        }
                    }
                    other => {
                        inspect_outbound_json_quic_fields(
                            &other,
                            &fallback_tag,
                            "",
                            &mut audit,
                            &mut src_nodes,
                        );
                    }
                }
            }
        }
        nodes_by_source.insert(src.id.as_str(), src_nodes);
    }

    // Expand merged subscription references (1-level/acyclic) so sections using merged subs inherit their nodes.
    let merged_refs: Vec<(&str, Vec<&str>)> = store
        .outbound_sources
        .iter()
        .filter(|s| {
            s.enabled && s.source_type == "subscription" && !s.merged_subscription_ids.is_empty()
        })
        .map(|s| {
            (
                s.id.as_str(),
                s.merged_subscription_ids
                    .iter()
                    .map(String::as_str)
                    .collect(),
            )
        })
        .collect();
    for (parent_id, child_ids) in merged_refs {
        let mut extra = Vec::new();
        for cid in child_ids {
            if let Some(child_nodes) = nodes_by_source.get(cid) {
                extra.extend(child_nodes.iter().cloned());
            }
        }
        if !extra.is_empty()
            && let Some(parent_nodes) = nodes_by_source.get_mut(parent_id)
        {
            parent_nodes.extend(extra);
        }
    }

    let group_map: HashMap<&str, &crate::store::OutboundGroup> = store
        .outbound_groups
        .iter()
        .filter(|g| g.enabled)
        .map(|g| (g.id.as_str(), g))
        .collect();
    let sec_map: HashMap<&str, &crate::store::RoutingSection> = store
        .sections
        .iter()
        .filter(|s| s.enabled)
        .map(|s| (s.id.as_str(), s))
        .collect();
    let bal_map: HashMap<&str, &crate::store::BalancerConfig> = store
        .balancers
        .iter()
        .filter(|b| b.enabled)
        .map(|b| (b.id.as_str(), b))
        .collect();

    let mut urltest_by_id: BTreeMap<String, UrltestBalancerAuditMeta> = BTreeMap::new();
    for sec in &store.sections {
        if !sec.enabled
            || sec.balancer_refs.is_empty()
            || matches!(
                sec.action.trim().to_ascii_lowercase().as_str(),
                "dns" | "direct" | "bypass" | "block" | "reject" | "hosts"
            )
        {
            continue;
        }
        let mut sec_nodes: Vec<(String, String)> = Vec::new();
        let push_source = |src_id: &str, nodes_out: &mut Vec<(String, String)>| {
            if let Some(list) = nodes_by_source.get(src_id) {
                nodes_out.extend(list.iter().cloned());
            }
        };
        for sid in &sec.outbound_source_refs {
            push_source(sid, &mut sec_nodes);
        }
        let mut group_ids: Vec<&str> = Vec::new();
        if !sec.outbound_group_ref.trim().is_empty() {
            group_ids.push(sec.outbound_group_ref.trim());
        }
        for gid in &sec.outbound_group_refs {
            if !gid.trim().is_empty() {
                group_ids.push(gid.trim());
            }
        }
        for gid in group_ids {
            if let Some(grp) = group_map.get(gid) {
                let mut grp_nodes = Vec::new();
                for sid in grp
                    .source_refs
                    .iter()
                    .chain(grp.primary_refs.iter())
                    .chain(grp.backup_refs.iter())
                {
                    push_source(sid, &mut grp_nodes);
                }
                grp_nodes.retain(|(_, proto)| {
                    protocol_passes_filter(proto, &grp.include_protocols, &grp.exclude_protocols)
                });
                sec_nodes.extend(grp_nodes);
            }
        }
        if sec_nodes.is_empty() {
            for child_id in &sec.section_refs {
                if let Some(child) = sec_map.get(child_id.as_str()) {
                    for sid in &child.outbound_source_refs {
                        push_source(sid, &mut sec_nodes);
                    }
                }
            }
        }
        sec_nodes.retain(|(_, proto)| {
            protocol_passes_filter(proto, &sec.include_protocols, &sec.exclude_protocols)
                && protocol_passes_filter(
                    proto,
                    &sec.section_include_protocols,
                    &sec.section_exclude_protocols,
                )
        });
        if sec_nodes.is_empty() {
            continue;
        }

        for bal_id in &sec.balancer_refs {
            let Some(bal) = bal_map.get(bal_id.as_str()) else {
                continue;
            };
            let btype = bal.balancer_type.trim().to_ascii_lowercase();
            let bmode = bal.mode.trim().to_ascii_lowercase();
            let is_selector = btype == "selector";
            let is_priority_only = (btype == "priority"
                || matches!(bmode.as_str(), "priority" | "failover"))
                && !bal.pick_fastest
                && !bal.switch_to_faster_same_priority;
            if is_selector || is_priority_only {
                continue;
            }
            let has_quic = sec_nodes.iter().any(|(tag, proto)| {
                is_quic_protocol(proto)
                    && protocol_passes_filter(proto, &bal.include_protocols, &bal.exclude_protocols)
                    && (bal.balancer_pool.is_empty()
                        || bal.balancer_pool.iter().any(|p| p.trim() == tag))
            });
            if !has_quic {
                continue;
            }
            let compiled_tag = format!("bal-{}-{}", sec.id, bal.id);
            let entry =
                urltest_by_id
                    .entry(bal.id.clone())
                    .or_insert_with(|| UrltestBalancerAuditMeta {
                        id: bal.id.clone(),
                        name: if bal.name.trim().is_empty() {
                            bal.id.clone()
                        } else {
                            bal.name.trim().to_string()
                        },
                        check_interval: bal.check_interval,
                        urltest_active_check_interval_secs: parse_probe_interval_secs(
                            &bal.urltest_active_check_interval,
                        ),
                        tolerance: bal.tolerance,
                        compiled_tags: Vec::new(),
                    });
            if !entry.compiled_tags.contains(&compiled_tag) {
                entry.compiled_tags.push(compiled_tag);
            }
        }
    }
    audit.quic_urltest_balancers = urltest_by_id.into_values().take(16).collect();
    audit
}

#[derive(Debug, Default)]
struct CompiledUrltestAudit {
    tag: String,
    interval_secs: Option<u32>,
    tolerance_ms: Option<u32>,
}

#[derive(Debug, Default)]
struct CompiledQuicAudit {
    compiled_kinds: HashMap<String, String>,
    excessive_brutal: Vec<QuicNodeAuditMeta>,
    bad_masque_mtu: Vec<QuicNodeAuditMeta>,
    aggressive_urltests: Vec<CompiledUrltestAudit>,
}

fn read_compiled_quic_audit(
    config_path: &str,
    store_node_protocols: &HashMap<String, String>,
) -> CompiledQuicAudit {
    let resolved = first_existing_runtime_core_config_path(config_path);
    let Ok(raw) = std::fs::read_to_string(&resolved) else {
        return CompiledQuicAudit::default();
    };
    let Some(config) = parse_core_config_doc(&raw) else {
        return CompiledQuicAudit::default();
    };
    let Some(outbounds) = config
        .get("outbounds")
        .or_else(|| config.get("upstreams"))
        .and_then(Value::as_array)
    else {
        return CompiledQuicAudit::default();
    };

    let mut out = CompiledQuicAudit::default();
    for ob in outbounds {
        let kind = normalize_proto_label(ob.get("type").and_then(Value::as_str).unwrap_or(""));
        let tag = ob
            .get("tag")
            .or_else(|| ob.get("id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if tag.is_empty() || kind.is_empty() {
            continue;
        }
        if out.compiled_kinds.len() < 2048 {
            out.compiled_kinds.insert(tag.to_string(), kind.clone());
        }
        if kind == "hysteria2" {
            let up_mbps = json_u64_flexible(ob.get("up_mbps")).unwrap_or(0);
            let down_mbps = json_u64_flexible(ob.get("down_mbps")).unwrap_or(0);
            if (up_mbps > 1000 || down_mbps > 1000) && out.excessive_brutal.len() < 16 {
                out.excessive_brutal.push(QuicNodeAuditMeta {
                    tag: tag.to_string(),
                    protocol: kind,
                    up_mbps,
                    down_mbps,
                    masque_mtu: 0,
                });
            }
        } else if kind == "masque" {
            let mtu = json_u64_flexible(ob.get("mtu"))
                .and_then(|v| u16::try_from(v).ok())
                .unwrap_or(0);
            if (mtu > 1420 || (mtu > 0 && mtu < 1200)) && out.bad_masque_mtu.len() < 16 {
                out.bad_masque_mtu.push(QuicNodeAuditMeta {
                    tag: tag.to_string(),
                    protocol: kind,
                    up_mbps: 0,
                    down_mbps: 0,
                    masque_mtu: mtu,
                });
            }
        }
    }

    for ob in outbounds {
        let kind = ob.get("type").and_then(Value::as_str).unwrap_or("");
        if !kind.eq_ignore_ascii_case("urltest") {
            continue;
        }
        let mode = ob.get("mode").and_then(Value::as_str).unwrap_or("");
        if mode.eq_ignore_ascii_case("priority") {
            continue;
        }
        let Some(tag) = ob
            .get("tag")
            .or_else(|| ob.get("id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let members: Vec<String> = ob
            .get("outbounds")
            .or_else(|| ob.get("members"))
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let has_quic = members.iter().any(|m| {
            out.compiled_kinds
                .get(m)
                .is_some_and(|k| is_quic_protocol(k))
                || store_node_protocols
                    .get(m)
                    .is_some_and(|k| is_quic_protocol(k))
        });
        if !has_quic {
            continue;
        }
        let interval_secs = ob
            .get("interval")
            .and_then(Value::as_str)
            .and_then(parse_probe_interval_secs);
        let tolerance_ms = ob
            .get("tolerance")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok());
        let aggressive_interval = interval_secs.is_some_and(|s| s < 30);
        let aggressive_tolerance = tolerance_ms.is_some_and(|t| t < 30);
        if (aggressive_interval || aggressive_tolerance) && out.aggressive_urltests.len() < 16 {
            out.aggressive_urltests.push(CompiledUrltestAudit {
                tag: tag.to_string(),
                interval_secs,
                tolerance_ms,
            });
        }
    }
    out
}

struct OutboundHealthRow<'a> {
    tag: &'a str,
    kind: &'a str,
    dial_ok: u64,
    dial_fail: u64,
    err_class: &'a str,
    err_detail: &'a str,
    wg_age_secs: Option<u64>,
}

fn format_outbound_error_detail(
    err_class: &str,
    err_detail: &str,
    quic_audit: &QuicConfigAuditSnapshot,
    en: bool,
) -> String {
    if err_class == "quic_timeout" {
        let hint = if en {
            if quic_audit.proxy_mode == "tun" && quic_audit.tun_mtu > 1420 {
                format!(
                    "QUIC/UDP handshake timed out — check ISP UDP blocking/throttling, UDP path MTU/fragmentation (tun_mtu={}, try 1280-1400), and Hysteria2 Brutal up_mbps/down_mbps limits.",
                    quic_audit.tun_mtu
                )
            } else {
                "QUIC/UDP handshake timed out — check ISP UDP blocking/throttling, UDP path MTU/fragmentation (e.g. PPPoE 1492 or LTE; try 1280-1400), and Hysteria2 Brutal up_mbps/down_mbps limits.".to_string()
            }
        } else if quic_audit.proxy_mode == "tun" && quic_audit.tun_mtu > 1420 {
            format!(
                "Таймаут QUIC/UDP handshake — проверьте блокировку/шейпинг UDP провайдером, фрагментацию по MTU (tun_mtu={}, попробуйте 1280-1400) и лимиты up_mbps/down_mbps для Hysteria2.",
                quic_audit.tun_mtu
            )
        } else {
            "Таймаут QUIC/UDP handshake — проверьте блокировку/шейпинг UDP провайдером, фрагментацию по MTU (напр. PPPoE 1492 или LTE; попробуйте 1280-1400) и лимиты up_mbps/down_mbps для Hysteria2.".to_string()
        };
        return if err_detail.is_empty() {
            hint
        } else {
            format!("{err_detail}. {hint}")
        };
    }
    if err_detail.is_empty() {
        if en {
            "High dial failure ratio on this outbound.".to_string()
        } else {
            "Высокая доля отказов при установке соединения.".to_string()
        }
    } else {
        err_detail.to_string()
    }
}

fn append_group_flapping_findings(
    findings: &mut Vec<DoctorFinding>,
    live: &DoctorLiveSnapshot,
    quic_audit: &QuicConfigAuditSnapshot,
    compiled_quic: &CompiledQuicAudit,
    group_membership: &BTreeMap<String, Vec<String>>,
    outbound_rows: &[OutboundHealthRow<'_>],
    en: bool,
) {
    let member_is_quic = |tag: &str| -> bool {
        compiled_quic
            .compiled_kinds
            .get(tag)
            .is_some_and(|k| is_quic_protocol(k))
            || quic_audit
                .node_protocols
                .get(tag)
                .is_some_and(|k| is_quic_protocol(k))
            || outbound_rows.iter().any(|r| {
                r.tag == tag && (is_quic_protocol(r.kind) || r.err_class == "quic_timeout")
            })
    };
    for (group, switches_10m, recent_targets) in &live.group_flaps {
        let has_quic_member = recent_targets.iter().any(|t| member_is_quic(t))
            || group_membership
                .get(group)
                .is_some_and(|members| members.iter().any(|m| member_is_quic(m)));
        let targets_str = if recent_targets.is_empty() {
            "-".to_string()
        } else {
            recent_targets.join(" -> ")
        };
        findings.push(DoctorFinding {
            id: format!("outbound_group_flapping_{group}"),
            severity: "warning".to_string(),
            subsystem: "outbounds".to_string(),
            title: if en {
                format!("Outbound group \"{group}\" is flapping ({switches_10m} switches in 10m)")
            } else {
                format!(
                    "Группа узлов «{group}» нестабильна ({switches_10m} переключений за 10 мин)"
                )
            },
            detail: if has_quic_member {
                if en {
                    format!(
                        "Group \"{group}\" switched {switches_10m} times in the last 10 minutes across [{targets_str}]. It includes QUIC/Hysteria2/TUIC/MASQUE members: check UDP stability/MTU, Brutal up_mbps/down_mbps limits, or increase urltest check_interval (>= 60s) and tolerance (>= 150ms)."
                    )
                } else {
                    format!(
                        "Группа «{group}» переключилась {switches_10m} раз за последние 10 минут ([{targets_str}]). В группе есть QUIC-узлы (Hysteria2/TUIC/MASQUE): проверьте стабильность UDP/MTU, лимиты up_mbps/down_mbps, либо увеличьте urltest check_interval (>= 60 с) и tolerance (>= 150 мс)."
                    )
                }
            } else if en {
                format!(
                    "Group \"{group}\" switched {switches_10m} times in the last 10 minutes across [{targets_str}]. Increase urltest check_interval (>= 60s) or latency tolerance (>= 150ms), or pin a stable node."
                )
            } else {
                format!(
                    "Группа «{group}» переключилась {switches_10m} раз за последние 10 минут ([{targets_str}]). Увеличьте интервал проверки urltest (>= 60 с) и допуск tolerance (>= 150 мс) или закрепите стабильный узел."
                )
            },
            evidence: json!({
                "group": group,
                "switches_10m": switches_10m,
                "recent_targets": recent_targets,
                "has_quic_member": has_quic_member,
            }),
            quick_fix_id: format!("stabilize_flapping_group:{group}"),
            quick_fix_label: if en {
                format!("Stabilize group \"{group}\"")
            } else {
                format!("Стабилизировать группу «{group}»")
            },
            ..Default::default()
        });
    }
}

fn append_quic_config_audit_findings(
    findings: &mut Vec<DoctorFinding>,
    quic_audit: &QuicConfigAuditSnapshot,
    compiled_quic: &CompiledQuicAudit,
    en: bool,
) {
    let mut excessive_brutal = quic_audit.excessive_brutal_nodes.clone();
    for node in &compiled_quic.excessive_brutal {
        if excessive_brutal.len() < 16 && !excessive_brutal.iter().any(|n| n.tag == node.tag) {
            excessive_brutal.push(node.clone());
        }
    }
    if !excessive_brutal.is_empty() {
        let max_up = excessive_brutal
            .iter()
            .map(|n| n.up_mbps)
            .max()
            .unwrap_or(0);
        let max_down = excessive_brutal
            .iter()
            .map(|n| n.down_mbps)
            .max()
            .unwrap_or(0);
        let node_list: Vec<Value> = excessive_brutal
            .iter()
            .take(8)
            .map(|n| {
                json!({
                    "tag": n.tag,
                    "protocol": n.protocol,
                    "up_mbps": n.up_mbps,
                    "down_mbps": n.down_mbps,
                })
            })
            .collect();
        let tags_joined: Vec<&str> = excessive_brutal
            .iter()
            .take(5)
            .map(|n| n.tag.as_str())
            .collect();
        findings.push(DoctorFinding {
            id: "quic_hysteria2_brutal_rate".to_string(),
            severity: "warning".to_string(),
            subsystem: "outbounds".to_string(),
            title: if en {
                format!(
                    "Hysteria2 Brutal bandwidth exceeds 1000 Mbps ({} outbound(s))",
                    excessive_brutal.len()
                )
            } else {
                format!(
                    "Завышен лимит Hysteria2 Brutal (> 1000 Мбит/с) у {} узл.",
                    excessive_brutal.len()
                )
            },
            detail: if en {
                format!(
                    "Outbounds [{}] configure up_mbps/down_mbps > 1000 Mbps (peak {max_up}/{max_down} Mbps). Brutal CC transmits at the configured ceiling regardless of loss, overloading router UDP queues and triggering quic_timeout; set realistic WAN speeds.",
                    tags_joined.join(", ")
                )
            } else {
                format!(
                    "У узлов [{}] заданы up_mbps/down_mbps > 1000 Мбит/с (пик {max_up}/{max_down} Мбит/с). Алгоритм Brutal шлёт UDP на заданной скорости без учёта потерь, перегружая буферы роутера и вызывая quic_timeout; укажите реальную скорость канала.",
                    tags_joined.join(", ")
                )
            },
            evidence: json!({
                "count": excessive_brutal.len(),
                "max_up_mbps": max_up,
                "max_down_mbps": max_down,
                "nodes": node_list,
            }),
            quick_fix_id: "fix_quic_brutal_rate".to_string(),
            quick_fix_label: if en {
                "Clamp Brutal bandwidth".to_string()
            } else {
                "Ограничить лимиты Brutal".to_string()
            },
            ..Default::default()
        });
    }

    let mut bad_masque_mtu = quic_audit.bad_masque_mtu_nodes.clone();
    for node in &compiled_quic.bad_masque_mtu {
        if bad_masque_mtu.len() < 16 && !bad_masque_mtu.iter().any(|n| n.tag == node.tag) {
            bad_masque_mtu.push(node.clone());
        }
    }
    if !bad_masque_mtu.is_empty() {
        let tags_joined: Vec<&str> = bad_masque_mtu
            .iter()
            .take(5)
            .map(|n| n.tag.as_str())
            .collect();
        let node_list: Vec<Value> = bad_masque_mtu
            .iter()
            .take(8)
            .map(|n| json!({ "tag": n.tag, "mtu": n.masque_mtu }))
            .collect();
        findings.push(DoctorFinding {
            id: "quic_masque_mtu".to_string(),
            severity: "warning".to_string(),
            subsystem: "outbounds".to_string(),
            title: if en {
                format!(
                    "MASQUE MTU out of safe QUIC range ({} outbound(s))",
                    bad_masque_mtu.len()
                )
            } else {
                format!(
                    "MTU для MASQUE вне безопасного диапазона QUIC ({} узл.)",
                    bad_masque_mtu.len()
                )
            },
            detail: if en {
                format!(
                    "MASQUE outbounds [{}] have MTU outside 1200..=1420. Values > 1420 risk UDP fragmentation on PPPoE/LTE links, while < 1200 breaks QUIC packet minimum; use 1280-1400.",
                    tags_joined.join(", ")
                )
            } else {
                format!(
                    "Узлы MASQUE [{}] имеют MTU вне 1200..=1420. Значения > 1420 вызывают фрагментацию UDP на PPPoE/LTE, а < 1200 нарушают минимум QUIC; рекомендуется 1280-1400.",
                    tags_joined.join(", ")
                )
            },
            evidence: json!({
                "count": bad_masque_mtu.len(),
                "nodes": node_list,
            }),
            quick_fix_id: "fix_masque_mtu".to_string(),
            quick_fix_label: if en {
                "Normalize MASQUE MTU".to_string()
            } else {
                "Выровнять MTU MASQUE".to_string()
            },
            ..Default::default()
        });
    }

    let mut audited_compiled_urltests: HashSet<String> = HashSet::new();
    let mut urltest_findings_emitted = 0usize;
    for bal in &quic_audit.quic_urltest_balancers {
        for ct in &bal.compiled_tags {
            audited_compiled_urltests.insert(ct.clone());
        }
        let aggressive_check_interval = bal.check_interval > 0 && bal.check_interval < 30;
        let aggressive_active_interval = bal
            .urltest_active_check_interval_secs
            .is_some_and(|s| s < 30);
        let aggressive_tolerance = bal.tolerance < 30;
        if !(aggressive_check_interval || aggressive_active_interval || aggressive_tolerance) {
            continue;
        }
        if urltest_findings_emitted >= 8 {
            break;
        }
        urltest_findings_emitted += 1;
        let effective_interval = bal
            .urltest_active_check_interval_secs
            .filter(|&s| s < 30)
            .unwrap_or(bal.check_interval);
        findings.push(DoctorFinding {
            id: format!("quic_urltest_aggressive_{}", bal.id),
            severity: "warning".to_string(),
            subsystem: "outbounds".to_string(),
            title: if en {
                format!(
                    "Aggressive urltest settings on QUIC balancer \"{}\"",
                    bal.name
                )
            } else {
                format!(
                    "Агрессивный urltest на QUIC-балансировщике «{}»",
                    bal.name
                )
            },
            detail: if en {
                format!(
                    "Balancer \"{}\" includes QUIC/Hysteria2/TUIC/MASQUE nodes with check_interval={}s and tolerance={}ms. Tight intervals (< 30s) or tolerances (< 30ms) trigger unnecessary QUIC re-handshakes and flapping; use >= 60s and >= 150ms.",
                    bal.name, effective_interval, bal.tolerance
                )
            } else {
                format!(
                    "Балансировщик «{}» содержит QUIC-узлы при check_interval={} с и tolerance={} мс. Частые пробы (< 30 с) или узкий допуск (< 30 мс) вызывают переключения из-за UDP-джиттера; рекомендуется >= 60 с и >= 150 мс.",
                    bal.name, effective_interval, bal.tolerance
                )
            },
            evidence: json!({
                "balancer_id": bal.id,
                "balancer_name": bal.name,
                "check_interval_secs": bal.check_interval,
                "urltest_active_check_interval_secs": bal.urltest_active_check_interval_secs,
                "tolerance_ms": bal.tolerance,
            }),
            quick_fix_id: format!("fix_quic_urltest:{}", bal.id),
            quick_fix_label: if en {
                "Relax QUIC urltest".to_string()
            } else {
                "Смягчить QUIC urltest".to_string()
            },
            ..Default::default()
        });
    }
    for ut in &compiled_quic.aggressive_urltests {
        let tag = &ut.tag;
        let interval_secs = ut.interval_secs;
        let tolerance_ms = ut.tolerance_ms;
        if audited_compiled_urltests.contains(tag) || urltest_findings_emitted >= 8 {
            continue;
        }
        urltest_findings_emitted += 1;
        findings.push(DoctorFinding {
            id: format!("quic_urltest_aggressive_{tag}"),
            severity: "warning".to_string(),
            subsystem: "outbounds".to_string(),
            title: if en {
                format!("Aggressive urltest settings on QUIC group \"{tag}\"")
            } else {
                format!("Агрессивный urltest на QUIC-группе «{tag}»")
            },
            detail: if en {
                format!(
                    "Compiled urltest group \"{tag}\" includes QUIC/Hysteria2/TUIC/MASQUE nodes with tight probe settings (interval={}s, tolerance={}ms). Use >= 60s and >= 150ms to prevent UDP jitter flapping.",
                    interval_secs.unwrap_or(0),
                    tolerance_ms.unwrap_or(50)
                )
            } else {
                format!(
                    "Группа urltest «{tag}» содержит QUIC-узлы с агрессивными параметрами (interval={} с, tolerance={} мс). Рекомендуется >= 60 с и >= 150 мс.",
                    interval_secs.unwrap_or(0),
                    tolerance_ms.unwrap_or(50)
                )
            },
            evidence: json!({
                "group": tag,
                "interval_secs": interval_secs,
                "tolerance_ms": tolerance_ms,
            }),
            quick_fix_id: "fix_quic_urltest".to_string(),
            quick_fix_label: if en {
                "Relax QUIC urltest".to_string()
            } else {
                "Смягчить QUIC urltest".to_string()
            },
            ..Default::default()
        });
    }
}

#[derive(Debug, Clone, Default)]
struct DoctorLiveSnapshot {
    core_running: bool,
    core_pid: Option<u32>,
    core_edition: String,
    core_binary_ok: bool,
    core_binary_error: String,
    applied_config_digest: String,
    config_drift: bool,
    desired_config_digest: String,
    last_store_recovery_warning: Option<String>,
    wan_healthy: bool,
    wan_fail_streak: u32,
    wan_probe_ms: u64,
    nft_table_active: bool,
    dns_healthy: bool,
    dns_fail_streak: u32,
    dns_upstream_errors: u64,
    fakeip_v4_used: u64,
    fakeip_v4_cap: u64,
    fakeip_evictions: u64,
    core_pressure_level: String,
    core_fd_open: u64,
    core_fd_limit: u64,
    udp_nat_evictions: u64,
    core_inbound_cap_drops: u64,
    recent_flight_failures: usize,
    core_rss_bytes: u64,
    core_reload_count: u64,
    dns_probe_ms: u64,
    udp_nat_active: u64,
    watchdog_state: String,
    watchdog_restarts_10m: u32,
    blackboxes_count: usize,
    incidents_count: usize,
    honeypot_hits_count: usize,
    outbound_health: Vec<crate::store::OutboundHealthEntry>,
    outbound_deltas: HashMap<String, crate::store::OutboundDialDelta>,
    group_flaps: Vec<(String, usize, Vec<String>)>,
    #[cfg(feature = "monitoring-full")]
    proxy_fault_present: bool,
}

fn delta_entry_is_fresh(d: &crate::store::OutboundDialDelta, now: i64) -> bool {
    d.updated_at == 0
        || (d.updated_at <= now.saturating_add(60)
            && now.saturating_sub(d.updated_at) <= crate::store::OUTBOUND_DELTA_TTL_SECS)
}

impl From<&crate::store::LiveTelemetry> for DoctorLiveSnapshot {
    fn from(live: &crate::store::LiveTelemetry) -> Self {
        let now = unix_now_secs();
        let outbound_deltas: HashMap<String, crate::store::OutboundDialDelta> = live
            .outbound_deltas
            .iter()
            .filter(|(_, d)| delta_entry_is_fresh(d, now))
            .take(crate::store::MAX_OUTBOUND_DELTA_ENTRIES)
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let mut group_flaps: Vec<(String, usize, Vec<String>)> = live
            .group_selection_history
            .iter()
            .filter_map(|(group, hist)| {
                let switches_10m = hist
                    .switch_timestamps
                    .iter()
                    .filter(|&&ts| {
                        ts > 0
                            && ts <= now.saturating_add(60)
                            && now.saturating_sub(ts) <= crate::store::GROUP_FLAP_WINDOW_SECS
                    })
                    .count();
                (switches_10m >= crate::store::GROUP_FLAP_THRESHOLD)
                    .then(|| (group.clone(), switches_10m, hist.recent_targets.clone()))
            })
            .collect();
        group_flaps.sort_by(|a, b| a.0.cmp(&b.0));
        group_flaps.truncate(16);
        #[cfg(feature = "monitoring-full")]
        let proxy_fault_present = live.outbound_health.iter().any(|o| {
            let tag = o.tag.trim();
            if o.last_err_class == "dns_fail"
                || tag.is_empty()
                || is_builtin_non_proxy_outbound(tag)
                || tag.eq_ignore_ascii_case("direct")
                || tag.eq_ignore_ascii_case("direct-out")
                || tag.eq_ignore_ascii_case("lo-direct-out")
                || tag.eq_ignore_ascii_case("lan-direct-out")
                || o.last_err_detail
                    .trim()
                    .eq_ignore_ascii_case("blocked by outbound")
            {
                return false;
            }
            let cum_fault = o.dial_fail >= 3 && o.dial_fail > o.dial_ok;
            let delta_fault = outbound_deltas.get(&o.tag).is_some_and(|d| {
                (d.dial_fail_delta >= 3 && d.dial_fail_delta > d.dial_ok_delta)
                    || (o.last_err_class == "quic_timeout"
                        && d.dial_fail_delta >= 2
                        && d.dial_ok_delta == 0)
            });
            cum_fault || delta_fault
        });
        Self {
            core_running: live.core_running,
            core_pid: live.core_pid,
            core_edition: live.core_edition.clone(),
            core_binary_ok: live.core_binary_ok,
            core_binary_error: live.core_binary_error.clone(),
            applied_config_digest: live.applied_config_digest.clone(),
            config_drift: live.config_drift,
            desired_config_digest: live.desired_config_digest.clone(),
            last_store_recovery_warning: live.last_store_recovery_warning.clone(),
            wan_healthy: live.wan_healthy,
            wan_fail_streak: live.wan_fail_streak,
            wan_probe_ms: live.wan_probe_ms,
            nft_table_active: live.nft_table_active,
            dns_healthy: live.dns_healthy,
            dns_fail_streak: live.dns_fail_streak,
            dns_upstream_errors: live.dns_upstream_errors,
            fakeip_v4_used: live.fakeip_v4_used,
            fakeip_v4_cap: live.fakeip_v4_cap,
            fakeip_evictions: live.fakeip_evictions,
            core_pressure_level: live.core_pressure_level.clone(),
            core_fd_open: live.core_fd_open,
            core_fd_limit: live.core_fd_limit,
            udp_nat_evictions: live.udp_nat_evictions,
            core_inbound_cap_drops: live.core_inbound_cap_drops,
            recent_flight_failures: live.recent_flight_failures,
            core_rss_bytes: live.core_rss_bytes,
            core_reload_count: live.core_reload_count,
            dns_probe_ms: live.dns_probe_ms,
            udp_nat_active: live.udp_nat_active,
            watchdog_state: live.watchdog_state.clone(),
            watchdog_restarts_10m: live.watchdog_restarts_10m,
            blackboxes_count: live.blackboxes.len(),
            incidents_count: live.incidents.len(),
            honeypot_hits_count: live.honeypot_hits.len(),
            outbound_health: live
                .outbound_health
                .iter()
                .take(crate::store::MAX_OUTBOUND_DELTA_ENTRIES)
                .cloned()
                .collect(),
            outbound_deltas,
            group_flaps,
            #[cfg(feature = "monitoring-full")]
            proxy_fault_present,
        }
    }
}

async fn build_doctor_report(
    state: &Arc<AppState>,
    resolved_bin_path: Option<&str>,
    health_val: Option<Value>,
    anomalies_val: Option<Value>,
    flight_val: Option<Value>,
    failover_val: Option<Value>,
) -> DoctorReport {
    #[cfg(feature = "monitoring-full")]
    let (d, balancers_count, quic_audit, bootstrap_servers) = {
        let store = state.data.read().await;
        let (snap, bal_cnt) = build_doctor_store_snapshot(&store);
        let qa = Box::new(extract_quic_config_audit_snapshot(&store));
        let bootstrap: Vec<String> = store
            .settings
            .bootstrap_dns_servers
            .iter()
            .take(crate::dns_doctor::MAX_BOOTSTRAP_PROBES)
            .cloned()
            .collect();
        (Box::new(snap), bal_cnt, qa, bootstrap)
    };
    #[cfg(not(feature = "monitoring-full"))]
    let (d, balancers_count, quic_audit) = {
        let store = state.data.read().await;
        let (snap, bal_cnt) = build_doctor_store_snapshot(&store);
        let qa = Box::new(extract_quic_config_audit_snapshot(&store));
        (Box::new(snap), bal_cnt, qa)
    };
    let live = {
        let live = state.live.read().await;
        Box::new(DoctorLiveSnapshot::from(&*live))
    };
    let pctx = Box::new(PlatformDoctorContext::detect_live());
    let (odhcpd_present, dhcp_raw, fw4_guard_ok) = if cfg!(windows) || pctx.platform.is_entware() {
        (
            false,
            String::new(),
            pctx.platform.is_entware()
                || std::env::var_os("TACHYON_FW4_INCLUDE_ROOT").is_none()
                || flow_offload_guard_installed(&d, false),
        )
    } else {
        let present = tokio::fs::metadata("/etc/init.d/odhcpd").await.is_ok();
        let raw = tokio::fs::read_to_string("/etc/config/dhcp")
            .await
            .unwrap_or_default();
        let wan6 = crate::store::load_cached_wan6_runtime_state();
        let ipv6_active =
            crate::store::resolve_effective_ipv6_state(&d.settings, wan6.wan6_available)
                .is_active();
        let guard_ok = flow_offload_guard_installed(&d, ipv6_active)
            && match crate::net_stack::read_fw4_forward_chain_listing().await {
                Some(listing) => crate::net_stack::fw4_forward_guard_ordered_before_offload(
                    &listing,
                    &d,
                    ipv6_active,
                ),
                None => !cfg!(target_os = "linux"),
            };
        (present, raw, guard_ok)
    };
    let legacy_notrack_active =
        !pctx.platform.is_entware() && net_stack::legacy_bypass_notrack_active().await;
    let dnsmasq_cascade = if !cfg!(windows)
        && !pctx.platform.is_entware()
        && !d.settings.dont_touch_dhcp
        && !dnsmasq_adguard_mode_from_dhcp_config(&dhcp_raw)
    {
        Some(net_stack::check_dnsmasq_cascade_live().await)
    } else {
        None
    };
    let iptables_check = if pctx.firewall_kind == crate::platform::FirewallKind::Iptables
        && d.settings.proxy_mode != "socks"
    {
        let wan6_available = crate::store::load_cached_wan6_runtime_state().wan6_available;
        let ipv6_active =
            crate::store::resolve_effective_ipv6_state(&d.settings, wan6_available).is_active();
        let chk =
            crate::net_stack_iptables::inspect_iptables_active(&d.settings.proxy_mode, ipv6_active)
                .await;
        state.live.write().await.nft_table_active = chk.active;
        Some(chk)
    } else {
        None
    };
    #[cfg(feature = "monitoring-full")]
    {
        let dns_up_err = health_val
            .as_ref()
            .and_then(|h| h.pointer("/dns/servers"))
            .and_then(Value::as_array)
            .map(|arr| dns_upstream_error_total(arr, unix_now_secs()))
            .unwrap_or(live.dns_upstream_errors);
        let local_dns_addr = local_dns_probe_addr_for(pctx.platform, &d.settings);
        let dns_path_report = crate::dns_doctor::run_dns_path_audit_with_bootstrap(
            local_dns_addr,
            &d.settings,
            &bootstrap_servers,
            live.core_running,
            live.wan_healthy,
            dns_up_err,
            live.proxy_fault_present,
        )
        .await;
        assemble_doctor_report_with_dns_path_and_quic(
            state,
            &d,
            balancers_count,
            &live,
            resolved_bin_path,
            health_val,
            anomalies_val,
            flight_val,
            failover_val,
            odhcpd_present,
            &dhcp_raw,
            fw4_guard_ok,
            legacy_notrack_active,
            &pctx,
            dnsmasq_cascade.as_ref(),
            iptables_check.as_ref(),
            Some(&dns_path_report),
            Some(&quic_audit),
        )
    }
    #[cfg(not(feature = "monitoring-full"))]
    assemble_doctor_report_core(
        state,
        &d,
        balancers_count,
        &live,
        resolved_bin_path,
        health_val,
        anomalies_val,
        flight_val,
        failover_val,
        odhcpd_present,
        &dhcp_raw,
        fw4_guard_ok,
        legacy_notrack_active,
        &pctx,
        dnsmasq_cascade.as_ref(),
        iptables_check.as_ref(),
        Some(&quic_audit),
    )
}

fn dnsmasq_adguard_mode_from_dhcp_config(dhcp_raw: &str) -> bool {
    let mut in_dnsmasq = false;
    for raw_line in dhcp_raw.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with("config ") {
            in_dnsmasq = line
                .strip_prefix("config ")
                .and_then(|rest| rest.split_whitespace().next())
                .map(|kind| kind.trim_matches('\'').trim_matches('"'))
                == Some("dnsmasq");
            continue;
        }
        if in_dnsmasq && let Some(rest) = line.strip_prefix("option ") {
            let mut parts = rest.split_whitespace();
            let key = parts.next().map(|s| s.trim_matches('\'').trim_matches('"'));
            let val = parts.next().map(|s| s.trim_matches('\'').trim_matches('"'));
            if key == Some("port") && val == Some("0") {
                return true;
            }
        }
    }
    false
}

/// WireGuard endpoints can be inbound listeners. Core health currently exposes their
/// peer handshake under `outbounds`; suppress an outbound-stale warning only when the
/// active config proves the endpoint is inbound-only. If config cannot be read, keep
/// the warning (fail open) rather than silently suppressing a real outbound failure.
fn json_value_references_tag(value: Option<&Value>, tag: &str) -> bool {
    match value {
        Some(Value::String(value)) => value == tag,
        Some(Value::Array(values)) => values.iter().any(|value| value.as_str() == Some(tag)),
        _ => false,
    }
}

/// Search nested config objects for a tag-valued reference field. This deliberately
/// scans all supported dialer locations: outbounds, endpoints, DNS servers, NTP,
/// HTTP clients, and inbound detours. A conservative match keeps the
/// outbound warning rather than suppressing it incorrectly.
fn json_tree_references_tag(value: Option<&Value>, field: &str, tag: &str) -> bool {
    match value {
        Some(Value::Object(object)) => object.iter().any(|(key, value)| {
            (key == field && json_value_references_tag(Some(value), tag))
                || json_tree_references_tag(Some(value), field, tag)
        }),
        Some(Value::Array(values)) => values
            .iter()
            .any(|value| json_tree_references_tag(Some(value), field, tag)),
        _ => false,
    }
}

fn inbound_only_wireguard_endpoint_tags(config: &Value) -> Vec<String> {
    let endpoints = config
        .get("endpoints")
        .or_else(|| config.get("upstreams"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if endpoints.is_empty() {
        return Vec::new();
    }
    let outbounds = config
        .get("outbounds")
        .or_else(|| config.get("upstreams"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let outbounds_container = config.get("outbounds").or_else(|| config.get("upstreams"));
    let route = config.get("route").or_else(|| config.get("routing"));
    let rules = route.and_then(|route| route.get("rules"));
    let final_outbound =
        route.and_then(|route| route.get("final").or_else(|| route.get("default")));

    endpoints
        .iter()
        .filter_map(|endpoint| {
            let ty = endpoint.get("type").and_then(Value::as_str).unwrap_or("");
            if ty != "wireguard" && ty != "awg" {
                return None;
            }
            let is_endpoint_shape = config.get("endpoints").is_some()
                || endpoint.get("peers").is_some()
                || endpoint.get("address").is_some()
                || endpoint.get("local_address").is_some()
                || endpoint.get("private_key").is_some();
            if !is_endpoint_shape {
                return None;
            }
            let tag = endpoint
                .get("tag")
                .or_else(|| endpoint.get("id"))
                .and_then(Value::as_str)?;
            if tag.is_empty() {
                return None;
            }

            let direct_outbound = outbounds.iter().any(|outbound| {
                !outbound
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|k| k == "wireguard" || k == "awg")
                    && outbound
                        .get("tag")
                        .or_else(|| outbound.get("id"))
                        .and_then(Value::as_str)
                        == Some(tag)
            });
            let selector_member = json_tree_references_tag(outbounds_container, "outbounds", tag)
                || json_tree_references_tag(outbounds_container, "members", tag);
            let route_outbound = json_tree_references_tag(rules, "outbound", tag)
                || rules.and_then(Value::as_array).is_some_and(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .any(|s| s.split_once("->").is_some_and(|(_, rhs)| rhs.trim() == tag))
                });
            let final_outbound = json_value_references_tag(final_outbound, tag);
            let route_inbound = json_tree_references_tag(rules, "inbound", tag)
                || json_tree_references_tag(rules, "listener", tag)
                || rules.and_then(Value::as_array).is_some_and(|arr| {
                    arr.iter().filter_map(Value::as_str).any(|s| {
                        let lhs = s.split_once("->").map(|(l, _)| l).unwrap_or(s);
                        lhs.split('&').any(|cond| {
                            let tok = cond.trim();
                            tok.strip_prefix("inbound:")
                                .or_else(|| tok.strip_prefix("listener:"))
                                .is_some_and(|list| list.split(',').any(|t| t.trim() == tag))
                        })
                    })
                });
            let detour_reference = json_tree_references_tag(Some(config), "detour", tag);

            (route_inbound
                && !direct_outbound
                && !selector_member
                && !route_outbound
                && !final_outbound
                && !detour_reference)
                .then(|| tag.to_string())
        })
        .collect()
}

fn parse_core_config_doc(raw: &str) -> Option<Value> {
    let trimmed = raw.trim_start_matches('\u{FEFF}').trim_start();
    if trimmed.starts_with('{') {
        serde_json::from_str::<Value>(trimmed).ok()
    } else {
        crate::yaml_codec::parse_yaml(raw).ok()
    }
}

fn read_inbound_only_wireguard_endpoint_tags(config_path: &str) -> Vec<String> {
    let resolved = first_existing_runtime_core_config_path(config_path);
    let Ok(raw) = std::fs::read_to_string(&resolved) else {
        return Vec::new();
    };
    let Some(config) = parse_core_config_doc(&raw) else {
        return Vec::new();
    };
    inbound_only_wireguard_endpoint_tags(&config)
}

/// Selector/URLTest group tag -> member tags from the compiled core config.
/// Used to tell selector-pool members apart from standalone outbounds so dead
/// unselected pool members aggregate instead of flooding the report.
fn read_selector_group_membership(config_path: &str) -> BTreeMap<String, Vec<String>> {
    let resolved = first_existing_runtime_core_config_path(config_path);
    let Ok(raw) = std::fs::read_to_string(&resolved) else {
        return BTreeMap::new();
    };
    let Some(config) = parse_core_config_doc(&raw) else {
        return BTreeMap::new();
    };
    let Some(outbounds) = config
        .get("outbounds")
        .or_else(|| config.get("upstreams"))
        .and_then(Value::as_array)
    else {
        return BTreeMap::new();
    };
    let mut groups = BTreeMap::new();
    for ob in outbounds {
        let kind = ob.get("type").and_then(Value::as_str).unwrap_or("");
        if !kind.eq_ignore_ascii_case("selector")
            && !kind.eq_ignore_ascii_case("select")
            && !kind.eq_ignore_ascii_case("urltest")
            && !kind.eq_ignore_ascii_case("auto")
            && !kind.eq_ignore_ascii_case("fallback")
            && !kind.eq_ignore_ascii_case("balance")
            && !kind.eq_ignore_ascii_case("priority")
        {
            continue;
        }
        let Some(tag) = ob
            .get("tag")
            .or_else(|| ob.get("id"))
            .and_then(Value::as_str)
        else {
            continue;
        };
        let Some(members) = ob
            .get("outbounds")
            .or_else(|| ob.get("members"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        let list: Vec<String> = members
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
        if !list.is_empty() {
            groups.insert(tag.to_string(), list);
        }
    }
    groups
}

/// Tags currently selected by selector/URLTest groups: each group's `selected`
/// chain is followed to its leaf (at most 8 hops, matching the runtime), plus
/// the store-level `active_selected_tag` of every section.
fn collect_active_outbound_tags(
    health_val: Option<&Value>,
    live_outbounds: &[crate::store::OutboundHealthEntry],
    d: &RouterStoreData,
) -> HashSet<String> {
    let mut selected_by_group: HashMap<String, String> = HashMap::new();
    if let Some(outbounds) = health_val
        .and_then(|h| h.get("outbounds"))
        .and_then(Value::as_array)
    {
        for o in outbounds {
            if let (Some(tag), Some(sel)) = (
                o.get("tag").and_then(Value::as_str),
                o.get("selected").and_then(Value::as_str),
            ) && !tag.is_empty()
                && !sel.is_empty()
            {
                selected_by_group.insert(tag.to_string(), sel.to_string());
            }
        }
    } else {
        for o in live_outbounds {
            if let Some(sel) = o.selected.as_deref()
                && !o.tag.is_empty()
                && !sel.is_empty()
            {
                selected_by_group.insert(o.tag.clone(), sel.to_string());
            }
        }
    }
    let resolve_leaf = |start: &str| -> String {
        let mut cur = start.to_string();
        for _ in 0..8 {
            match selected_by_group.get(&cur) {
                Some(next) if next != &cur => cur = next.clone(),
                _ => break,
            }
        }
        cur
    };
    let mut active: HashSet<String> = HashSet::new();
    for start in selected_by_group.values() {
        active.insert(resolve_leaf(start));
    }
    for sec in &d.sections {
        let tag = sec.active_selected_tag.trim();
        if !tag.is_empty() {
            active.insert(resolve_leaf(tag));
        }
    }
    active
}

/// Sum the cumulative counters for upstreams with a recent error. Core's
/// last-seen timestamp also advances on failed queries.
fn dns_upstream_error_total(servers: &[Value], now: i64) -> u64 {
    const RECENT_ERROR_WINDOW_SECS: i64 = 10 * 60;

    servers
        .iter()
        .map(|server| {
            let total = server
                .get("errors_total")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            if total == 0 {
                return 0;
            }

            let Some(last_error) = server
                .get("last_error_unix")
                .and_then(Value::as_i64)
                .filter(|timestamp| *timestamp > 0)
            else {
                // Older Core builds may not expose timestamps; preserve the
                // previous cumulative-counter behavior for compatibility.
                return total;
            };

            if last_error > now || now.saturating_sub(last_error) > RECENT_ERROR_WINDOW_SECS {
                return 0;
            }

            total
        })
        .fold(0, u64::saturating_add)
}

#[inline(never)]
#[cfg_attr(not(test), allow(dead_code))]
#[allow(clippy::too_many_arguments)]
fn assemble_doctor_report(
    state: &Arc<AppState>,
    d: &RouterStoreData,
    live: &crate::store::LiveTelemetry,
    resolved_bin_path: Option<&str>,
    health_val: Option<Value>,
    anomalies_val: Option<Value>,
    flight_val: Option<Value>,
    failover_val: Option<Value>,
    odhcpd_present: bool,
    dhcp_raw: &str,
    fw4_guard_ok: bool,
) -> DoctorReport {
    let pctx = PlatformDoctorContext::detect_live();
    assemble_doctor_report_with_platform(
        state,
        d,
        live,
        resolved_bin_path,
        health_val,
        anomalies_val,
        flight_val,
        failover_val,
        odhcpd_present,
        dhcp_raw,
        fw4_guard_ok,
        false,
        &pctx,
    )
}

fn keenetic_hardware_ppe_suspected() -> Option<bool> {
    #[cfg(target_os = "linux")]
    {
        for p in [
            "/proc/hwnat",
            "/proc/ppe",
            "/sys/kernel/debug/hnat/hnat_version",
            "/sys/kernel/debug/hnat/all_entry",
        ] {
            if let Ok(raw) = std::fs::read_to_string(p) {
                let lc = raw.to_ascii_lowercase();
                if lc.contains("disable") || lc.contains("ppe=0") || lc.trim() == "0" {
                    return Some(false);
                }
                if lc.contains("enable") || lc.contains("ppe=1") {
                    return Some(true);
                }
            }
        }
        if let Ok(mods) = std::fs::read_to_string("/proc/modules") {
            let has_ppe_mod = mods.lines().any(|line| {
                let name = line.split_whitespace().next().unwrap_or("");
                matches!(
                    name,
                    "hw_nat" | "mtk_hnat" | "ppe" | "fast_classifier" | "shortcut_fe"
                )
            });
            if has_ppe_mod {
                return Some(true);
            }
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
fn parse_fastnat_proc_value(raw: &str) -> Option<bool> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed != "0")
    }
}

fn keenetic_fastnat_enabled() -> Option<bool> {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/sys/net/ipv4/netfilter/ip_conntrack_fastnat")
            .ok()
            .and_then(|raw| parse_fastnat_proc_value(&raw))
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

fn running_deleted_binary() -> bool {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_link("/proc/self/exe")
            .map(|p| p.to_string_lossy().ends_with(" (deleted)"))
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

fn append_fastnat_and_deleted_binary_findings(
    is_entware: bool,
    proxy_mode: &str,
    fastnat_enabled: Option<bool>,
    deleted_bin: bool,
    en: bool,
    findings: &mut Vec<DoctorFinding>,
) {
    if is_entware && proxy_mode.eq_ignore_ascii_case("tun") && fastnat_enabled == Some(true) {
        findings.push(DoctorFinding {
            id: "keenetic_fastnat_tun_conflict".to_string(),
            severity: "warning".to_string(),
            subsystem: "firewall".to_string(),
            title: if en {
                "Keenetic FastNAT is enabled in TUN mode (may break port forwarding)"
            } else {
                "На Keenetic включён FastNAT в режиме TUN (может нарушать проброс портов)"
            }
            .to_string(),
            detail: if en {
                "Kernel parameter ip_conntrack_fastnat=1 bypasses Netfilter conntrack/mangle rules after initial packets, causing WAN->LAN port-forwarded replies to enter tun0 instead of WAN. Disable FastNAT via Keenetic CLI: `system set net.ipv4.netfilter.ip_conntrack_fastnat 0` then `system configuration save`."
            } else {
                "Параметр ядра ip_conntrack_fastnat=1 переводит уже открытые соединения в ускоренный путь мимо цепочек mangle Netfilter, из-за чего ответные пакеты проброса портов (WAN->LAN) уходят в tun0 вместо WAN. Отключите FastNAT в Keenetic CLI: `system set net.ipv4.netfilter.ip_conntrack_fastnat 0` и сохраните `system configuration save`."
            }
            .to_string(),
            ..Default::default()
        });
    }
    if deleted_bin {
        let restart_cmd = if is_entware {
            "/opt/etc/init.d/S99tachyon restart"
        } else {
            "/etc/init.d/tachyon restart"
        };
        findings.push(DoctorFinding {
            id: "stale_deleted_binary".to_string(),
            severity: "warning".to_string(),
            subsystem: "service".to_string(),
            title: if en {
                "Tachyon daemon is still running an old replaced binary"
            } else {
                "Служба Tachyon продолжает работать на старом удалённом бинарнике"
            }
            .to_string(),
            detail: if en {
                format!(
                    "/proc/self/exe points to a removed executable after upgrade. Restart the service to apply the new binary: `{restart_cmd}`."
                )
            } else {
                format!(
                    "/proc/self/exe указывает на удалённый исполняемый файл после обновления. Перезапустите службу для применения новой версии: `{restart_cmd}`."
                )
            },
            quick_fix_id: "restart_tachyon_daemon".to_string(),
            quick_fix_label: if en {
                "Restart Tachyon daemon".to_string()
            } else {
                "Перезапустить службу Tachyon".to_string()
            },
            ..Default::default()
        });
    }
}

fn append_ip_symlink_busybox_finding(
    clobbered: Option<(&str, &str)>,
    en: bool,
    findings: &mut Vec<DoctorFinding>,
) {
    let Some((symlink_path, real_bin)) = clobbered else {
        return;
    };
    findings.push(DoctorFinding {
        id: "ip_symlink_busybox".to_string(),
        severity: "warning".to_string(),
        subsystem: "routing".to_string(),
        title: if en {
            "BusyBox overwrote /sbin/ip symlink (ip-full still installed)"
        } else {
            "BusyBox перезаписал ссылку /sbin/ip (ip-full остался установлен)"
        }
        .to_string(),
        detail: if en {
            format!(
                "`{symlink_path}` currently points to BusyBox while `{real_bin}` is installed (a known OpenWrt busybox upgrade issue). Tachyon invokes `{real_bin}` directly so TProxy routing stays active, but restoring the symlink is recommended for other scripts: `ln -sf {real_bin} {symlink_path}`."
            )
        } else {
            format!(
                "Ссылка `{symlink_path}` сейчас указывает на BusyBox, хотя `{real_bin}` установлен (известная проблема после обновления пакета busybox в OpenWrt). Tachyon автоматически вызывает `{real_bin}` напрямую, поэтому маршрутизация TProxy продолжает работать, но для остальных скриптов системы рекомендуется восстановить ссылку: `ln -sf {real_bin} {symlink_path}`."
            )
        },
        quick_fix_id: "fix_ip_symlink".to_string(),
        quick_fix_label: if en {
            "Restore /sbin/ip symlink".to_string()
        } else {
            "Восстановить ссылку /sbin/ip".to_string()
        },
        ..Default::default()
    });
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn assemble_doctor_report_with_platform(
    state: &Arc<AppState>,
    d: &RouterStoreData,
    live: &crate::store::LiveTelemetry,
    resolved_bin_path: Option<&str>,
    health_val: Option<Value>,
    anomalies_val: Option<Value>,
    flight_val: Option<Value>,
    failover_val: Option<Value>,
    odhcpd_present: bool,
    dhcp_raw: &str,
    fw4_guard_ok: bool,
    legacy_notrack_active: bool,
    pctx: &PlatformDoctorContext,
) -> DoctorReport {
    let live_snapshot = DoctorLiveSnapshot::from(live);
    assemble_doctor_report_with_platform_snapshot(
        state,
        d,
        d.balancers.len(),
        &live_snapshot,
        resolved_bin_path,
        health_val,
        anomalies_val,
        flight_val,
        failover_val,
        odhcpd_present,
        dhcp_raw,
        fw4_guard_ok,
        legacy_notrack_active,
        pctx,
        None,
        None,
    )
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn assemble_doctor_report_with_platform_snapshot(
    state: &Arc<AppState>,
    d: &RouterStoreData,
    balancers_count: usize,
    live: &DoctorLiveSnapshot,
    resolved_bin_path: Option<&str>,
    health_val: Option<Value>,
    anomalies_val: Option<Value>,
    flight_val: Option<Value>,
    failover_val: Option<Value>,
    odhcpd_present: bool,
    dhcp_raw: &str,
    fw4_guard_ok: bool,
    legacy_notrack_active: bool,
    pctx: &PlatformDoctorContext,
    dnsmasq_cascade_override: Option<&net_stack::DnsmasqCascadeStatus>,
    iptables_check: Option<&crate::net_stack_iptables::IptablesActiveCheck>,
) -> DoctorReport {
    #[cfg(feature = "monitoring-full")]
    {
        assemble_doctor_report_with_dns_path_and_quic(
            state,
            d,
            balancers_count,
            live,
            resolved_bin_path,
            health_val,
            anomalies_val,
            flight_val,
            failover_val,
            odhcpd_present,
            dhcp_raw,
            fw4_guard_ok,
            legacy_notrack_active,
            pctx,
            dnsmasq_cascade_override,
            iptables_check,
            None,
            None,
        )
    }
    #[cfg(not(feature = "monitoring-full"))]
    assemble_doctor_report_core(
        state,
        d,
        balancers_count,
        live,
        resolved_bin_path,
        health_val,
        anomalies_val,
        flight_val,
        failover_val,
        odhcpd_present,
        dhcp_raw,
        fw4_guard_ok,
        legacy_notrack_active,
        pctx,
        dnsmasq_cascade_override,
        iptables_check,
        None,
    )
}

#[cfg(feature = "monitoring-full")]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn assemble_doctor_report_with_dns_path_and_quic(
    state: &Arc<AppState>,
    d: &RouterStoreData,
    balancers_count: usize,
    live: &DoctorLiveSnapshot,
    resolved_bin_path: Option<&str>,
    health_val: Option<Value>,
    anomalies_val: Option<Value>,
    flight_val: Option<Value>,
    failover_val: Option<Value>,
    odhcpd_present: bool,
    dhcp_raw: &str,
    fw4_guard_ok: bool,
    legacy_notrack_active: bool,
    pctx: &PlatformDoctorContext,
    dnsmasq_cascade_override: Option<&net_stack::DnsmasqCascadeStatus>,
    iptables_check: Option<&crate::net_stack_iptables::IptablesActiveCheck>,
    dns_path_opt: Option<&crate::dns_doctor::DnsPathReport>,
    quic_audit_opt: Option<&QuicConfigAuditSnapshot>,
) -> DoctorReport {
    assemble_doctor_report_core(
        state,
        d,
        balancers_count,
        live,
        resolved_bin_path,
        health_val,
        anomalies_val,
        flight_val,
        failover_val,
        odhcpd_present,
        dhcp_raw,
        fw4_guard_ok,
        legacy_notrack_active,
        pctx,
        dnsmasq_cascade_override,
        iptables_check,
        quic_audit_opt,
        dns_path_opt,
    )
}

struct DoctorEvalCtx<'a> {
    state: &'a Arc<AppState>,
    d: &'a RouterStoreData,
    live: &'a DoctorLiveSnapshot,
    resolved_bin_path: Option<&'a str>,
    health_val: Option<&'a Value>,
    anomalies_val: Option<&'a Value>,
    flight_val: Option<&'a Value>,
    failover_val: Option<&'a Value>,
    odhcpd_present: bool,
    dhcp_raw: &'a str,
    fw4_guard_ok: bool,
    legacy_notrack_active: bool,
    pctx: &'a PlatformDoctorContext,
    dnsmasq_cascade_override: Option<&'a net_stack::DnsmasqCascadeStatus>,
    iptables_check: Option<&'a crate::net_stack_iptables::IptablesActiveCheck>,
    quic_audit: &'a QuicConfigAuditSnapshot,
    #[cfg(feature = "monitoring-full")]
    dns_path_opt: Option<&'a crate::dns_doctor::DnsPathReport>,
    inbound_only_wireguard_tags: &'a [String],
    is_entware: bool,
    is_iptables: bool,
    effective_nft_table_active: bool,
    dns_probe_addr: std::net::SocketAddr,
    en: bool,
    core_bin_path: &'a str,
    proxy_mode: &'a str,
    smart_queue: bool,
    bootstrap_dns_empty: bool,
    fakeip_enabled: bool,
    enable_watchdog: bool,
    enabled_sections: usize,
    total_sections: usize,
    empty_subs: &'a [(String, String)],
    sources_len: usize,
    balancers_len: usize,
    total_servers: usize,
    enabled_servers: usize,
    sys: &'a sys_info::HostSysInfo,
    checks_total: usize,
}

struct DoctorSec1To4 {
    bin_check_res: Result<(), String>,
    config_drift: bool,
    fw_rules_missing: bool,
    iptables_failure_summary: Option<String>,
}

struct DoctorSec5To6 {
    dns_upstream_warning: bool,
    fip_used: u64,
    fip_cap: u64,
    fip_evictions: u64,
}

struct DoctorSec7To9<'a> {
    pressure: &'a str,
    fd_open: u64,
    fd_limit: u64,
    nat_evictions: u64,
    cap_drops: u64,
    anom_hosts: Vec<Value>,
}

struct DoctorSec10To11b {
    offload_any: bool,
    flow_offload_sqm_conflict: bool,
    flow_offload_guard_missing: bool,
    odhcpd_ok: bool,
    odhcpd_detail: String,
    resolv_ok: bool,
    dnsmasq_cascade_ok: bool,
    dnsmasq_cascade_reason: Option<&'static str>,
}

struct DoctorSummary<'a> {
    root_causes: Vec<String>,
    checks_passed: usize,
    healthy: bool,
    pipeline_nodes: Vec<Value>,
    summary: String,
    fakeip_v4_doc: &'a str,
    wan_status: &'static str,
    dns_status: &'static str,
    outbounds_bad: bool,
    resources_bad: bool,
    failover_backup: bool,
}

#[inline(never)]
fn doctor_check_core_and_firewall(
    ctx: &DoctorEvalCtx<'_>,
    findings: &mut Vec<DoctorFinding>,
) -> DoctorSec1To4 {
    let state = ctx.state;
    let live = ctx.live;
    let resolved_bin_path = ctx.resolved_bin_path;
    let health_val = ctx.health_val;
    let iptables_check = ctx.iptables_check;
    let is_iptables = ctx.is_iptables;
    let effective_nft_table_active = ctx.effective_nft_table_active;
    let en = ctx.en;
    let core_bin_path = ctx.core_bin_path.to_string();
    let proxy_mode = ctx.proxy_mode.to_string();
    let enabled_servers = ctx.enabled_servers;
    if crate::store::HAS_SERVER_INBOUNDS
        && enabled_servers > 0
        && live.core_running
        && live.core_edition == "light"
    {
        findings.push(DoctorFinding {
            id: "core_edition_mismatch".to_string(),
            severity: "warning".to_string(),
            subsystem: "core".to_string(),
            title: if en {
                "tachyon-core Light cannot host inbound servers".to_string()
            } else {
                "Установлено ядро tachyon-core Light — серверные инбаунды недоступны".to_string()
            },
            detail: if en {
                format!(
                    "{enabled_servers} inbound server(s) are enabled in config, but running tachyon-core edition is light."
                )
            } else {
                format!(
                    "В конфигурации включены входящие серверы ({enabled_servers}), но запущено ядро tachyon-core редакции light. Переключите ядро на full."
                )
            },
            quick_fix_id: "switch_core_full".to_string(),
            quick_fix_label: if en {
                "Switch tachyon-core to Full".to_string()
            } else {
                "Переключить tachyon-core на Full".to_string()
            },
            evidence: json!({
                "core_edition": live.core_edition,
                "enabled_servers": enabled_servers,
            }),
            ..Default::default()
        });
    }

    let eff_bin_path = resolved_bin_path
        .filter(|s| !s.is_empty())
        .unwrap_or(core_bin_path.as_str());
    let bin_check_res = if !eff_bin_path.is_empty() && Path::new(eff_bin_path).exists() {
        watchdog::check_core_binary_integrity(Path::new(eff_bin_path))
    } else if !live.core_binary_ok && !live.core_binary_error.is_empty() {
        Err(live.core_binary_error.clone())
    } else {
        Ok(())
    };
    if let Err(err) = &bin_check_res {
        findings.push(DoctorFinding {
            id: "core_binary_corrupt".to_string(),
            severity: "critical".to_string(),
            subsystem: "binary".to_string(),
            title: "Бинарный файл tachyon-core повреждён или заменён скриптом".to_string(),
            detail: err.clone(),
            quick_fix_id: "rollback_core_binary".to_string(),
            quick_fix_label: "Откатить бинарник ядра".to_string(),
            evidence: json!({ "path": eff_bin_path, "error": err }),
            ..Default::default()
        });
    }

    // 1. Core process liveness, unresponsive PID deadlock, duplicate processes
    if !live.core_running && health_val.is_none() {
        findings.push(DoctorFinding {
            id: "core_stopped".to_string(),
            severity: "critical".to_string(),
            subsystem: "core".to_string(),
            title: if en {
                "tachyon-core process is not running"
            } else {
                "Процесс tachyon-core не запущен"
            }
            .to_string(),
            detail: if en {
                "Routing core is stopped or not responding."
            } else {
                "Ядро маршрутизации остановлено или не отвечает."
            }
            .to_string(),
            quick_fix_id: "restart_core".to_string(),
            quick_fix_label: if en {
                "Start tachyon-core"
            } else {
                "Запустить tachyon-core"
            }
            .to_string(),
            evidence: json!({
                "core_running": live.core_running,
                "core_pid": live.core_pid,
                "proxy_mode": proxy_mode,
                "health_reachable": false,
            }),
            ..Default::default()
        });
    } else if live.core_running && health_val.is_none() {
        findings.push(DoctorFinding {
            id: "core_unresponsive".to_string(),
            severity: "critical".to_string(),
            subsystem: "core".to_string(),
            title: if en {
                "tachyon-core process is running but API is unresponsive"
            } else {
                "Процесс tachyon-core запущен, но /tachyon/health не отвечает"
            }
            .to_string(),
            detail: if en {
                "Core PID is alive, yet its control API failed to respond (possible deadlock or hang)."
            } else {
                "Процесс ядра жив по PID, но управляющий API не отвечает (возможное зависание)."
            }
            .to_string(),
            quick_fix_id: "restart_core".to_string(),
            quick_fix_label: if en {
                "Restart tachyon-core"
            } else {
                "Перезапустить tachyon-core"
            }
            .to_string(),
            evidence: json!({
                "core_running": live.core_running,
                "core_pid": live.core_pid,
                "health_reachable": false,
            }),
            ..Default::default()
        });
    }
    let dup_core_count = crate::sys_info::count_running_processes_by_name("tachyon-core");
    if dup_core_count > 1 {
        findings.push(DoctorFinding {
            id: "core_duplicate_process".to_string(),
            severity: "critical".to_string(),
            subsystem: "core".to_string(),
            title: if en {
                format!("Multiple tachyon-core processes running ({dup_core_count})")
            } else {
                format!("Обнаружено несколько процессов tachyon-core ({dup_core_count})")
            },
            detail: if en {
                "Duplicate core instances conflict on DNS/TProxy/TUN ports and must be restarted cleanly."
            } else {
                "Дублирующиеся экземпляры ядра конфликтуют за порты DNS/TProxy/TUN; требуется чистый перезапуск."
            }
            .to_string(),
            quick_fix_id: "restart_core".to_string(),
            quick_fix_label: if en {
                "Restart tachyon-core"
            } else {
                "Перезапустить tachyon-core"
            }
            .to_string(),
            evidence: json!({ "count": dup_core_count }),
            ..Default::default()
        });
    }

    // 1b. Config digest drift check (reconciled by watchdog::detect_config_drift;
    // do not compare incompatible core /config-state digest formats directly).
    let applied_digest = health_val
        .as_ref()
        .and_then(|h| h.pointer("/config_state/digest"))
        .and_then(Value::as_str)
        .unwrap_or(&live.applied_config_digest)
        .to_string();
    let config_drift = live.config_drift;
    if config_drift {
        findings.push(DoctorFinding {
            id: "config_drift".to_string(),
            severity: "warning".to_string(),
            subsystem: "config_sync".to_string(),
            title: "Рассинхронизация конфигурации ядра (config_drift)".to_string(),
            detail: "Применённый digest в памяти tachyon-core отличается от актуальной конфигурации хранилища.".to_string(),
            quick_fix_id: "hot_reload_core".to_string(),
            quick_fix_label: "Выполнить Hot-Reload ядра".to_string(),
            evidence: json!({
                "desired": live.desired_config_digest,
                "applied": applied_digest,
            }),
            ..Default::default()
        });
    }

    // 1c. Quarantined / isolated settings reported at startup/reload (`section-errors.json`)
    let section_errors = crate::core_mgr::CoreManager::read_section_errors();
    if !section_errors.is_empty() {
        let keys: Vec<String> = section_errors.keys().cloned().collect();
        let summary_lines: Vec<String> = section_errors
            .iter()
            .take(5)
            .map(|(k, v)| format!("[{k}] {v}"))
            .collect();
        let severity = if section_errors.contains_key("_core_runtime") {
            "critical"
        } else {
            "warning"
        };
        let runtime_quarantined = section_errors.contains_key("_core_runtime");
        let lkg_available = state.lkg_path.exists();
        findings.push(DoctorFinding {
            id: "config_quarantine".to_string(),
            severity: severity.to_string(),
            subsystem: "config_quarantine".to_string(),
            title: if en {
                format!(
                    "Faulty configuration settings were isolated ({})",
                    section_errors.len()
                )
            } else {
                format!(
                    "Обнаружены и изолированы проблемные настройки ({})",
                    section_errors.len()
                )
            },
            detail: if runtime_quarantined && lkg_available {
                format!(
                    "{} ({}: rollback_known_good)",
                    summary_lines.join(" | "),
                    if en {
                        "recommended quick fix"
                    } else {
                        "рекомендуемый откат"
                    }
                )
            } else {
                summary_lines.join(" | ")
            },
            quick_fix_id: if runtime_quarantined && lkg_available {
                "rollback_known_good"
            } else {
                "hot_reload_core"
            }
            .to_string(),
            quick_fix_label: if runtime_quarantined && lkg_available {
                if en {
                    "Rollback to Last Known Good (rollback_known_good)"
                } else {
                    "Откатиться к рабочей конфигурации (rollback_known_good)"
                }
            } else if en {
                "Re-apply configuration"
            } else {
                "Повторно применить конфигурацию"
            }
            .to_string(),
            evidence: json!({
                "count": section_errors.len(),
                "keys": keys,
                "errors": section_errors,
            }),
            ..Default::default()
        });
    }

    if let Some(ref warn_msg) = live.last_store_recovery_warning {
        findings.push(DoctorFinding {
            id: "store_recovered_from_lkg".to_string(),
            severity: "warning".to_string(),
            subsystem: "store".to_string(),
            title: if en {
                "Store fell back to known_good snapshot"
            } else {
                "Хранилище восстановлено из резервной копии known_good"
            }
            .to_string(),
            detail: warn_msg.clone(),
            quick_fix_id: "ack_store_recovery".to_string(),
            quick_fix_label: if en {
                "Acknowledge warning".to_string()
            } else {
                "Подтвердить предупреждение".to_string()
            },
            ..Default::default()
        });
    }

    // 2. WAN reachability (real TCP connect check state, never hardcoded)
    if !live.wan_healthy && (live.wan_fail_streak > 0 || live.wan_probe_ms > 0) {
        findings.push(DoctorFinding {
            id: "wan_down".to_string(),
            severity: "critical".to_string(),
            subsystem: "wan".to_string(),
            title: "Внешний канал WAN недоступен".to_string(),
            detail: format!(
                "Прямые TCP-пробы до внешних шлюзов не проходят (серия отказов: {}).",
                live.wan_fail_streak
            ),
            quick_fix_id: "fix_wan_interface".to_string(),
            quick_fix_label: "Проверить шлюз WAN".to_string(),
            evidence: json!({ "fail_streak": live.wan_fail_streak, "probe_ms": live.wan_probe_ms }),
            ..Default::default()
        });
    }

    // 3. System clock sanity check (critical for TLS 1.3 & REALITY)
    if unix_now_secs() < 1_700_000_000 {
        findings.push(DoctorFinding {
            id: "clock_skew".to_string(),
            severity: "critical".to_string(),
            subsystem: "time".to_string(),
            title: "Системное время роутера сбито".to_string(),
            detail: "Некорректные часы нарушают проверку сертификатов TLS 1.3 и VLESS REALITY."
                .to_string(),
            quick_fix_id: "fix_system_time".to_string(),
            quick_fix_label: "Синхронизировать NTP".to_string(),
            ..Default::default()
        });
    }

    // 4. Firewall interception rules check (nftables / iptables)
    let fw_rules_missing = if is_iptables {
        proxy_mode != "socks" && !effective_nft_table_active
    } else {
        matches!(proxy_mode.as_str(), "tproxy" | "ebpf") && !effective_nft_table_active
    };
    let iptables_failure_summary = iptables_check.and_then(|chk| {
        let mut parts = Vec::new();
        if !chk.missing.is_empty() {
            parts.push(if en {
                format!("Missing: {}", chk.missing.join(", "))
            } else {
                format!("Отсутствуют: {}", chk.missing.join(", "))
            });
        }
        if !chk.errors.is_empty() {
            parts.push(if en {
                format!("Check errors: {}", chk.errors.join("; "))
            } else {
                format!("Ошибки проверки: {}", chk.errors.join("; "))
            });
        }
        (!parts.is_empty()).then(|| parts.join(". "))
    });
    if fw_rules_missing {
        let detail = if is_iptables {
            match iptables_failure_summary {
                Some(ref summary) => {
                    if en {
                        format!("iptables/ipset routing chains are incomplete or inactive. {summary}.")
                    } else {
                        format!("Цепочки iptables/ipset неполны или не активны в ядре Linux. {summary}.")
                    }
                }
                None => {
                    if en {
                        "iptables/ipset routing chains are not loaded in the kernel (may have been flushed by router firmware)."
                    } else {
                        "Цепочки iptables/ipset не загружены в ядро Linux (возможно, сброшены прошивкой роутера)."
                    }
                    .to_string()
                }
            }
        } else if en {
            "Transparent TProxy interception rules are not loaded in the Linux kernel.".to_string()
        } else {
            "Правила перехвата TProxy не загружены в ядро Linux.".to_string()
        };
        let evidence = if let Some(chk) = iptables_check {
            json!({
                "nft_table_active": effective_nft_table_active,
                "proxy_mode": proxy_mode,
                "firewall_backend": if is_iptables { "iptables" } else { "nftables" },
                "ipv4_ok": chk.ipv4_ok,
                "ipv6_ok": chk.ipv6_ok,
                "ipv6_checked": chk.ipv6_checked,
                "iptables_bin": chk.iptables_bin,
                "ip6tables_bin": chk.ip6tables_bin,
                "missing": chk.missing,
                "errors": chk.errors,
            })
        } else {
            json!({
                "nft_table_active": effective_nft_table_active,
                "proxy_mode": proxy_mode,
                "firewall_backend": if is_iptables { "iptables" } else { "nftables" },
            })
        };
        findings.push(DoctorFinding {
            id: "nft_missing".to_string(),
            severity: "warning".to_string(),
            subsystem: "nftables".to_string(),
            title: if is_iptables {
                if en {
                    "iptables TACHYON chains are inactive"
                } else {
                    "Цепочки iptables TACHYON не активны"
                }
            } else if en {
                "nftables table inet TachyonTable is inactive"
            } else {
                "Таблица nftables inet TachyonTable не активна"
            }
            .to_string(),
            detail,
            quick_fix_id: if is_iptables {
                "reconcile_firewall".to_string()
            } else {
                "reconcile_nftables".to_string()
            },
            quick_fix_label: if en {
                "Restore network stack"
            } else {
                "Восстановить сетевой стек"
            }
            .to_string(),
            evidence,
            ..Default::default()
        });
    }

    DoctorSec1To4 {
        bin_check_res,
        config_drift,
        fw_rules_missing,
        iptables_failure_summary,
    }
}

#[inline(never)]
fn doctor_check_dns_and_sections(
    ctx: &DoctorEvalCtx<'_>,
    findings: &mut Vec<DoctorFinding>,
) -> DoctorSec5To6 {
    let d = ctx.d;
    let live = ctx.live;
    let health_val = ctx.health_val;
    #[cfg(feature = "monitoring-full")]
    let dns_path_opt = ctx.dns_path_opt;
    let dns_probe_addr = ctx.dns_probe_addr;
    let en = ctx.en;
    let bootstrap_dns_empty = ctx.bootstrap_dns_empty;
    #[allow(unused_variables)]
    let fakeip_enabled = ctx.fakeip_enabled;
    let enabled_sections = ctx.enabled_sections;
    // 5. DNS pipeline checks
    if bootstrap_dns_empty {
        findings.push(DoctorFinding {
            id: "bootstrap_dns_empty".to_string(),
            severity: "warning".to_string(),
            subsystem: "dns".to_string(),
            title: if en {
                "Bootstrap DNS is not configured"
            } else {
                "Не задан Bootstrap DNS"
            }
            .to_string(),
            detail: if en {
                "Direct Bootstrap DNS is required to resolve proxy node domains and DoH endpoints."
            } else {
                "Для разрешения доменов узлов и DoH требуется Bootstrap DNS."
            }
            .to_string(),
            quick_fix_id: "fix_bootstrap_dns".to_string(),
            quick_fix_label: if en {
                "Reset Bootstrap DNS"
            } else {
                "Сбросить Bootstrap DNS"
            }
            .to_string(),
            ..Default::default()
        });
    }

    if live.core_running && !live.dns_healthy && live.dns_fail_streak > 0 {
        findings.push(DoctorFinding {
            id: "dns_unhealthy".to_string(),
            severity: "critical".to_string(),
            subsystem: "dns".to_string(),
            title: if en {
                format!("Local DNS resolver {dns_probe_addr} is not responding properly")
            } else {
                format!("Локальный DNS-резолвер {dns_probe_addr} не отвечает корректно")
            },
            detail: format!(
                "UDP A-проба к FakeIP/DNS ядра завершается таймаутом или SERVFAIL (отказов подряд: {}).",
                live.dns_fail_streak
            ),
            quick_fix_id: "flush_core_dns".to_string(),
            quick_fix_label: "Сбросить кэш и апстримы DNS".to_string(),
            evidence: json!({ "dns_probe_ms": live.dns_probe_ms, "fail_streak": live.dns_fail_streak }),
            ..Default::default()
        });
    }

    let dns_up_err = health_val
        .as_ref()
        .and_then(|h| h.pointer("/dns/servers"))
        .and_then(Value::as_array)
        .map(|arr| dns_upstream_error_total(arr, unix_now_secs()))
        .unwrap_or(live.dns_upstream_errors);
    let dns_upstream_warning = dns_up_err >= 5;
    if dns_upstream_warning {
        findings.push(DoctorFinding {
            id: "dns_upstream_errors".to_string(),
            severity: "warning".to_string(),
            subsystem: "dns".to_string(),
            title: format!("Ошибки и таймауты DNS-апстримов ({dns_up_err})"),
            detail: concat!(
                "Учитываются накопительные счётчики апстримов с последней ошибкой за 10 минут. ",
                "Если время ошибки недоступно, учитывается весь накопительный счётчик."
            )
            .to_string(),
            quick_fix_id: "switch_to_doh".to_string(),
            quick_fix_label: "Переключить на DoH".to_string(),
            evidence: json!({ "dns_upstream_errors": dns_up_err }),
            ..Default::default()
        });
    }

    let (fip_used, fip_cap, fip_evictions) = (
        health_val
            .as_ref()
            .and_then(|h| h.pointer("/dns/fakeip/v4_used"))
            .and_then(Value::as_u64)
            .unwrap_or(live.fakeip_v4_used),
        health_val
            .as_ref()
            .and_then(|h| h.pointer("/dns/fakeip/v4_cap"))
            .and_then(Value::as_u64)
            .unwrap_or(live.fakeip_v4_cap),
        health_val
            .as_ref()
            .and_then(|h| h.pointer("/dns/fakeip/evictions"))
            .and_then(Value::as_u64)
            .unwrap_or(live.fakeip_evictions),
    );
    if (fip_cap > 0 && fip_used.saturating_mul(100) / fip_cap >= 85) || fip_evictions > 20 {
        findings.push(DoctorFinding {
            id: "fakeip_saturation".to_string(),
            severity: "warning".to_string(),
            subsystem: "dns".to_string(),
            title: format!(
                "Пул FakeIP перегружен ({fip_used}/{fip_cap}, вытеснений: {fip_evictions})"
            ),
            detail: "Частые вытеснения из FakeIP LRU нарушают маршрутизацию открытых сессий."
                .to_string(),
            quick_fix_id: "trim_core_memory".to_string(),
            quick_fix_label: "Очистить кэши ядра".to_string(),
            evidence: json!({ "used": fip_used, "cap": fip_cap, "evictions": fip_evictions }),
            ..Default::default()
        });
    }

    let fakeip_disabled_domain_sections: Vec<String> = d
        .sections
        .iter()
        .filter(|sec| {
            sec.enabled
                && sec.disable_fakeip
                && !matches!(
                    sec.action.trim().to_ascii_lowercase().as_str(),
                    "dns" | "direct" | "bypass" | "block" | "reject" | "hosts"
                )
        })
        .filter(|sec| {
            let direct_domains = !sec.domains.is_empty()
                || !sec.community_lists.is_empty()
                || !sec.rule_set_urls.is_empty();
            let cond_domains = sec.condition_refs.iter().any(|cid| {
                d.conditions
                    .iter()
                    .find(|c| c.id == *cid && c.enabled)
                    .is_some_and(|c| {
                        !c.domains.is_empty()
                            || !c.user_domains.is_empty()
                            || !c.community_lists.is_empty()
                            || !c.remote_domain_lists.is_empty()
                    })
            });
            direct_domains || cond_domains
        })
        .map(|sec| {
            if !sec.label.trim().is_empty() {
                format!("{} ({})", sec.label.trim(), sec.id)
            } else {
                sec.id.clone()
            }
        })
        .collect();
    if !fakeip_disabled_domain_sections.is_empty() {
        let sec_list = fakeip_disabled_domain_sections.join(", ");
        findings.push(DoctorFinding {
            id: "disable_fakeip_with_domain_rules".to_string(),
            severity: "warning".to_string(),
            subsystem: "dns".to_string(),
            title: if en {
                format!(
                    "FakeIP disabled on domain routing sections ({})",
                    fakeip_disabled_domain_sections.len()
                )
            } else {
                format!(
                    "Отключён FakeIP в секциях с доменными правилами ({})",
                    fakeip_disabled_domain_sections.len()
                )
            },
            detail: if en {
                format!(
                    "Sections [{sec_list}] have disable_fakeip enabled together with domain rules. Without FakeIP, domain matching relies on TLS SNI sniffing and DNS reverse_mapping; connections using ECH, QUIC, or cached client IPs can miss domain rules."
                )
            } else {
                format!(
                    "В секциях [{sec_list}] включён отказ от FakeIP (disable_fakeip) при наличии доменных правил. Без FakeIP сопоставление доменов опирается на SNI и DNS reverse_mapping: при ECH, QUIC или кэшировании IP клиентом часть трафика может уходить мимо правил."
                )
            },
            evidence: json!({ "sections": fakeip_disabled_domain_sections }),
            quick_fix_id: "enable_fakeip_for_domain_sections".to_string(),
            quick_fix_label: if en {
                "Enable FakeIP for domain sections".to_string()
            } else {
                "Включить FakeIP для доменных секций".to_string()
            },
            ..Default::default()
        });
    }

    #[cfg(feature = "monitoring-full")]
    if let Some(dp) = dns_path_opt {
        crate::dns_doctor::append_dns_path_findings(findings, dp, en);
    } else if fakeip_enabled
        && let Some(detail) =
            crate::dns_doctor::check_fakeip_cidr_collision(&d.settings.fakeip_inet4_range)
    {
        findings.push(DoctorFinding {
            id: "dns_fakeip_subnet_collision".to_string(),
            severity: "warning".to_string(),
            subsystem: "dns".to_string(),
            title: if en {
                "FakeIP CIDR overlaps local/private network range".to_string()
            } else {
                "Подсеть FakeIP пересекается с локальным диапазоном".to_string()
            },
            detail,
            quick_fix_id: "fix_fakeip_cidr".to_string(),
            quick_fix_label: if en {
                "Select non-overlapping FakeIP CIDR".to_string()
            } else {
                "Подобрать неконфликтный диапазон FakeIP".to_string()
            },
            ..Default::default()
        });
    }

    // 6. Active routing sections & local .trs rule-set check
    if enabled_sections == 0 {
        findings.push(DoctorFinding {
            id: "no_active_sections".to_string(),
            severity: "info".to_string(),
            subsystem: "routing".to_string(),
            title: if en {
                "No active routing sections"
            } else {
                "Нет активных секций маршрутизации"
            }
            .to_string(),
            detail: if en {
                "All traffic is currently routed directly."
            } else {
                "Весь трафик сейчас направляется напрямую (direct)."
            }
            .to_string(),
            quick_fix_id: "enable_default_desync".to_string(),
            quick_fix_label: if en {
                "Enable sections"
            } else {
                "Включить секции"
            }
            .to_string(),
            ..Default::default()
        });
    }

    DoctorSec5To6 {
        dns_upstream_warning,
        fip_used,
        fip_cap,
        fip_evictions,
    }
}

#[inline(never)]
fn doctor_check_resources_and_outbounds<'a>(
    ctx: &DoctorEvalCtx<'a>,
    findings: &mut Vec<DoctorFinding>,
) -> DoctorSec7To9<'a> {
    #[allow(unused_variables)]
    let state = ctx.state;
    let d = ctx.d;
    let live = ctx.live;
    let health_val = ctx.health_val;
    let anomalies_val = ctx.anomalies_val;
    let failover_val = ctx.failover_val;
    let quic_audit = ctx.quic_audit;
    let inbound_only_wireguard_tags = ctx.inbound_only_wireguard_tags;
    let en = ctx.en;
    let empty_subs = ctx.empty_subs;
    let sys = ctx.sys;
    // 7. System & core resources: RAM, pressure level, FD usage, UDP NAT, inbound cap
    if sys.mem_total_bytes > 0 && !sys.mem_avail_unknown {
        let avail_bytes = sys.mem_total_bytes.saturating_sub(sys.mem_used_bytes);
        let free_pct = (avail_bytes * 100) / sys.mem_total_bytes;
        if free_pct < 12 {
            findings.push(DoctorFinding {
                id: "low_memory".to_string(),
                severity: "warning".to_string(),
                subsystem: "memory".to_string(),
                title: if en {
                    format!("Low free RAM ({free_pct}%)")
                } else {
                    format!("Мало свободной памяти ОЗУ ({free_pct}%)")
                },
                detail: if en {
                    "Consider trimming core memory buffers or lowering cache load."
                } else {
                    "Рекомендуется сжать буферы памяти ядра или снизить нагрузку кэшей."
                }
                .to_string(),
                quick_fix_id: "trim_core_memory".to_string(),
                quick_fix_label: if en {
                    "Trim core memory"
                } else {
                    "Сжать буферы памяти"
                }
                .to_string(),
                ..Default::default()
            });
        }
    }

    let pressure = health_val
        .as_ref()
        .and_then(|h| h.pointer("/memory/pressure_level"))
        .and_then(Value::as_str)
        .unwrap_or(&live.core_pressure_level);
    if pressure == "critical" || pressure == "elevated" {
        findings.push(DoctorFinding {
            id: "core_memory_pressure".to_string(),
            severity: if pressure == "critical" {
                "critical"
            } else {
                "warning"
            }
            .to_string(),
            subsystem: "memory".to_string(),
            title: if en {
                format!("Memory pressure inside tachyon-core: {pressure}")
            } else {
                format!("Давление памяти внутри tachyon-core: {pressure}")
            },
            detail: if en {
                "Core is approaching its RSS limit; buffer pools and caches need trimming."
            } else {
                "Ядро приблизилось к лимиту RSS; активные пулы буферов и кэш требуют очистки."
            }
            .to_string(),
            quick_fix_id: "trim_core_memory".to_string(),
            quick_fix_label: if en {
                "Trim core memory"
            } else {
                "Сжать буферы памяти ядра"
            }
            .to_string(),
            ..Default::default()
        });
    }

    let (fd_open, fd_limit) = (
        health_val
            .as_ref()
            .and_then(|h| h.pointer("/fds/open"))
            .and_then(Value::as_u64)
            .unwrap_or(live.core_fd_open),
        health_val
            .as_ref()
            .and_then(|h| h.pointer("/fds/soft_limit"))
            .and_then(Value::as_u64)
            .unwrap_or(live.core_fd_limit),
    );
    if fd_limit > 0 && fd_open.saturating_mul(100) / fd_limit >= 80 {
        findings.push(DoctorFinding {
            id: "fd_exhaustion".to_string(),
            severity: "critical".to_string(),
            subsystem: "resources".to_string(),
            title: format!("Исчерпание файловых дескрипторов ({fd_open}/{fd_limit})"),
            detail: "Необходимо закрыть зависшие сессии или перезапустить процесс.".to_string(),
            quick_fix_id: "flush_conntrack".to_string(),
            quick_fix_label: "Сбросить зависшие сессии".to_string(),
            evidence: json!({ "open": fd_open, "soft_limit": fd_limit }),
            ..Default::default()
        });
    }

    let nat_evictions = health_val
        .as_ref()
        .and_then(|h| h.pointer("/udp_nat/evictions_total"))
        .and_then(Value::as_u64)
        .unwrap_or(live.udp_nat_evictions);
    let cap_drops = health_val
        .as_ref()
        .and_then(|h| h.pointer("/connections/inbound_cap_drops"))
        .and_then(Value::as_u64)
        .unwrap_or(live.core_inbound_cap_drops);
    if nat_evictions > 0 || cap_drops > 0 {
        findings.push(DoctorFinding {
            id: "nat_or_cap_pressure".to_string(),
            severity: "warning".to_string(),
            subsystem: "resources".to_string(),
            title: format!(
                "Вытеснения UDP NAT ({nat_evictions}) или отказы лимита входящих ({cap_drops})"
            ),
            detail: "Таблица потоков достигла предела ёмкости.".to_string(),
            quick_fix_id: "trim_core_memory".to_string(),
            quick_fix_label: "Сбросить старые бакеты и буферы".to_string(),
            evidence: json!({ "udp_nat_evictions": nat_evictions, "inbound_cap_drops": cap_drops }),
            ..Default::default()
        });
    }

    // 8. Outbound dial errors (DialErrorClass), WireGuard stale handshake, flapping, QUIC audit & anomalies
    // Dead members of selector pools that nobody has selected must not produce one
    // warning each: aggregate them per group and keep per-node findings for the
    // selected/active node and for outbounds outside any pool.
    let group_membership = read_selector_group_membership(&d.settings.core_config_path);
    let compiled_quic =
        read_compiled_quic_audit(&d.settings.core_config_path, &quic_audit.node_protocols);
    let mut member_to_group: HashMap<&str, &str> = HashMap::new();
    for (group, members) in &group_membership {
        for member in members {
            member_to_group
                .entry(member.as_str())
                .or_insert(group.as_str());
        }
    }
    let active_tags = collect_active_outbound_tags(health_val, &live.outbound_health, d);
    let mut unselected_dead: BTreeMap<&str, Vec<(&str, &str, u64)>> = BTreeMap::new();

    let outbound_rows: Vec<OutboundHealthRow<'_>> = if let Some(out_arr) = health_val
        .as_ref()
        .and_then(|h| h.get("outbounds"))
        .and_then(Value::as_array)
    {
        out_arr
            .iter()
            .map(|o| OutboundHealthRow {
                tag: o.get("tag").and_then(Value::as_str).unwrap_or(""),
                kind: o.get("type").and_then(Value::as_str).unwrap_or(""),
                dial_ok: o.get("dial_ok").and_then(Value::as_u64).unwrap_or(0),
                dial_fail: o.get("dial_fail").and_then(Value::as_u64).unwrap_or(0),
                err_class: o
                    .get("last_err_class")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
                err_detail: o
                    .get("last_err_detail")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
                wg_age_secs: o.get("wg_last_handshake_age_secs").and_then(Value::as_u64),
            })
            .collect()
    } else if live.core_running {
        live.outbound_health
            .iter()
            .map(|o| OutboundHealthRow {
                tag: o.tag.as_str(),
                kind: o.kind.as_str(),
                dial_ok: o.dial_ok,
                dial_fail: o.dial_fail,
                err_class: o.last_err_class.as_str(),
                err_detail: o.last_err_detail.as_str(),
                wg_age_secs: o.wg_last_handshake_age_secs,
            })
            .collect()
    } else {
        Vec::new()
    };

    for row in &outbound_rows {
        let tag = row.tag;
        if inbound_only_wireguard_tags
            .iter()
            .any(|inbound_tag| inbound_tag == tag)
        {
            continue;
        }
        let err_detail = row.err_detail;
        if tag.is_empty()
            || is_builtin_non_proxy_outbound(tag)
            || err_detail
                .trim()
                .eq_ignore_ascii_case("blocked by outbound")
        {
            continue;
        }
        let dial_ok = row.dial_ok;
        let dial_fail = row.dial_fail;
        let err_class = row.err_class;
        let delta = live.outbound_deltas.get(tag);
        let (dial_ok_delta, dial_fail_delta) =
            delta.map_or((0, 0), |delta| (delta.dial_ok_delta, delta.dial_fail_delta));
        let cum_fault = dial_fail >= 3 && dial_fail > dial_ok;
        let delta_burst = (dial_fail_delta >= 3 && dial_fail_delta > dial_ok_delta)
            || (err_class == "quic_timeout" && dial_fail_delta >= 2 && dial_ok_delta == 0);
        if cum_fault || delta_burst {
            let unselected_pool_member = !active_tags.is_empty()
                && !active_tags.contains(tag)
                && member_to_group.contains_key(tag);
            if unselected_pool_member {
                let group = member_to_group[tag];
                unselected_dead.entry(group).or_default().push((
                    tag,
                    err_class,
                    dial_fail.max(dial_fail_delta),
                ));
                continue;
            }
            let suggested_fix = match err_class {
                "dns_fail" => "flush_core_dns".to_string(),
                _ => format!("reset_outbound_pool:{tag}"),
            };
            let proto = quic_audit
                .node_protocols
                .get(tag)
                .map(String::as_str)
                .or_else(|| compiled_quic.compiled_kinds.get(tag).map(String::as_str))
                .or_else(|| (!row.kind.is_empty()).then_some(row.kind));
            let title = if delta_burst && !cum_fault {
                if en {
                    format!(
                        "Outbound \"{tag}\" dial failures ({err_class}: +{dial_fail_delta} recent)"
                    )
                } else {
                    format!(
                        "Сбои подключения узла «{tag}» ({err_class}: +{dial_fail_delta} свежих)"
                    )
                }
            } else if en {
                format!("Outbound \"{tag}\" dial failures ({err_class}: {dial_fail})")
            } else {
                format!("Сбои подключения узла «{tag}» ({err_class}: {dial_fail} отказов)")
            };
            let detail = format_outbound_error_detail(err_class, err_detail, quic_audit, en);
            let mut evidence = json!({
                "tag": tag,
                "dial_ok": dial_ok,
                "dial_fail": dial_fail,
                "dial_ok_delta": dial_ok_delta,
                "dial_fail_delta": dial_fail_delta,
                "err_class": err_class,
            });
            if let Some(obj) = evidence.as_object_mut() {
                if let Some(p) = proto
                    && !p.is_empty()
                {
                    obj.insert("protocol".to_string(), json!(normalize_proto_label(p)));
                }
                if err_class == "quic_timeout" {
                    obj.insert("hint".to_string(), json!("udp_mtu_or_brutal_cc"));
                }
            }
            findings.push(DoctorFinding {
                id: format!("outbound_err_{err_class}_{tag}"),
                severity: "warning".to_string(),
                subsystem: "outbounds".to_string(),
                title,
                detail,
                quick_fix_id: suggested_fix,
                quick_fix_label: if en {
                    format!("Reset pool \"{tag}\"")
                } else {
                    format!("Сбросить пул «{tag}»")
                },
                evidence,
                ..Default::default()
            });
        }
        if let Some(age) = row.wg_age_secs
            && age > 180
        {
            findings.push(DoctorFinding {
                id: format!("outbound_wg_stale_{tag}"),
                severity: "warning".to_string(),
                subsystem: "outbounds".to_string(),
                title: if en {
                    format!("WireGuard \"{tag}\": stale handshake ({age}s)")
                } else {
                    format!("WireGuard «{tag}»: устаревший handshake ({age} с)")
                },
                detail: if en {
                    "Tunnel has not renewed keys for over 3 minutes; socket rebind recommended."
                } else {
                    "Туннель не обновлял ключи более 3 минут; рекомендуется rebind сокета."
                }
                .to_string(),
                quick_fix_id: format!("reset_outbound_pool:{tag}"),
                quick_fix_label: if en {
                    format!("Rebind WireGuard \"{tag}\"")
                } else {
                    format!("Rebind WireGuard «{tag}»")
                },
                evidence: json!({ "tag": tag, "handshake_age_secs": age }),
                ..Default::default()
            });
        }
    }

    for (group, dead) in &unselected_dead {
        let tags: Vec<&str> = dead.iter().map(|(tag, _, _)| *tag).collect();
        let worst = dead.iter().map(|(_, _, fail)| *fail).max().unwrap_or(0);
        findings.push(DoctorFinding {
            id: format!("outbound_pool_unselected_{group}"),
            severity: "warning".to_string(),
            subsystem: "outbounds".to_string(),
            title: if en {
                format!(
                    "{} unselected nodes of group \"{group}\" are unreachable ({worst} errors peak)",
                    tags.len()
                )
            } else {
                format!(
                    "{} не выбранных узлов группы «{group}» недоступны (пик {worst} отказов)",
                    tags.len()
                )
            },
            detail: if en {
                format!(
                    "These pool members are not selected right now; traffic uses another node: {}.",
                    tags.join(", ")
                )
            } else {
                format!(
                    "Эти узлы пула сейчас не выбраны, трафик идёт через другой узел: {}.",
                    tags.join(", ")
                )
            },
            quick_fix_id: String::new(),
            quick_fix_label: String::new(),
            evidence: json!({ "group": group, "nodes": tags, "count": tags.len() }),
            ..Default::default()
        });
    }

    // 8a-1. Outbound group flapping detector (rolling 10-minute `selected` transitions)
    append_group_flapping_findings(
        findings,
        live,
        quic_audit,
        &compiled_quic,
        &group_membership,
        &outbound_rows,
        en,
    );

    // 8a-2. Hysteria2 Brutal CC, MASQUE MTU, and aggressive urltest audit on QUIC groups
    append_quic_config_audit_findings(findings, quic_audit, &compiled_quic, en);

    // 8b. WARP Auto pool health, backoff, and explicit scanner availability
    #[cfg(feature = "warp-auto")]
    {
        let wa_now = unix_now_secs();
        for wa in crate::warp_auto::collect_all_public_statuses(state, d) {
            if !wa.enabled {
                continue;
            }
            if wa.next_allowed_scan_unix > wa_now {
                findings.push(DoctorFinding {
                    id: format!("warp_auto_backoff_{}", wa.source_id),
                    severity: "warning".to_string(),
                    subsystem: "outbounds".to_string(),
                    title: if en {
                        format!("WARP Auto \"{}\": scan error backoff active", wa.name)
                    } else {
                        format!(
                            "WARP Auto «{}»: активна пауза после ошибки сканирования",
                            wa.name
                        )
                    },
                    detail: wa.last_error.clone(),
                    evidence: json!({
                        "source_id": wa.source_id,
                        "consecutive_errors": wa.consecutive_scan_errors,
                        "next_allowed_scan_unix": wa.next_allowed_scan_unix,
                    }),
                    quick_fix_id: format!("repair_warp_auto:{}", wa.source_id),
                    quick_fix_label: if en {
                        format!("Reset backoff & scan \"{}\"", wa.name)
                    } else {
                        format!("Сбросить паузу и сканировать «{}»", wa.name)
                    },
                    ..Default::default()
                });
            }
            if wa.healthy_slots < usize::from(wa.target_count) || wa.degraded_slots > 0 {
                findings.push(DoctorFinding {
                    id: format!("warp_auto_pool_{}", wa.source_id),
                    severity: if wa.healthy_slots == 0 {
                        "critical"
                    } else {
                        "warning"
                    }
                    .to_string(),
                    subsystem: "outbounds".to_string(),
                    title: if en {
                        format!(
                            "WARP Auto \"{}\": {}/{} healthy slots ({} degraded)",
                            wa.name, wa.healthy_slots, wa.target_count, wa.degraded_slots
                        )
                    } else {
                        format!(
                            "WARP Auto «{}»: активных слотов {}/{} (деградировало: {})",
                            wa.name, wa.healthy_slots, wa.target_count, wa.degraded_slots
                        )
                    },
                    detail: if wa.last_error.is_empty() {
                        if en {
                            "Run WARP Auto scan to populate or repair degraded pool slots."
                                .to_string()
                        } else {
                            "Запустите сканирование WARP Auto для заполнения или замены проблемных слотов."
                                .to_string()
                        }
                    } else {
                        wa.last_error.clone()
                    },
                    evidence: json!({
                        "source_id": wa.source_id,
                        "healthy_slots": wa.healthy_slots,
                        "target_count": wa.target_count,
                        "degraded_slots": wa.degraded_slots,
                    }),
                    quick_fix_id: format!("repair_warp_auto:{}", wa.source_id),
                    quick_fix_label: if en {
                        format!("Repair WARP Auto \"{}\"", wa.name)
                    } else {
                        format!("Восстановить WARP Auto «{}»", wa.name)
                    },
                    ..Default::default()
                });
            }
        }
    }

    if has_true_failover_backup(failover_val) {
        findings.push(DoctorFinding {
            id: "failover_on_backup".to_string(),
            severity: "warning".to_string(),
            subsystem: "failover".to_string(),
            title: "Группа балансировки переключена на резервный узел".to_string(),
            detail: "Основной узел недоступен или показал высокий RTT.".to_string(),
            quick_fix_id: "restore_primary_failover".to_string(),
            quick_fix_label: "Проверить и вернуть основной узел".to_string(),
            ..Default::default()
        });
    }

    let anom_hosts = anomalies_val
        .as_ref()
        .and_then(|a| a.get("hosts"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if !anom_hosts.is_empty() {
        let top_host = anom_hosts[0]
            .get("host")
            .and_then(Value::as_str)
            .unwrap_or("");
        findings.push(DoctorFinding {
            id: "anomalies_hosts".to_string(),
            severity: "info".to_string(),
            subsystem: "outbounds".to_string(),
            title: format!(
                "Аномалии соединений на {} хостах (например, {})",
                anom_hosts.len(),
                top_host
            ),
            detail: format_anomalies_detail(&anom_hosts),
            quick_fix_id: String::new(),
            quick_fix_label: String::new(),
            evidence: json!({ "count": anom_hosts.len(), "top": anom_hosts.first() }),
            ..Default::default()
        });
    }

    // 9. Outbound sources empty cache check
    for (src_id, src_name) in empty_subs {
        findings.push(DoctorFinding {
            id: format!("sub_empty_{src_id}"),
            severity: "warning".to_string(),
            subsystem: "subscriptions".to_string(),
            title: format!("Подписка «{src_name}» не содержит кэшированных узлов"),
            detail: "Обновите подписку для загрузки актуального списка узлов.".to_string(),
            quick_fix_id: "update_subscriptions".to_string(),
            quick_fix_label: "Обновить подписки".to_string(),
            ..Default::default()
        });
    }

    DoctorSec7To9 {
        pressure,
        fd_open,
        fd_limit,
        nat_evictions,
        cap_drops,
        anom_hosts,
    }
}

#[inline(never)]
fn doctor_check_offload_and_platform(
    ctx: &DoctorEvalCtx<'_>,
    findings: &mut Vec<DoctorFinding>,
) -> DoctorSec10To11b {
    let state = ctx.state;
    let d = ctx.d;
    let live = ctx.live;
    let odhcpd_present = ctx.odhcpd_present;
    let dhcp_raw = ctx.dhcp_raw;
    let fw4_guard_ok = ctx.fw4_guard_ok;
    let legacy_notrack_active = ctx.legacy_notrack_active;
    let pctx = ctx.pctx;
    let dnsmasq_cascade_override = ctx.dnsmasq_cascade_override;
    let is_entware = ctx.is_entware;
    let effective_nft_table_active = ctx.effective_nft_table_active;
    let en = ctx.en;
    let proxy_mode = ctx.proxy_mode;
    let smart_queue = ctx.smart_queue;
    #[allow(unused_variables)]
    let fakeip_enabled = ctx.fakeip_enabled;
    // 10. Firewall flow offloading compatibility check (OpenWrt fw4 only; skipped on Entware)
    let (sw_offload, hw_offload) = if is_entware {
        (false, false)
    } else {
        read_firewall_flow_offloading()
    };
    let offload_any = !is_entware && (sw_offload || hw_offload);
    let flow_offload_sqm_conflict = offload_any && smart_queue;
    let flow_offload_guard_missing = offload_any
        && !smart_queue
        && matches!(proxy_mode, "tproxy" | "ebpf" | "redirect" | "tun")
        && !fw4_guard_ok;
    if flow_offload_sqm_conflict {
        findings.push(DoctorFinding {
            id: "flow_offloading_conflict".to_string(),
            severity: "warning".to_string(),
            subsystem: "firewall".to_string(),
            title: if en {
                "Firewall Flow Offloading is enabled (conflicts with SQM)"
            } else {
                "Включён Flow Offloading в Firewall (конфликт с SQM)"
            }
            .to_string(),
            detail: if en {
                "Hardware/software Flow Offloading bypasses SQM/CAKE traffic shaping queues."
            } else {
                "Аппаратный/программный Flow Offloading обходит очереди SQM/CAKE."
            }
            .to_string(),
            quick_fix_id: "disable_flow_offloading".to_string(),
            quick_fix_label: if en {
                "Disable Flow Offloading"
            } else {
                "Отключить Flow Offloading"
            }
            .to_string(),
            ..Default::default()
        });
    } else if flow_offload_guard_missing {
        let selective = crate::net_stack::selective_tproxy_active(d);
        findings.push(DoctorFinding {
            id: "flow_offloading_guard_missing".to_string(),
            severity: "warning".to_string(),
            subsystem: "firewall".to_string(),
            title: if en {
                "Flow Offloading guard is missing or incomplete in fw4"
            } else {
                "Защита Flow Offloading для fw4 отсутствует или неполна"
            }
            .to_string(),
            detail: if en {
                if selective {
                    "Selective TProxy is active: direct LAN/WAN traffic bypasses TProxy and retains Flow Offloading, but 10-tachyon-offload.nft is still required to keep proxied/FakeIP/DNS flows out of @ft."
                } else {
                    "Full TProxy capture routes WAN flows through tachyon-core userspace; install 10-tachyon-offload.nft so proxied/DNS flows bypass @ft (enable Selective TProxy in Settings to offload direct traffic)."
                }
            } else if selective {
                "Включён селективный TProxy: прямой LAN/WAN трафик не заходит в TProxy и ускоряется через Flow Offloading, но файл 10-tachyon-offload.nft необходим для исключения FakeIP/DNS и проксируемых потоков из @ft."
            } else {
                "Полный перехват TProxy направляет весь WAN-трафик через userspace ядра; установите 10-tachyon-offload.nft (или включите селективный TProxy в настройках для ускорения прямого трафика)."
            }
            .to_string(),
            quick_fix_id: "sync_flow_offload_guard".to_string(),
            quick_fix_label: if en {
                "Install Flow Offloading guard"
            } else {
                "Установить защиту Flow Offloading"
            }
            .to_string(),
            ..Default::default()
        });
    }

    // 10b. Legacy `inet tachyon_raw` notrack table (older builds): untracked BYPASS_FWMARK
    // sockets lose their replies in fw4, so DNS/DoH/rule-sets/proxy dials time out while WAN works.
    if legacy_notrack_active {
        findings.push(DoctorFinding {
            id: "legacy_bypass_notrack_active".to_string(),
            severity: "critical".to_string(),
            subsystem: "firewall".to_string(),
            title: if en {
                "Legacy tachyon_raw notrack table breaks core outbound connections"
            } else {
                "Устаревшая таблица notrack tachyon_raw обрывает исходящие соединения ядра"
            }
            .to_string(),
            detail: if en {
                "Table inet tachyon_raw removes conntrack from sockets marked 0x40000000 (BYPASS_FWMARK). fw4 drops the replies as invalid: DNS, DoH, rule-set downloads and all proxy dials fail while WAN itself is healthy. The fix deletes the table and rebuilds the network stack."
            } else {
                "Таблица inet tachyon_raw снимает conntrack с сокетов с меткой 0x40000000 (BYPASS_FWMARK). Ответные пакеты fw4 отбрасывает как invalid: DNS, DoH, загрузка rule-set и все прокси-соединения ядра падают, хотя WAN работает. Исправление удаляет таблицу и пересобирает сетевой стек."
            }
            .to_string(),
            quick_fix_id: "heal_network_stack".to_string(),
            quick_fix_label: if en {
                "Rebuild network stack"
            } else {
                "Пересобрать сетевой стек"
            }
            .to_string(),
            root_cause: true,
            ..Default::default()
        });
    }

    append_fastnat_and_deleted_binary_findings(
        is_entware,
        proxy_mode,
        keenetic_fastnat_enabled(),
        running_deleted_binary(),
        en,
        findings,
    );
    append_ip_symlink_busybox_finding(
        crate::net_stack::detect_busybox_clobbered_ip_symlink(),
        en,
        findings,
    );

    // 11. odhcpd IPv6 DNS check (OpenWrt only; skipped on Entware)
    let wan6_doc = crate::store::probe_wan6_runtime_state();
    let ipv6_state_doc =
        crate::store::resolve_effective_ipv6_state(&d.settings, wan6_doc.wan6_available);
    let (odhcpd_ok, odhcpd_detail) = if is_entware {
        (
            true,
            if en {
                "Entware environment: OpenWrt odhcpd check not applicable"
            } else {
                "Среда Entware: проверка OpenWrt odhcpd не применяется"
            }
            .to_string(),
        )
    } else if cfg!(windows) {
        (
            true,
            if en {
                "Windows test mode: odhcpd skipped"
            } else {
                "Windows test mode: odhcpd пропущен"
            }
            .to_string(),
        )
    } else if d.settings.dont_touch_dhcp {
        (
            true,
            if en {
                "DHCP/odhcpd management disabled (dont_touch_dhcp)"
            } else {
                "Управление DHCP/odhcpd отключено (dont_touch_dhcp)"
            }
            .to_string(),
        )
    } else if !ipv6_state_doc.is_active() {
        (
            true,
            if en {
                "IPv6 inactive: odhcpd IPv6 DNS check skipped"
            } else {
                "IPv6 неактивен: проверка odhcpd IPv6 DNS пропущена"
            }
            .to_string(),
        )
    } else {
        evaluate_odhcpd_ipv6_dns_lang(dhcp_raw, odhcpd_present, en)
    };
    if !odhcpd_ok {
        findings.push(DoctorFinding {
            id: "odhcpd_ipv6_dns_missing".to_string(),
            severity: "warning".to_string(),
            subsystem: "dhcp".to_string(),
            title: if en {
                "IPv6 DNS is not configured in odhcpd for LAN"
            } else {
                "Не настроен IPv6 DNS в odhcpd для LAN"
            }
            .to_string(),
            detail: odhcpd_detail.clone(),
            quick_fix_id: "fix_odhcpd_ipv6_dns".to_string(),
            quick_fix_label: if en {
                "Configure IPv6 DNS in odhcpd"
            } else {
                "Настроить IPv6 DNS в odhcpd"
            }
            .to_string(),
            ..Default::default()
        });
    }

    let resolv_ok = if cfg!(windows) || is_entware {
        true
    } else {
        std::fs::read_to_string("/etc/resolv.conf")
            .map(|raw| {
                let has_ns = raw.lines().any(|l| {
                    let t = l.trim();
                    !t.is_empty() && !t.starts_with('#') && t.starts_with("nameserver")
                });
                if !has_ns {
                    return false;
                }
                if !d.settings.dont_touch_dhcp {
                    raw.contains("127.0.0.1") || raw.contains("::1")
                } else {
                    true
                }
            })
            .unwrap_or(false)
    };
    if !resolv_ok {
        findings.push(DoctorFinding {
            id: "resolv_conf_invalid".to_string(),
            severity: "warning".to_string(),
            subsystem: "dns".to_string(),
            title: if en {
                "Invalid system /etc/resolv.conf"
            } else {
                "Некорректный системный /etc/resolv.conf"
            }
            .to_string(),
            detail: if en {
                "Router host resolver does not point to local DNS (127.0.0.1) or is missing."
            } else {
                "Резолвер хоста роутера не указывает на локальный DNS (127.0.0.1) или отсутствует."
            }
            .to_string(),
            quick_fix_id: "fix_resolv_symlink".to_string(),
            quick_fix_label: if en {
                "Repair symlink"
            } else {
                "Починить симлинк"
            }
            .to_string(),
            ..Default::default()
        });
    }

    let (dnsmasq_cascade_ok, dnsmasq_cascade_reason) = if is_entware
        || d.settings.dont_touch_dhcp
        || dnsmasq_adguard_mode_from_dhcp_config(dhcp_raw)
    {
        (true, None)
    } else if let Some(status) = dnsmasq_cascade_override {
        status.evaluate()
    } else if cfg!(windows) {
        (true, None)
    } else {
        net_stack::collect_dnsmasq_cascade_local_status(std::path::Path::new("/tmp")).evaluate()
    };
    if !dnsmasq_cascade_ok && !is_entware {
        let is_hard_error = matches!(
            dnsmasq_cascade_reason,
            Some("dns_refused" | "dns_timeout" | "dnsmasq_stopped")
        );
        let cascade_detail = match dnsmasq_cascade_reason {
            Some("dns_refused") => {
                if en {
                    "dnsmasq on 127.0.0.1:53 replied REFUSED — upstream 127.0.0.42#53 is not active in the running dnsmasq process."
                } else {
                    "dnsmasq на 127.0.0.1:53 отвечает REFUSED — запущенный процесс dnsmasq работает без upstream 127.0.0.42#53."
                }
            }
            Some("dns_timeout") => {
                if en {
                    "dnsmasq on 127.0.0.1:53 did not answer a live DNS probe."
                } else {
                    "dnsmasq на 127.0.0.1:53 не отвечает на DNS-запрос."
                }
            }
            Some("dnsmasq_stale") => {
                if en {
                    "Running dnsmasq process started before /tmp/dnsmasq*.d/tachyon.conf was updated and must be restarted."
                } else {
                    "Процесс dnsmasq запущен до обновления /tmp/dnsmasq*.d/tachyon.conf и не перечитал конфигурацию."
                }
            }
            Some("dnsmasq_stopped") => {
                if en {
                    "dnsmasq process is not running."
                } else {
                    "Процесс dnsmasq не запущен."
                }
            }
            _ => {
                if en {
                    "Drop-in /tmp/dnsmasq*.d/tachyon.conf is missing or dnsmasq is out of sync."
                } else {
                    "Отсутствует drop-in /tmp/dnsmasq*.d/tachyon.conf или dnsmasq рассинхронизирован."
                }
            }
        };
        findings.push(DoctorFinding {
            id: "dnsmasq_cascade_broken".to_string(),
            severity: if is_hard_error { "critical" } else { "warning" }.to_string(),
            subsystem: "dns".to_string(),
            title: if en {
                "dnsmasq -> 127.0.0.42#53 cascade is broken"
            } else {
                "Нарушен каскад dnsmasq -> 127.0.0.42#53"
            }
            .to_string(),
            detail: cascade_detail.to_string(),
            quick_fix_id: "fix_dnsmasq".to_string(),
            quick_fix_label: if en {
                "Restart dnsmasq"
            } else {
                "Перезапустить dnsmasq"
            }
            .to_string(),
            ..Default::default()
        });
    }

    // 11b. Entware / Keenetic / USB runtime & kernel checks
    if is_entware {
        if !pctx.has_iptables {
            findings.push(DoctorFinding {
                id: "entware_iptables_missing".to_string(),
                severity: "critical".to_string(),
                subsystem: "nftables".to_string(),
                title: if en {
                    "iptables utility is not available in Entware"
                } else {
                    "Утилита iptables не найдена в среде Entware"
                }
                .to_string(),
                detail: if en {
                    "Install iptables (opkg install iptables) or verify firmware netfilter support."
                } else {
                    "Установите iptables (opkg install iptables) или проверьте поддержку netfilter в прошивке."
                }
                .to_string(),
                quick_fix_id: "install_entware_netfilter_pkgs".to_string(),
                quick_fix_label: if en {
                    "Install iptables/ipset (opkg)"
                } else {
                    "Установить iptables/ipset (opkg)"
                }
                .to_string(),
                ..Default::default()
            });
        }
        if !pctx.has_ipset {
            findings.push(DoctorFinding {
                id: "entware_ipset_missing".to_string(),
                severity: "warning".to_string(),
                subsystem: "nftables".to_string(),
                title: if en {
                    "ipset utility is not installed in Entware"
                } else {
                    "Утилита ipset не установлена в Entware"
                }
                .to_string(),
                detail: if en {
                    "Install ipset (opkg install ipset) for atomic bypass and routing subnet sets."
                } else {
                    "Установите ipset (opkg install ipset) для атомарных наборов подсетей и исключений."
                }
                .to_string(),
                quick_fix_id: "install_entware_netfilter_pkgs".to_string(),
                quick_fix_label: if en {
                    "Install ipset (opkg)"
                } else {
                    "Установить ipset (opkg)"
                }
                .to_string(),
                ..Default::default()
            });
        }
        if proxy_mode == "tun" && !pctx.has_dev_tun {
            findings.push(DoctorFinding {
                id: "entware_tun_missing".to_string(),
                severity: "critical".to_string(),
                subsystem: "nftables".to_string(),
                title: if en {
                    "/dev/net/tun device is unavailable for TUN mode"
                } else {
                    "Устройство /dev/net/tun недоступно для режима TUN"
                }
                .to_string(),
                detail: if en {
                    "Kernel TUN module is missing or /dev/net/tun was not created. Load the tun kernel module or switch proxy mode to TProxy."
                } else {
                    "Модуль ядра tun не загружен или отсутствует /dev/net/tun. Включите модуль ядра tun в прошивке или переключите режим на TProxy."
                }
                .to_string(),
                quick_fix_id: "repair_tun_or_switch_tproxy".to_string(),
                quick_fix_label: if en {
                    "Load TUN or switch to TProxy"
                } else {
                    "Загрузить TUN или перейти на TProxy"
                }
                .to_string(),
                ..Default::default()
            });
        }
        let runtime_on_opt = {
            let s = pctx.runtime_dir.to_string_lossy();
            s == "/opt" || s.starts_with("/opt/")
        };
        if !pctx.runtime_tmpfs_ok || runtime_on_opt {
            findings.push(DoctorFinding {
                id: "entware_runtime_not_tmpfs".to_string(),
                severity: "warning".to_string(),
                subsystem: "resources".to_string(),
                title: if en {
                    "Runtime state directory is not on RAM tmpfs"
                } else {
                    "Каталог временных данных не размещён в RAM tmpfs"
                }
                .to_string(),
                detail: if en {
                    format!(
                        "runtime_state_dir ({}) is located on persistent storage instead of RAM tmpfs (/var/run or /tmp), which accelerates USB/flash wear.",
                        pctx.runtime_dir.display()
                    )
                } else {
                    format!(
                        "Каталог runtime_state_dir ({}) размещён на постоянном накопителе вместо RAM tmpfs (/var/run или /tmp), что ускоряет износ USB/флеш-памяти.",
                        pctx.runtime_dir.display()
                    )
                },
                quick_fix_id: String::new(),
                quick_fix_label: String::new(),
                ..Default::default()
            });
        }
        if !pctx.storage.is_posix
            && (!pctx.storage.fs_type.is_empty()
                || pctx.storage.kind == crate::platform::StorageKind::UsbExternal)
        {
            findings.push(DoctorFinding {
                id: "entware_non_posix_storage".to_string(),
                severity: "critical".to_string(),
                subsystem: "resources".to_string(),
                title: if en {
                    "Non-POSIX filesystem detected on Entware storage"
                } else {
                    "Обнаружена не-POSIX файловая система на накопителе Entware"
                }
                .to_string(),
                detail: if en {
                    format!(
                        "Mount {} uses filesystem '{}' (FAT/NTFS/exFAT lacks POSIX permissions, symlinks, and atomic rename guarantees). Format the USB drive to ext4.",
                        pctx.storage.mount_point, pctx.storage.fs_type
                    )
                } else {
                    format!(
                        "Точка монтирования {} использует ФС '{}' (FAT/NTFS/exFAT не поддерживает права доступа POSIX, симлинки и надёжный атомарный rename). Рекомендуется переформатировать USB-накопитель в ext4.",
                        pctx.storage.mount_point, pctx.storage.fs_type
                    )
                },
                quick_fix_id: String::new(),
                quick_fix_label: String::new(),
                ..Default::default()
            });
        }
        let has_tproxy_hook_issues = !effective_nft_table_active
            || findings.iter().any(|f| {
                f.severity == "critical" && (f.subsystem == "nftables" || f.subsystem == "routing")
            });
        if pctx.platform.is_keenetic()
            && proxy_mode == "tproxy"
            && has_tproxy_hook_issues
            && keenetic_hardware_ppe_suspected() != Some(false)
        {
            findings.push(DoctorFinding {
                id: "keenetic_tproxy_ppe_hint".to_string(),
                severity: "info".to_string(),
                subsystem: "nftables".to_string(),
                title: if en {
                    "Keenetic TProxy: verify Hardware NAT acceleration (PPE)"
                } else {
                    "Keenetic TProxy: проверьте аппаратное ускорение NAT (PPE)"
                }
                .to_string(),
                detail: if en {
                    "Hardware NAT offloading (PPE) on Keenetic can bypass iptables TPROXY hooks for forwarded flows. If PPE is already disabled (`no ppe`), ignore this notice; otherwise disable hardware PPE acceleration in router settings or switch proxy mode to TUN."
                } else {
                    "Аппаратное ускорение NAT (PPE) на роутерах Keenetic может пропускать транзитные потоки мимо правил iptables TPROXY. Если PPE уже отключено (`no ppe`), просто проигнорируйте эту подсказку; иначе отключите аппаратное PPE в настройках роутера или переключите режим на TUN."
                }
                .to_string(),
                ..Default::default()
            });
        }
    }

    let eff_dns_doc = crate::store::effective_dns_strategy(&d.settings, ipv6_state_doc);
    let core_cfg_doc =
        crate::core_mgr::CoreManager::effective_core_config_path_for(state, &d.settings);
    if live.core_running
        && d.settings.fakeip_enabled
        && ipv6_state_doc.is_active()
        && eff_dns_doc != "ipv4_only"
        && !crate::core_mgr::CoreManager::core_config_ipv6_matches(&core_cfg_doc, d, ipv6_state_doc)
    {
        findings.push(DoctorFinding {
            id: "fakeip6_config_drift".to_string(),
            severity: "warning".to_string(),
            subsystem: "dns".to_string(),
            title: if en {
                "FakeIPv6 core config is out of sync with active IPv6 state"
            } else {
                "FakeIPv6 в конфиге ядра не синхронизирован с активным IPv6"
            }
            .to_string(),
            detail: if en {
                format!(
                    "{} is missing the current inet6_range for FakeIPv6 while IPv6 state is {}.",
                    core_cfg_doc.display(),
                    ipv6_state_doc.as_str()
                )
            } else {
                format!(
                    "В {} отсутствует актуальный inet6_range для FakeIPv6 при активном состоянии IPv6 ({}).",
                    core_cfg_doc.display(),
                    ipv6_state_doc.as_str()
                )
            },
            quick_fix_id: "doctor_fix".to_string(),
            quick_fix_label: if en {
                "Auto-repair config and IPv6 (doctor --fix)"
            } else {
                "Автовосстановление конфига и IPv6 (doctor --fix)"
            }
            .to_string(),
            ..Default::default()
        });
    }

    DoctorSec10To11b {
        offload_any,
        flow_offload_sqm_conflict,
        flow_offload_guard_missing,
        odhcpd_ok,
        odhcpd_detail,
        resolv_ok,
        dnsmasq_cascade_ok,
        dnsmasq_cascade_reason,
    }
}

#[inline(never)]
fn doctor_check_runtime_and_rulesets(ctx: &DoctorEvalCtx<'_>, findings: &mut Vec<DoctorFinding>) {
    let d = ctx.d;
    #[cfg(target_os = "linux")]
    let live = ctx.live;
    let pctx = ctx.pctx;
    #[cfg(target_os = "linux")]
    let is_entware = ctx.is_entware;
    let en = ctx.en;
    #[cfg(target_os = "linux")]
    let proxy_mode = ctx.proxy_mode;
    let enable_watchdog = ctx.enable_watchdog;
    // 12. Extra runtime checks: tmpfs space, watchdog, autostart, routing table rules, route_guard, rule-sets
    if let Some((avail_b, total_b, free_pct)) = crate::sys_info::stat_fs_free_pct(&pctx.runtime_dir)
        && free_pct < 15
    {
        findings.push(DoctorFinding {
            id: "tmpfs_low_space".to_string(),
            severity: if free_pct < 8 { "critical" } else { "warning" }.to_string(),
            subsystem: "resources".to_string(),
            title: if en {
                format!("Low free space in RAM tmpfs ({free_pct}%)")
            } else {
                format!("Мало свободного места в RAM tmpfs ({free_pct}%)")
            },
            detail: format!(
                "{}: {} MB / {} MB",
                pctx.runtime_dir.display(),
                avail_b / (1024 * 1024),
                total_b / (1024 * 1024)
            ),
            quick_fix_id: "cleanup_tmpfs_artifacts".to_string(),
            quick_fix_label: if en {
                "Clean up tmpfs artifacts"
            } else {
                "Очистить временные файлы tmpfs"
            }
            .to_string(),
            evidence: json!({ "path": pctx.runtime_dir.display().to_string(), "free_pct": free_pct, "avail_bytes": avail_b, "total_bytes": total_b }),
            ..Default::default()
        });
    }

    if !enable_watchdog {
        findings.push(DoctorFinding {
            id: "watchdog_disabled".to_string(),
            severity: "info".to_string(),
            subsystem: "watchdog".to_string(),
            title: if en {
                "Autonomous Watchdog is disabled"
            } else {
                "Автономный Watchdog отключён"
            }
            .to_string(),
            detail: if en {
                "Self-healing, LKG auto-rollback, and runtime drift repair are paused."
            } else {
                "Самовосстановление, автооткат к LKG и контроль дрейфа правил приостановлены."
            }
            .to_string(),
            quick_fix_id: "start_watchdog".to_string(),
            quick_fix_label: if en {
                "Enable Watchdog"
            } else {
                "Включить Watchdog"
            }
            .to_string(),
            ..Default::default()
        });
    }

    #[cfg(target_os = "linux")]
    if !cfg!(test) {
        let init_script = &crate::platform::paths().init_script;
        if init_script.exists() {
            let autostart_ok = if is_entware {
                use std::os::unix::fs::PermissionsExt;
                std::fs::metadata(init_script)
                    .map(|m| m.permissions().mode() & 0o111 != 0)
                    .unwrap_or(true)
            } else {
                std::fs::read_dir("/etc/rc.d")
                    .ok()
                    .map(|rd| {
                        rd.flatten().any(|e| {
                            let n = e.file_name().to_string_lossy().into_owned();
                            n.starts_with('S') && n.ends_with("tachyon")
                        })
                    })
                    .unwrap_or(true)
            };
            if !autostart_ok {
                findings.push(DoctorFinding {
                    id: "autostart_disabled".to_string(),
                    severity: "info".to_string(),
                    subsystem: "service".to_string(),
                    title: if en {
                        "Tachyon service autostart is disabled"
                    } else {
                        "Автозапуск службы Tachyon отключён"
                    }
                    .to_string(),
                    detail: if en {
                        "Tachyon will not start automatically after router reboot."
                    } else {
                        "Служба Tachyon не запустится автоматически после перезагрузки роутера."
                    }
                    .to_string(),
                    quick_fix_id: "enable_autostart".to_string(),
                    quick_fix_label: if en {
                        "Enable autostart"
                    } else {
                        "Включить автозапуск"
                    }
                    .to_string(),
                    ..Default::default()
                });
            }
        }
    }

    #[cfg(feature = "monitoring-full")]
    {
        let prep = crate::config_gen::PreparedSources::build(d);
        let rg = crate::route_guard::analyze_route_guard(d, &prep);
        let severe_rg: Vec<_> = rg
            .iter()
            .filter(|f| f.severity == "warning" || f.severity == "error")
            .collect();
        if !severe_rg.is_empty() {
            let summary_list: Vec<String> = severe_rg
                .iter()
                .take(4)
                .map(|f| f.message.clone())
                .collect();
            findings.push(DoctorFinding {
                id: "route_guard_conflict".to_string(),
                severity: "warning".to_string(),
                subsystem: "routing".to_string(),
                title: if en {
                    format!(
                        "Routing rule order conflicts detected ({})",
                        severe_rg.len()
                    )
                } else {
                    format!(
                        "Обнаружены конфликты порядка секций маршрутизации ({})",
                        severe_rg.len()
                    )
                },
                detail: summary_list.join(" | "),
                quick_fix_id: "fix_route_guard_order".to_string(),
                quick_fix_label: if en {
                    "Fix section order"
                } else {
                    "Исправить порядок секций"
                }
                .to_string(),
                evidence: json!({
                    "count": severe_rg.len(),
                    "items": severe_rg.iter().take(6).map(|f| &f.message).collect::<Vec<_>>(),
                }),
                ..Default::default()
            });
        }
    }

    #[cfg(target_os = "linux")]
    if !cfg!(test) && live.core_running && matches!(proxy_mode, "tproxy" | "tun" | "ebpf") {
        let ip_bin = if Path::new("/usr/sbin/ip").is_file() {
            "/usr/sbin/ip"
        } else {
            "ip"
        };
        let rule_out = std::process::Command::new(ip_bin)
            .args(["rule", "show"])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        let route_out = std::process::Command::new(ip_bin)
            .args(["route", "show", "table", "100"])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        if let Err(err_msg) = check_routing_table_rules_output(&rule_out, &route_out, proxy_mode) {
            findings.push(DoctorFinding {
                id: "routing_table_drift".to_string(),
                severity: "critical".to_string(),
                subsystem: "nftables".to_string(),
                title: if en {
                    "Policy routing rules (ip rule / table 100) are missing"
                } else {
                    "Отсутствуют правила маршрутизации политики (ip rule / table 100)"
                }
                .to_string(),
                detail: err_msg,
                quick_fix_id: "heal_network_stack".to_string(),
                quick_fix_label: if en {
                    "Restore network stack"
                } else {
                    "Восстановить сетевой стек"
                }
                .to_string(),
                ..Default::default()
            });
        }
    }

    // Ruleset integrity check: empty (0-byte) or missing local .trs/.srs files
    {
        let rulesets_dir = effective_rulesets_dir(&d.settings);
        let mut bad_rulesets: Vec<String> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&rulesets_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if matches!(ext.as_str(), "trs" | "srs")
                    && let Ok(meta) = entry.metadata()
                    && meta.is_file()
                    && meta.len() == 0
                {
                    bad_rulesets.push(entry.file_name().to_string_lossy().into_owned());
                }
            }
        }
        if !cfg!(test) && rulesets_dir.is_dir() {
            let mut active_lists: std::collections::BTreeSet<&str> =
                std::collections::BTreeSet::new();
            for s in d.sections.iter().filter(|s| s.enabled) {
                for name in &s.community_lists {
                    let t = name.trim();
                    if !t.is_empty() {
                        active_lists.insert(t);
                    }
                }
            }
            for c in d.conditions.iter().filter(|c| c.enabled) {
                for name in &c.community_lists {
                    let t = name.trim();
                    if !t.is_empty() {
                        active_lists.insert(t);
                    }
                }
            }
            for name in active_lists {
                let trs = rulesets_dir.join(format!("{name}.trs"));
                let srs = rulesets_dir.join(format!("{name}.srs"));
                let ok_trs = trs.metadata().map(|m| m.len() > 0).unwrap_or(false);
                let ok_srs = srs.metadata().map(|m| m.len() > 0).unwrap_or(false);
                if !ok_trs && !ok_srs {
                    let fname = format!("{name}.trs");
                    if !bad_rulesets.contains(&fname) {
                        bad_rulesets.push(fname);
                    }
                }
            }
        }
        if !bad_rulesets.is_empty() {
            bad_rulesets.sort();
            let preview = bad_rulesets
                .iter()
                .take(5)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            findings.push(DoctorFinding {
                id: "ruleset_missing_or_corrupt".to_string(),
                severity: "warning".to_string(),
                subsystem: "routing".to_string(),
                title: if en {
                    format!("Missing or empty rule-set files ({})", bad_rulesets.len())
                } else {
                    format!(
                        "Отсутствуют или повреждены файлы наборов правил ({})",
                        bad_rulesets.len()
                    )
                },
                detail: preview,
                quick_fix_id: "update_rulesets".to_string(),
                quick_fix_label: if en {
                    "Update rule-sets"
                } else {
                    "Обновить наборы правил"
                }
                .to_string(),
                evidence: json!({
                    "dir": rulesets_dir.to_string_lossy(),
                    "files": bad_rulesets.iter().take(12).collect::<Vec<_>>(),
                }),
                ..Default::default()
            });
        }
    }

    #[cfg(feature = "stream")]
    if !cfg!(test)
        && d.settings.stream_enabled
        && crate::sys_info::count_running_processes_by_name("tachyon-stream") == 0
    {
        findings.push(DoctorFinding {
            id: "stream_service_down".to_string(),
            severity: "warning".to_string(),
            subsystem: "core".to_string(),
            title: if en {
                "Companion stream service is stopped"
            } else {
                "Сервис tachyon-stream остановлен"
            }
            .to_string(),
            detail: if en {
                "stream_enabled is on in settings, but tachyon-stream process is not running."
            } else {
                "В настройках включён stream_enabled, но процесс tachyon-stream не запущен."
            }
            .to_string(),
            quick_fix_id: "restart_stream_service".to_string(),
            quick_fix_label: if en {
                "Restart stream service"
            } else {
                "Перезапустить tachyon-stream"
            }
            .to_string(),
            ..Default::default()
        });
    }
}

#[inline(never)]
fn doctor_build_pipeline_and_summary<'a>(
    ctx: &'a DoctorEvalCtx<'a>,
    findings: &mut [DoctorFinding],
    s1_4: &DoctorSec1To4,
    s5_6: &DoctorSec5To6,
    s7_9: &DoctorSec7To9<'_>,
) -> DoctorSummary<'a> {
    let d = ctx.d;
    let live = ctx.live;
    let flight_val = ctx.flight_val;
    let failover_val = ctx.failover_val;
    let is_iptables = ctx.is_iptables;
    let effective_nft_table_active = ctx.effective_nft_table_active;
    let en = ctx.en;
    let proxy_mode = ctx.proxy_mode;
    let checks_total = ctx.checks_total;
    let bin_check_res = &s1_4.bin_check_res;
    let config_drift = s1_4.config_drift;
    let dns_upstream_warning = s5_6.dns_upstream_warning;
    let fip_used = s5_6.fip_used;
    let fip_cap = s5_6.fip_cap;
    let pressure = s7_9.pressure;
    let fd_open = s7_9.fd_open;
    let fd_limit = s7_9.fd_limit;
    // Resolving that still answers probes (FakeIP/cache) means partially
    // unreachable DNS upstreams are not a resolver failure: keep their counters
    // visible but out of the score.
    let root_causes = apply_causal_suppression(findings, live.dns_healthy);
    let active_findings_count = findings
        .iter()
        .filter(|f| f.suppressed_by.is_none())
        .count();
    let checks_passed = checks_total.saturating_sub(active_findings_count.min(checks_total));
    let healthy = !findings
        .iter()
        .any(|f| f.suppressed_by.is_none() && f.severity == "critical");

    let node_status = |match_ids: &[&str], sub: &str| -> (&'static str, bool) {
        let matching: Vec<&DoctorFinding> = findings
            .iter()
            .filter(|f| f.subsystem == sub || match_ids.iter().any(|p| f.id.starts_with(p)))
            .collect();
        if matching.is_empty() {
            return ("ok", false);
        }
        if matching.iter().all(|f| f.suppressed_by.is_some()) {
            return ("suppressed", false);
        }
        let is_root = matching.iter().any(|f| f.root_cause);
        if matching
            .iter()
            .any(|f| f.suppressed_by.is_none() && f.severity == "critical")
        {
            ("err", is_root)
        } else {
            ("warn", is_root)
        }
    };

    let pipeline_specs = [
        (
            "wan",
            "WAN",
            &["wan_down"][..],
            "wan",
            format!("{} мс", live.wan_probe_ms),
        ),
        (
            "clock",
            "Часы",
            &["clock_skew"][..],
            "time",
            "NTP sync".to_string(),
        ),
        (
            "binary",
            "Бинарник",
            &["core_binary_corrupt"][..],
            "binary",
            if bin_check_res.is_ok() {
                "ELF/PE OK".into()
            } else {
                "Повреждён".into()
            },
        ),
        (
            "core_process",
            "Ядро",
            &["core_stopped"][..],
            "core",
            if live.core_running {
                format!("PID {}", live.core_pid.unwrap_or(0))
            } else {
                "Остановлено".into()
            },
        ),
        (
            "config_sync",
            "Конфиг",
            &["config_drift"][..],
            "config_sync",
            if config_drift {
                "Drift".into()
            } else {
                "Синхронизирован".into()
            },
        ),
        (
            "nftables",
            if is_iptables { "iptables" } else { "nftables" },
            if is_iptables {
                &[
                    "nft_missing",
                    "entware_iptables_missing",
                    "entware_ipset_missing",
                    "entware_tun_missing",
                ][..]
            } else {
                &["nft_missing", "flow_offloading"][..]
            },
            "nftables",
            if effective_nft_table_active {
                if is_iptables && proxy_mode != "tproxy" {
                    format!("iptables ({proxy_mode})")
                } else {
                    "TProxy :1602".into()
                }
            } else {
                proxy_mode.to_string()
            },
        ),
        (
            "dns_fakeip",
            "DNS/FakeIP",
            &["dns_", "fakeip_", "bootstrap_dns"][..],
            "dns",
            format!("{} мс · {fip_used}/{fip_cap}", live.dns_probe_ms),
        ),
        (
            "outbounds",
            "Узлы",
            &["outbound_", "failover_", "anomalies_"][..],
            "outbounds",
            format!(
                "Ошибок: {}",
                flight_val
                    .as_ref()
                    .and_then(|v| v.get("count"))
                    .and_then(Value::as_u64)
                    .unwrap_or(live.recent_flight_failures as u64)
            ),
        ),
        (
            "resources",
            "Ресурсы",
            &[
                "low_memory",
                "core_memory_pressure",
                "fd_exhaustion",
                "nat_or_cap",
            ][..],
            "resources",
            format!(
                "{} · FD {fd_open}/{fd_limit}",
                if pressure.is_empty() {
                    "normal"
                } else {
                    pressure
                }
            ),
        ),
    ];
    let pipeline_nodes: Vec<Value> = pipeline_specs
        .into_iter()
        .map(|(id, label, prefixes, sub, detail)| {
            let (st, rc) = node_status(prefixes, sub);
            json!({
                "id": id,
                "label": label,
                "status": st,
                "detail": detail,
                "root_cause": rc,
            })
        })
        .collect();

    let summary = if findings.is_empty() {
        if en {
            format!("All {checks_total} router and tachyon-core subsystems operate normally")
        } else {
            format!("Все {checks_total} подсистем роутера и ядра tachyon-core работают штатно")
        }
    } else if !root_causes.is_empty() {
        if en {
            format!(
                "Active findings: {active_findings_count} (total {}), root cause: {}",
                findings.len(),
                root_causes[0]
            )
        } else {
            format!(
                "Активных замечаний: {active_findings_count} (всего {}), корневая причина: {}",
                findings.len(),
                root_causes[0]
            )
        }
    } else if en {
        format!("Checked subsystems: {checks_total}, findings: {active_findings_count}")
    } else {
        format!("Проверено подсистем: {checks_total}, замечаний: {active_findings_count}")
    };

    let fakeip_v4_doc = if d.settings.fakeip_inet4_range.trim().is_empty() {
        "198.18.0.0/15"
    } else {
        d.settings.fakeip_inet4_range.trim()
    };
    let wan_status = if !live.wan_healthy && live.wan_fail_streak > 0 {
        "err"
    } else {
        "ok"
    };
    let dns_status = if live.core_running && !live.dns_healthy && live.dns_fail_streak > 0 {
        "err"
    } else if (dns_upstream_warning && !live.dns_healthy)
        || (fip_cap > 0 && fip_used * 100 / fip_cap >= 85)
    {
        "warn"
    } else {
        "ok"
    };
    let outbounds_bad = findings.iter().any(|f| {
        f.suppressed_by.is_none()
            && (f.id.starts_with("outbound_")
                || f.id.starts_with("sub_empty_")
                || f.id.starts_with("quic_"))
    });
    let resources_bad = findings.iter().any(|f| {
        matches!(
            f.id.as_str(),
            "low_memory" | "core_memory_pressure" | "fd_exhaustion" | "nat_or_cap_pressure"
        )
    });
    let failover_backup = has_true_failover_backup(failover_val);

    DoctorSummary {
        root_causes,
        checks_passed,
        healthy,
        pipeline_nodes,
        summary,
        fakeip_v4_doc,
        wan_status,
        dns_status,
        outbounds_bad,
        resources_bad,
        failover_backup,
    }
}

#[inline(never)]
fn doctor_build_subsystems(
    ctx: &DoctorEvalCtx<'_>,
    s1_4: &DoctorSec1To4,
    s5_6: &DoctorSec5To6,
    s7_9: &DoctorSec7To9<'_>,
    s10_11b: &DoctorSec10To11b,
    sum: &DoctorSummary<'_>,
) -> Vec<Value> {
    let d = ctx.d;
    let live = ctx.live;
    let legacy_notrack_active = ctx.legacy_notrack_active;
    let pctx = ctx.pctx;
    let is_entware = ctx.is_entware;
    let is_iptables = ctx.is_iptables;
    let effective_nft_table_active = ctx.effective_nft_table_active;
    let dns_probe_addr = ctx.dns_probe_addr;
    let en = ctx.en;
    let proxy_mode = ctx.proxy_mode;
    let fakeip_enabled = ctx.fakeip_enabled;
    let enable_watchdog = ctx.enable_watchdog;
    let enabled_sections = ctx.enabled_sections;
    let total_sections = ctx.total_sections;
    let sources_len = ctx.sources_len;
    let balancers_len = ctx.balancers_len;
    let total_servers = ctx.total_servers;
    let enabled_servers = ctx.enabled_servers;
    let sys = ctx.sys;
    let bin_check_res = &s1_4.bin_check_res;
    let config_drift = s1_4.config_drift;
    let fw_rules_missing = s1_4.fw_rules_missing;
    let iptables_failure_summary = &s1_4.iptables_failure_summary;
    let fip_used = s5_6.fip_used;
    let fip_cap = s5_6.fip_cap;
    let fip_evictions = s5_6.fip_evictions;
    let pressure = s7_9.pressure;
    let fd_open = s7_9.fd_open;
    let fd_limit = s7_9.fd_limit;
    let nat_evictions = s7_9.nat_evictions;
    let cap_drops = s7_9.cap_drops;
    let anom_hosts = &s7_9.anom_hosts;
    let offload_any = s10_11b.offload_any;
    let flow_offload_sqm_conflict = s10_11b.flow_offload_sqm_conflict;
    let flow_offload_guard_missing = s10_11b.flow_offload_guard_missing;
    let odhcpd_ok = s10_11b.odhcpd_ok;
    let odhcpd_detail = &s10_11b.odhcpd_detail;
    let resolv_ok = s10_11b.resolv_ok;
    let dnsmasq_cascade_ok = s10_11b.dnsmasq_cascade_ok;
    let dnsmasq_cascade_reason = s10_11b.dnsmasq_cascade_reason;
    let fakeip_v4_doc = sum.fakeip_v4_doc;
    let wan_status = sum.wan_status;
    let dns_status = sum.dns_status;
    let outbounds_bad = sum.outbounds_bad;
    let resources_bad = sum.resources_bad;
    let failover_backup = sum.failover_backup;
    #[inline(never)]
    fn make_sub(
        name: impl Into<String>,
        status: &str,
        detail: impl Into<String>,
        fix_id: &str,
        fix_label: &str,
    ) -> Value {
        json!({
            "name": name.into(),
            "status": status,
            "detail": detail.into(),
            "fix_id": fix_id,
            "fix_label": fix_label,
        })
    }

    let mut subsystems = Vec::with_capacity(16);
    subsystems.push(make_sub(
        if en {
            "1. tachyon-core Engine & Binary"
        } else {
            "1. Ядро и бинарник tachyon-core"
        },
        if bin_check_res.is_err() {
            "err"
        } else if live.core_running && !config_drift {
            "ok"
        } else {
            "warn"
        },
        format!(
            "PID {} · RSS {} KB · reloads {}",
            live.core_pid.unwrap_or(0),
            live.core_rss_bytes / 1024,
            live.core_reload_count
        ),
        if bin_check_res.is_err() {
            "rollback_core_binary"
        } else if config_drift {
            "hot_reload_core"
        } else {
            "restart_core"
        },
        if bin_check_res.is_err() {
            if en {
                "Rollback binary"
            } else {
                "Откатить бинарник"
            }
        } else if config_drift {
            "Hot-Reload"
        } else if en {
            "Restart"
        } else {
            "Перезапустить"
        },
    ));
    subsystems.push(make_sub(
        if is_iptables {
            if en {
                "2. iptables / ipset Rules"
            } else {
                "2. Правила iptables / ipset"
            }
        } else if en {
            "2. nftables TProxy Table"
        } else {
            "2. Таблица nftables TProxy"
        },
        if fw_rules_missing { "err" } else { "ok" },
        if is_iptables {
            format!(
                "iptables ({}) · ipset:{} · tun:{}",
                proxy_mode,
                if pctx.has_ipset { "ok" } else { "missing" },
                if pctx.has_dev_tun { "ok" } else { "missing" }
            )
        } else {
            "inet TachyonTable :1602".to_string()
        },
        if is_iptables {
            "reconcile_firewall"
        } else {
            "reconcile_nftables"
        },
        if en {
            "Restore stack"
        } else {
            "Восстановить стек"
        },
    ));
    subsystems.push(make_sub(
        if fakeip_enabled {
            if en {
                format!("3. DNS & FakeIP ({fakeip_v4_doc})")
            } else {
                format!("3. DNS и FakeIP ({fakeip_v4_doc})")
            }
        } else {
            "3. DNS (RealIP)".to_string()
        },
        dns_status,
        if en {
            format!(
                "{dns_probe_addr} · {} ms · FakeIP {fip_used}/{fip_cap} (evictions {fip_evictions})",
                live.dns_probe_ms
            )
        } else {
            format!(
                "{dns_probe_addr} · {} мс · FakeIP {fip_used}/{fip_cap} (вытеснений {fip_evictions})",
                live.dns_probe_ms
            )
        },
        "flush_core_dns",
        if en {
            "Flush core DNS"
        } else {
            "Сбросить DNS ядра"
        },
    ));
    subsystems.push(make_sub(
        if en {
            "4. WAN Uplink"
        } else {
            "4. Внешний канал WAN"
        },
        wan_status,
        if en {
            format!(
                "TCP probe: {} ms (fail streak: {})",
                live.wan_probe_ms, live.wan_fail_streak
            )
        } else {
            format!(
                "TCP проба: {} мс (отказов подряд: {})",
                live.wan_probe_ms, live.wan_fail_streak
            )
        },
        "fix_wan_interface",
        if en {
            "Check gateway"
        } else {
            "Проверить шлюз"
        },
    ));
    subsystems.push(make_sub(
        if en {
            "5. Routing Sections"
        } else {
            "5. Секции маршрутизации"
        },
        if enabled_sections > 0 { "ok" } else { "warn" },
        if en {
            format!("Active {enabled_sections} of {total_sections}")
        } else {
            format!("Активно {enabled_sections} из {total_sections}")
        },
        "enable_default_desync",
        if en {
            "Enable sections"
        } else {
            "Включить секции"
        },
    ));
    subsystems.push(make_sub(
        if en {
            "6. Outbounds & Sources (DialErrorClass)"
        } else {
            "6. Узлы и Источники (DialErrorClass)"
        },
        if outbounds_bad { "warn" } else { "ok" },
        if en {
            format!("Sources: {sources_len} · anomalies: {}", anom_hosts.len())
        } else {
            format!("Источников: {sources_len} · аномалий: {}", anom_hosts.len())
        },
        "reset_outbound_pool",
        if en {
            "Reset outbound pool"
        } else {
            "Сбросить пул узлов"
        },
    ));
    subsystems.push(make_sub(
        if en {
            "7. Balancers & Failover"
        } else {
            "7. Балансировщики и Failover"
        },
        if failover_backup { "warn" } else { "ok" },
        if failover_backup {
            if en {
                "Backup node active".to_string()
            } else {
                "Активен резервный узел".to_string()
            }
        } else if en {
            format!("Configured: {balancers_len}")
        } else {
            format!("Алгоритмов: {balancers_len}")
        },
        "restore_primary_failover",
        if en {
            "Restore primary"
        } else {
            "Вернуть primary"
        },
    ));
    subsystems.push(make_sub(
        if en { "8. Inbound Servers & NAT" } else { "8. Входящие серверы и NAT" },
        if nat_evictions > 0 || cap_drops > 0 { "warn" } else { "ok" },
        if en {
            format!(
                "Active {enabled_servers}/{total_servers} · UDP NAT: {} (evictions {nat_evictions}) · cap drops {cap_drops}",
                live.udp_nat_active
            )
        } else {
            format!(
                "Активно {enabled_servers}/{total_servers} · UDP NAT: {} (вытеснений {nat_evictions}) · cap drops {cap_drops}",
                live.udp_nat_active
            )
        },
        "trim_core_memory",
        if en { "Trim stale NAT" } else { "Сбросить старые NAT" },
    ));
    subsystems.push(make_sub(
        if en {
            "9. RAM, FD & Buffers"
        } else {
            "9. Память ОЗУ, FD и буферы"
        },
        if resources_bad { "warn" } else { "ok" },
        if sys.mem_total_bytes > 0 && sys.mem_avail_unknown {
            if en {
                format!("RAM: n/a · {pressure} · FD {fd_open}/{fd_limit}")
            } else {
                format!("ОЗУ: н/д · {pressure} · FD {fd_open}/{fd_limit}")
            }
        } else if en {
            format!(
                "Free {} MB · {pressure} · FD {fd_open}/{fd_limit}",
                sys.mem_total_bytes.saturating_sub(sys.mem_used_bytes) / 1048576
            )
        } else {
            format!(
                "Свободно {} МБ · {pressure} · FD {fd_open}/{fd_limit}",
                sys.mem_total_bytes.saturating_sub(sys.mem_used_bytes) / 1048576
            )
        },
        "trim_core_memory",
        if en {
            "Trim memory"
        } else {
            "Сжать память"
        },
    ));
    subsystems.push(make_sub(
        if en {
            "10. NTP System Clock"
        } else {
            "10. Системное время NTP"
        },
        if unix_now_secs() > 1_700_000_000 {
            "ok"
        } else {
            "err"
        },
        if en {
            "Synced for TLS 1.3 / REALITY"
        } else {
            "Синхронизировано для TLS 1.3 / REALITY"
        },
        "fix_system_time",
        if en {
            "Sync NTP"
        } else {
            "Синхронизировать NTP"
        },
    ));
    subsystems.push(make_sub(
        if en {
            "11. Watchdog & LKG Snapshot"
        } else {
            "11. Watchdog и снимок LKG"
        },
        if !enable_watchdog || live.watchdog_restarts_10m > 0 {
            "warn"
        } else {
            "ok"
        },
        if en {
            format!(
                "{} · restarts 10m: {}",
                if live.watchdog_state.is_empty() {
                    "idle"
                } else {
                    &live.watchdog_state
                },
                live.watchdog_restarts_10m
            )
        } else {
            format!(
                "{} · рестартов за 10м: {}",
                if live.watchdog_state.is_empty() {
                    "idle"
                } else {
                    &live.watchdog_state
                },
                live.watchdog_restarts_10m
            )
        },
        "rollback_known_good",
        if en {
            "Rollback to LKG"
        } else {
            "Откат к LKG"
        },
    ));
    subsystems.push(make_sub(
        if en {
            "12. NAND Guard, Blackbox & Security"
        } else {
            "12. NAND Guard, Blackbox и Безопасность"
        },
        "ok",
        if en {
            format!(
                "Blackbox: {} · incidents: {} · honeypot: {}",
                live.blackboxes_count, live.incidents_count, live.honeypot_hits_count
            )
        } else {
            format!(
                "Blackbox: {} · инцидентов: {} · honeypot: {}",
                live.blackboxes_count, live.incidents_count, live.honeypot_hits_count
            )
        },
        "capture_blackbox",
        if en {
            "Capture Blackbox"
        } else {
            "Снять Blackbox"
        },
    ));
    if is_entware {
        let entware_dns_override = d.settings.entware_dns_mode.eq_ignore_ascii_case("override");
        let entware_dns_ok = effective_nft_table_active || entware_dns_override;
        subsystems.push(make_sub(
            if en {
                "13. Entware DNS Interception"
            } else {
                "13. Перехват DNS (Entware)"
            },
            if entware_dns_ok { "ok" } else { "warn" },
            if entware_dns_override {
                format!("override · {dns_probe_addr}")
            } else {
                format!("iptables TACHYON_DNS_NAT → {dns_probe_addr}")
            },
            "reconcile_firewall",
            if en {
                "Restore rules"
            } else {
                "Восстановить правила"
            },
        ));
    } else {
        let sub13_status = if dnsmasq_cascade_ok {
            "ok"
        } else if matches!(
            dnsmasq_cascade_reason,
            Some("dns_refused" | "dns_timeout" | "dnsmasq_stopped")
        ) {
            "err"
        } else {
            "warn"
        };
        let sub13_detail = if dnsmasq_cascade_ok {
            "noresolv=1 · 127.0.0.42#53"
        } else {
            match dnsmasq_cascade_reason {
                Some("dns_refused") => {
                    if en {
                        "dnsmasq 127.0.0.1:53 returned REFUSED (no upstream 127.0.0.42#53)"
                    } else {
                        "dnsmasq 127.0.0.1:53 отвечает REFUSED (нет upstream 127.0.0.42#53)"
                    }
                }
                Some("dns_timeout") => {
                    if en {
                        "dnsmasq 127.0.0.1:53 timed out on DNS probe"
                    } else {
                        "dnsmasq 127.0.0.1:53 не отвечает на DNS-запрос"
                    }
                }
                Some("dnsmasq_stale") => {
                    if en {
                        "dnsmasq started before tachyon.conf update (restart required)"
                    } else {
                        "dnsmasq запущен до обновления tachyon.conf (требуется перезапуск)"
                    }
                }
                Some("dnsmasq_stopped") => {
                    if en {
                        "dnsmasq is not running"
                    } else {
                        "Служба dnsmasq не запущена"
                    }
                }
                _ => {
                    if en {
                        "dnsmasq/127.0.0.42#53 cascade issue"
                    } else {
                        "Проблема каскада dnsmasq/127.0.0.42#53"
                    }
                }
            }
        };
        subsystems.push(make_sub(
            if en {
                "13. dnsmasq -> FakeIP Cascade"
            } else {
                "13. Каскад dnsmasq -> FakeIP"
            },
            sub13_status,
            sub13_detail,
            "fix_dnsmasq",
            if en {
                "Restart dnsmasq"
            } else {
                "Перезапустить dnsmasq"
            },
        ));
    }
    subsystems.push(make_sub(
        if en {
            "14. System /etc/resolv.conf"
        } else {
            "14. Системный /etc/resolv.conf"
        },
        if resolv_ok { "ok" } else { "warn" },
        if en {
            "Router host resolver"
        } else {
            "Резолвер хоста роутера"
        },
        "fix_resolv_symlink",
        if en {
            "Repair symlink"
        } else {
            "Починить симлинк"
        },
    ));
    if is_entware {
        let sub15_detail = if fw_rules_missing {
            let base = if en {
                "iptables TACHYON_* chains are inactive"
            } else {
                "Цепочки iptables TACHYON_* не активны"
            };
            match iptables_failure_summary {
                Some(summary) => format!("{base} ({summary})"),
                None => base.to_string(),
            }
        } else if en {
            "No iptables/netfilter conflicts detected".to_string()
        } else {
            "Конфликтов с iptables/netfilter не обнаружено".to_string()
        };
        subsystems.push(make_sub(
            if en {
                "15. Firewall Rules Check"
            } else {
                "15. Проверка правил Firewall"
            },
            if fw_rules_missing { "warn" } else { "ok" },
            sub15_detail,
            "reconcile_firewall",
            if en {
                "Restore rules"
            } else {
                "Восстановить правила"
            },
        ));
    } else {
        subsystems.push(make_sub(
            if en {
                "15. Firewall Conflicts (Flow Offloading)"
            } else {
                "15. Конфликты Firewall (Flow Offloading)"
            },
            if flow_offload_sqm_conflict || flow_offload_guard_missing {
                "warn"
            } else {
                "ok"
            },
            if flow_offload_sqm_conflict {
                if en {
                    "Flow Offloading active with SQM"
                } else {
                    "Обнаружен Flow Offloading при включённом SQM"
                }
            } else if flow_offload_guard_missing {
                if en {
                    "Flow Offloading guard missing in fw4 include"
                } else {
                    "Отсутствует правило исключения трафика Tachyon для Flow Offloading"
                }
            } else if offload_any {
                if en {
                    "Flow Offloading active in compatible mode (Tachyon flows excluded from fw4)"
                } else {
                    "Flow Offloading активен в совместимом режиме: трафик Tachyon исключён из flowtable fw4"
                }
            } else if en {
                "No conflicts with netfilter/TProxy detected"
            } else {
                "Конфликтов с netfilter/TProxy не обнаружено"
            },
            if flow_offload_guard_missing {
                "sync_flow_offload_guard"
            } else {
                "disable_flow_offloading"
            },
            if flow_offload_guard_missing {
                if en {
                    "Install Flow Offloading guard"
                } else {
                    "Установить защиту Flow Offloading"
                }
            } else if en {
                "Disable Flow Offloading"
            } else {
                "Отключить Flow Offloading"
            },
        ));
    }
    subsystems.push(make_sub(
        "16. odhcpd IPv6 DNS",
        if odhcpd_ok { "ok" } else { "warn" },
        odhcpd_detail,
        "heal_network_stack",
        if en {
            "Configure IPv6/DNS stack"
        } else {
            "Настроить стек IPv6/DNS"
        },
    ));
    subsystems.push(make_sub(
        if en {
            "17. Bypass-mark conntrack"
        } else {
            "17. Conntrack метки bypass"
        },
        if legacy_notrack_active { "warn" } else { "ok" },
        if legacy_notrack_active {
            if en {
                "Legacy tachyon_raw notrack table is active"
            } else {
                "Активна устаревшая таблица notrack tachyon_raw"
            }
        } else if en {
            "No legacy notrack table interfering with core sockets"
        } else {
            "Устаревших notrack-таблиц, ломающих сокеты ядра, нет"
        },
        "heal_network_stack",
        if en {
            "Rebuild network stack"
        } else {
            "Пересобрать сетевой стек"
        },
    ));

    subsystems
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn assemble_doctor_report_core(
    state: &Arc<AppState>,
    d: &RouterStoreData,
    balancers_count: usize,
    live: &DoctorLiveSnapshot,
    resolved_bin_path: Option<&str>,
    health_val: Option<Value>,
    anomalies_val: Option<Value>,
    flight_val: Option<Value>,
    failover_val: Option<Value>,
    odhcpd_present: bool,
    dhcp_raw: &str,
    fw4_guard_ok: bool,
    legacy_notrack_active: bool,
    pctx: &PlatformDoctorContext,
    dnsmasq_cascade_override: Option<&net_stack::DnsmasqCascadeStatus>,
    iptables_check: Option<&crate::net_stack_iptables::IptablesActiveCheck>,
    quic_audit_opt: Option<&QuicConfigAuditSnapshot>,
    #[cfg(feature = "monitoring-full")] dns_path_opt: Option<&crate::dns_doctor::DnsPathReport>,
) -> DoctorReport {
    let owned_quic_audit;
    let quic_audit = match quic_audit_opt {
        Some(qa) => qa,
        None => {
            owned_quic_audit = extract_quic_config_audit_snapshot(d);
            &owned_quic_audit
        }
    };
    let inbound_only_wireguard_tags =
        read_inbound_only_wireguard_endpoint_tags(&d.settings.core_config_path);
    let is_entware = pctx.platform.is_entware();
    let is_iptables = pctx.firewall_kind == crate::platform::FirewallKind::Iptables;
    let effective_nft_table_active = if is_iptables {
        iptables_check.map_or(live.nft_table_active, |c| c.active)
    } else {
        live.nft_table_active
    };
    let dns_probe_addr = local_dns_probe_addr_for(pctx.platform, &d.settings);
    let en = is_en_lang(&d.settings.lang);
    let empty_subs: Vec<(String, String)> = d
        .outbound_sources
        .iter()
        .filter(|s| {
            s.enabled
                && s.source_type == "subscription"
                && s.cached_nodes.is_empty()
                && s.proxy_links.is_empty()
        })
        .map(|s| (s.id.clone(), s.name.clone()))
        .collect();
    let (total_servers, enabled_servers) = if crate::store::HAS_SERVER_INBOUNDS {
        d.preserved_servers_counts()
    } else {
        (0, 0)
    };
    let sys = sys_info::collect_host_info();
    let checks_total = 17usize;
    let ctx = DoctorEvalCtx {
        state,
        d,
        live,
        resolved_bin_path,
        health_val: health_val.as_ref(),
        anomalies_val: anomalies_val.as_ref(),
        flight_val: flight_val.as_ref(),
        failover_val: failover_val.as_ref(),
        odhcpd_present,
        dhcp_raw,
        fw4_guard_ok,
        legacy_notrack_active,
        pctx,
        dnsmasq_cascade_override,
        iptables_check,
        quic_audit,
        #[cfg(feature = "monitoring-full")]
        dns_path_opt,
        inbound_only_wireguard_tags: &inbound_only_wireguard_tags,
        is_entware,
        is_iptables,
        effective_nft_table_active,
        dns_probe_addr,
        en,
        core_bin_path: &d.settings.core_bin_path,
        proxy_mode: &d.settings.proxy_mode,
        smart_queue: d.settings.smart_queue,
        bootstrap_dns_empty: d.settings.bootstrap_dns_servers.is_empty(),
        fakeip_enabled: d.settings.fakeip_enabled,
        enable_watchdog: d.settings.enable_watchdog,
        enabled_sections: d.sections.iter().filter(|s| s.enabled).count(),
        total_sections: d.sections.len(),
        empty_subs: &empty_subs,
        sources_len: d.outbound_sources.len(),
        balancers_len: balancers_count,
        total_servers,
        enabled_servers,
        sys: &sys,
        checks_total,
    };

    let mut findings = Vec::new();
    let s1_4 = doctor_check_core_and_firewall(&ctx, &mut findings);
    let s5_6 = doctor_check_dns_and_sections(&ctx, &mut findings);
    let s7_9 = doctor_check_resources_and_outbounds(&ctx, &mut findings);
    let s10_11b = doctor_check_offload_and_platform(&ctx, &mut findings);
    doctor_check_runtime_and_rulesets(&ctx, &mut findings);
    let sum = doctor_build_pipeline_and_summary(&ctx, &mut findings, &s1_4, &s5_6, &s7_9);
    let subsystems = doctor_build_subsystems(&ctx, &s1_4, &s5_6, &s7_9, &s10_11b, &sum);

    DoctorReport {
        healthy: sum.healthy,
        timestamp: unix_now_secs(),
        checks_total,
        checks_passed: sum.checks_passed,
        subsystems,
        findings,
        summary: sum.summary,
        pipeline_nodes: sum.pipeline_nodes,
        root_causes: sum.root_causes,
        #[cfg(feature = "monitoring-full")]
        dns_path: dns_path_opt.cloned(),
    }
}

async fn rollback_snapshot_boxed(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    prev: Box<RouterStoreData>,
) -> bool {
    if Box::pin(transaction::commit_transaction(state, *prev))
        .await
        .is_ok()
    {
        let _ = Box::pin(core.apply_or_reload()).await;
        true
    } else {
        false
    }
}

async fn commit_and_reload_boxed(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    reload: bool,
    mutate: impl FnOnce(&mut RouterStoreData),
) -> anyhow::Result<()> {
    let mut candidate = Box::new(state.data.read().await.clone());
    mutate(&mut candidate);
    Box::pin(transaction::commit_transaction(state, *candidate)).await?;
    if reload {
        Box::pin(core.apply_or_reload()).await?;
    }
    Ok(())
}

#[inline(never)]
fn qf_core_start(
    core: &Arc<CoreManager>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send + '_>> {
    Box::pin(core.start())
}

#[inline(never)]
fn qf_core_stop(
    core: &Arc<CoreManager>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send + '_>> {
    Box::pin(core.stop())
}

#[inline(never)]
fn qf_core_reload(
    core: &Arc<CoreManager>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send + '_>> {
    Box::pin(core.apply_or_reload())
}

#[inline(never)]
fn qf_apply_net_stack(
    snap: &RouterStoreData,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send + '_>> {
    Box::pin(net_stack::reconcile_network_stack(snap))
}

#[inline(never)]
fn qf_commit_and_reload<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    reload: bool,
    mutate: fn(&mut RouterStoreData),
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send + 'a>> {
    Box::pin(commit_and_reload_boxed(state, core, reload, mutate))
}

#[inline(never)]
fn qf_refresh_subs(
    core: &Arc<CoreManager>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<usize>> + Send + '_>> {
    Box::pin(core.refresh_all_subscriptions())
}

#[inline(never)]
fn qf_component_action<'a>(
    core: &'a Arc<CoreManager>,
    comp: &'a str,
    act: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Value> + Send + 'a>> {
    Box::pin(core.component_action(comp, act, None))
}

#[inline(never)]
fn qf_capture_blackbox<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    reason: &'a str,
) -> std::pin::Pin<
    Box<
        dyn std::future::Future<Output = anyhow::Result<crate::store::BlackboxSummary>> + Send + 'a,
    >,
> {
    Box::pin(watchdog::capture_blackbox(state, core, reason))
}

#[inline(never)]
fn qf_commit_tx(
    state: &Arc<AppState>,
    data: Box<RouterStoreData>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send + '_>> {
    Box::pin(async move {
        transaction::commit_transaction(state, *data).await?;
        Ok(())
    })
}

#[inline(never)]
fn qf_sync_flow_offload(
    snap: &RouterStoreData,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + '_>> {
    Box::pin(net_stack::sync_fw4_flow_offload_guard(snap))
}

#[inline(never)]
fn qf_single<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    fix_id: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<String>> + Send + 'a>> {
    Box::pin(apply_quick_fix_single(state, core, fix_id))
}

#[inline(never)]
fn is_builtin_non_proxy_outbound(tag: &str) -> bool {
    matches!(
        tag.trim().to_ascii_lowercase().as_str(),
        "block" | "block-out" | "reject" | "dns" | "dns-out"
    )
}

fn apply_fix_dnsmasq_dropins(
    store: &RouterStoreData,
    conf_dirs: &[std::path::PathBuf],
    adguard_mode: bool,
) {
    if adguard_mode {
        for dir in conf_dirs {
            let _ = std::fs::remove_file(dir.join("tachyon.conf"));
        }
        return;
    }
    let dropin = crate::net_stack::build_dnsmasq_dropin_config(store);
    for dir in conf_dirs {
        if dir.is_dir() {
            let conf_path = dir.join("tachyon.conf");
            let _ = crypto_gen::write_file_with_mode_if_changed(&conf_path, &dropin, 0o644);
        }
    }
}

pub async fn apply_quick_fix(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    fix_id: &str,
) -> anyhow::Result<String> {
    if fix_id.contains(',') {
        let mut results = Vec::new();
        for part in fix_id.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let msg = qf_single(state, core, part).await?;
            results.push(msg);
        }
        anyhow::ensure!(!results.is_empty(), "Пустой список действий quick_fix");
        return Ok(results.join("; "));
    }
    qf_single(state, core, fix_id).await
}

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
pub(crate) fn check_routing_table_rules_output(
    ip_rule_out: &str,
    ip_route_out: &str,
    proxy_mode: &str,
) -> Result<(), String> {
    let mode = proxy_mode.trim().to_ascii_lowercase();
    if mode == "tproxy" || mode == "ebpf" {
        let has_rule = ip_rule_out.lines().any(|l| {
            let low = l.to_ascii_lowercase();
            (low.contains("fwmark") || low.contains("mark")) && low.contains("lookup 100")
        });
        let has_local_route = ip_route_out
            .lines()
            .any(|l| l.contains("local") && l.contains("dev lo"));
        if !has_rule {
            return Err("В `ip rule show` отсутствует правило fwmark -> lookup 100".to_string());
        }
        if !has_local_route {
            return Err("В `ip route show table 100` отсутствует local маршрут dev lo".to_string());
        }
    }
    Ok(())
}

pub(crate) fn parse_http_date_rfc2822(raw: &str) -> Option<i64> {
    // Example: "Sun, 19 Dec 2026 09:44:11 GMT"
    let parts: Vec<&str> = raw.split_whitespace().collect();
    if parts.len() < 5 {
        return None;
    }
    let idx = if parts[0].ends_with(',') { 1 } else { 0 };
    let day: i64 = parts.get(idx)?.parse().ok()?;
    let month: i64 = match parts.get(idx + 1)?.to_ascii_lowercase().as_str() {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };
    let year: i64 = parts.get(idx + 2)?.parse().ok()?;
    let hms: Vec<&str> = parts.get(idx + 3)?.split(':').collect();
    if hms.len() != 3 {
        return None;
    }
    let hour: i64 = hms[0].parse().ok()?;
    let min: i64 = hms[1].parse().ok()?;
    let sec: i64 = hms[2].parse().ok()?;
    if !(1..=31).contains(&day) || year < 1970 || hour > 23 || min > 59 || sec > 60 {
        return None;
    }
    // Howard Hinnant days_from_civil algorithm (Gregorian calendar).
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * m + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hour * 3_600 + min * 60 + sec)
}

async fn fetch_http_date_unix(addr: &str) -> Option<i64> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::time::timeout(Duration::from_secs(3), TcpStream::connect(addr))
        .await
        .ok()?
        .ok()?;
    let req = b"HEAD / HTTP/1.0\r\nHost: 1.1.1.1\r\nConnection: close\r\n\r\n";
    tokio::time::timeout(Duration::from_secs(2), stream.write_all(req))
        .await
        .ok()?
        .ok()?;
    let mut buf = [0u8; 1024];
    let n = tokio::time::timeout(Duration::from_secs(2), stream.read(&mut buf))
        .await
        .ok()?
        .ok()?;
    let resp = String::from_utf8_lossy(&buf[..n]);
    for line in resp.lines() {
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("date")
        {
            return parse_http_date_rfc2822(v.trim());
        }
    }
    None
}

pub(crate) fn repair_busybox_ip_symlink_in(
    symlink_path: &Path,
    real_bin: &Path,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        real_bin.is_file(),
        "Целевой бинарник {} не найден",
        real_bin.display()
    );
    #[cfg(unix)]
    {
        let tmp = symlink_path.with_extension("tachyon-tmp");
        let _ = std::fs::remove_file(&tmp);
        std::os::unix::fs::symlink(real_bin, &tmp)?;
        if let Err(e) = std::fs::rename(&tmp, symlink_path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e.into());
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = symlink_path;
        Ok(())
    }
}

pub(crate) fn cleanup_tmpfs_dir_in(dir: &Path) -> u64 {
    let mut freed = 0u64;
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut blackboxes: Vec<(std::time::SystemTime, PathBuf, u64)> = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".log.prev")
            || name.ends_with(".tmp")
            || name.starts_with("warp-probe-")
            || name.starts_with("fuzzer-tmp-")
        {
            let sz = meta.len();
            if std::fs::remove_file(&path).is_ok() {
                freed = freed.saturating_add(sz);
            }
        } else if name.starts_with("blackbox-") && name.ends_with(".json") {
            let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            blackboxes.push((mtime, path, meta.len()));
        }
    }
    if blackboxes.len() > 2 {
        blackboxes.sort_by_key(|(mt, _, _)| *mt);
        let remove_count = blackboxes.len() - 2;
        for (_, path, sz) in blackboxes.into_iter().take(remove_count) {
            if std::fs::remove_file(&path).is_ok() {
                freed = freed.saturating_add(sz);
            }
        }
    }
    freed
}

pub(crate) fn select_non_colliding_fakeip_cidr_with(
    current: &str,
    collides: impl Fn(&str) -> bool,
) -> Option<&'static str> {
    const CANDIDATES: &[&str] = &[
        "198.18.0.0/15",
        "198.19.0.0/16",
        "198.18.64.0/18",
        "240.0.0.0/16",
    ];
    CANDIDATES
        .iter()
        .copied()
        .find(|c| *c != current.trim() && !collides(c))
}

fn clamp_hysteria_json_str(raw: &mut String, cap_mbps: u64) -> usize {
    let mut changed = 0usize;
    if let Ok(mut v) = serde_json::from_str::<Value>(raw.trim())
        && let Some(obj) = v.as_object_mut()
    {
        let proto = obj
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        if proto.contains("hysteria") {
            let mut touched = false;
            if json_u64_flexible(obj.get("up_mbps")).is_some_and(|n| n > 1000) {
                obj.insert("up_mbps".to_string(), json!(cap_mbps));
                changed += 1;
                touched = true;
            }
            if json_u64_flexible(obj.get("down_mbps")).is_some_and(|n| n > 1000) {
                obj.insert("down_mbps".to_string(), json!(cap_mbps));
                changed += 1;
                touched = true;
            }
            if touched && let Ok(s) = serde_json::to_string(&v) {
                *raw = s;
            }
        }
    }
    changed
}

pub(crate) fn clamp_hysteria2_brutal_in_store(store: &mut RouterStoreData, cap_mbps: u64) -> usize {
    let mut changed = 0usize;
    #[cfg(feature = "server-inbounds")]
    for srv in &mut store.servers {
        if srv.hysteria2_up_mbps > 1000 {
            srv.hysteria2_up_mbps = cap_mbps;
            changed += 1;
        }
        if srv.hysteria2_down_mbps > 1000 {
            srv.hysteria2_down_mbps = cap_mbps;
            changed += 1;
        }
    }
    for src in &mut store.outbound_sources {
        for raw in &mut src.outbound_jsons {
            changed += clamp_hysteria_json_str(raw, cap_mbps);
        }
    }
    changed
}

fn normalize_masque_json_str(raw: &mut String) -> usize {
    let mut changed = 0usize;
    if let Ok(mut v) = serde_json::from_str::<Value>(raw.trim())
        && let Some(obj) = v.as_object_mut()
    {
        let proto = obj
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        if proto == "masque"
            && let Some(mtu) = json_u64_flexible(obj.get("mtu"))
        {
            if mtu > 1420 {
                obj.insert("mtu".to_string(), json!(1360));
                changed += 1;
            } else if mtu > 0 && mtu < 1200 {
                obj.insert("mtu".to_string(), json!(1280));
                changed += 1;
            }
            if changed > 0
                && let Ok(s) = serde_json::to_string(&v)
            {
                *raw = s;
            }
        }
    }
    changed
}

pub(crate) fn normalize_masque_mtu_in_store(store: &mut RouterStoreData) -> usize {
    let mut changed = 0usize;
    for src in &mut store.outbound_sources {
        if src.source_type.eq_ignore_ascii_case("masque") {
            if src.masque_mtu > 1420 {
                src.masque_mtu = 1360;
                changed += 1;
            } else if src.masque_mtu > 0 && src.masque_mtu < 1200 {
                src.masque_mtu = 1280;
                changed += 1;
            }
        }
        for raw in &mut src.outbound_jsons {
            changed += normalize_masque_json_str(raw);
        }
        for raw in &mut src.masque_configs {
            changed += normalize_masque_json_str(raw);
        }
    }
    changed
}

pub(crate) fn relax_quic_urltest_in_store(
    store: &mut RouterStoreData,
    target_id: Option<&str>,
) -> usize {
    let mut changed = 0usize;
    for bal in &mut store.balancers {
        if let Some(tid) = target_id
            && bal.id != tid
            && bal.name != tid
        {
            continue;
        }
        let mut modified = false;
        if bal.check_interval > 0 && bal.check_interval < 60 {
            bal.check_interval = 60;
            modified = true;
        }
        if parse_probe_interval_secs(&bal.urltest_active_check_interval).is_some_and(|s| s < 60) {
            bal.urltest_active_check_interval = "60s".to_string();
            modified = true;
        }
        if bal.tolerance < 150 {
            bal.tolerance = 150;
            modified = true;
        }
        if modified {
            changed += 1;
        }
    }
    changed
}

pub(crate) fn reorder_shadowed_sections_in_store(store: &mut RouterStoreData) -> usize {
    let mut first_catchall: Option<usize> = None;
    for (idx, sec) in store.sections.iter().enumerate() {
        if sec.enabled && sec.match_all {
            first_catchall = Some(idx);
            break;
        }
    }
    let Some(ca_idx) = first_catchall else {
        return 0;
    };
    let mut to_move = Vec::new();
    for (idx, sec) in store.sections.iter().enumerate().skip(ca_idx + 1) {
        if sec.enabled
            && !sec.match_all
            && !matches!(
                sec.action.trim().to_ascii_lowercase().as_str(),
                "dns" | "hosts"
            )
        {
            to_move.push(idx);
        }
    }
    if to_move.is_empty() {
        return 0;
    }
    let moved_count = to_move.len();
    let mut moved_sections = Vec::with_capacity(moved_count);
    for &idx in to_move.iter().rev() {
        moved_sections.push(store.sections.remove(idx));
    }
    moved_sections.reverse();
    for (offset, sec) in moved_sections.into_iter().enumerate() {
        store.sections.insert(ca_idx + offset, sec);
    }
    moved_count
}

fn spawn_detached_daemon_restart(init_script: &Path) -> anyhow::Result<()> {
    #[cfg(unix)]
    {
        let script = format!(
            "sleep 1; '{}' restart >/dev/null 2>&1",
            init_script.display()
        );
        std::process::Command::new("/bin/sh")
            .args(["-c", &script])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = init_script;
        Ok(())
    }
}

#[inline(never)]
fn core_health_ok_boxed<'a>(
    core: &'a Arc<CoreManager>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + 'a>> {
    Box::pin(async move { core.get_core_health().await.is_ok() })
}

#[inline(never)]
fn qf_part_prefix_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    fix_id: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<anyhow::Result<String>>> + Send + 'a>>
{
    Box::pin(qf_part_prefix(state, core, fix_id))
}

#[inline(never)]
fn qf_part_core_dns_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    fix_id: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<String>> + Send + 'a>> {
    Box::pin(qf_part_core_dns(state, core, fix_id))
}

#[inline(never)]
fn qf_part_runtime_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    fix_id: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<String>> + Send + 'a>> {
    Box::pin(qf_part_runtime(state, core, fix_id))
}

#[inline(never)]
fn qf_part_tuning_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    fix_id: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<String>> + Send + 'a>> {
    Box::pin(qf_part_tuning(state, core, fix_id))
}

async fn apply_quick_fix_single(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    fix_id: &str,
) -> anyhow::Result<String> {
    if let Some(res) = qf_part_prefix_boxed(state, core, fix_id).await {
        return res;
    }
    match fix_id {
        "restart_core"
        | "start_core"
        | "start_tachyon_core"
        | "hot_reload_core"
        | "doctor_fix"
        | "heal_network_stack"
        | "rebuild_rules"
        | "reset_firewall"
        | "reconcile_nftables"
        | "reconcile_firewall"
        | "fix_bootstrap_dns"
        | "switch_to_doh"
        | "clear_dns_cache"
        | "restart_core_dns"
        | "restart_tachyon_core_dns"
        | "flush_core_dns"
        | "fix_dnsmasq"
        | "fix_odhcpd_ipv6_dns"
        | "fix_resolv_symlink"
        | "start_watchdog"
        | "optimize_memory"
        | "trim_core_memory"
        | "optimize_mtu"
        | "flush_conntrack" => qf_part_core_dns_boxed(state, core, fix_id).await,
        "fix_system_time"
        | "update_subscriptions"
        | "restart_providers"
        | "fix_wan_interface"
        | "fix_gateway"
        | "restart_network"
        | "reset_outbound_pool"
        | "restore_primary_failover"
        | "rollback_core_binary"
        | "capture_blackbox"
        | "restore_native_internet"
        | "enable_safe_bypass"
        | "flush_nftables"
        | "enable_autostart"
        | "enable_default_desync"
        | "rollback_known_good"
        | "fix_uci_config"
        | "restore_lkg"
        | "switch_core_full"
        | "fix_fakeip_cidr"
        | "fix_ip_symlink"
        | "restart_tachyon_daemon"
        | "repair_warp_auto" => qf_part_runtime_boxed(state, core, fix_id).await,
        "fix_quic_brutal_rate"
        | "fix_masque_mtu"
        | "fix_quic_urltest"
        | "enable_fakeip_for_domain_sections"
        | "repair_tun_or_switch_tproxy"
        | "install_entware_netfilter_pkgs"
        | "cleanup_tmpfs_artifacts"
        | "update_rulesets"
        | "restart_stream_service"
        | "fix_route_guard_order"
        | "ack_store_recovery"
        | "upgrade_core"
        | "sync_flow_offload_guard"
        | "disable_flow_offloading" => qf_part_tuning_boxed(state, core, fix_id).await,
        _ => anyhow::bail!("Неизвестный код быстрого исправления: {fix_id}"),
    }
}

async fn qf_part_prefix(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    fix_id: &str,
) -> Option<anyhow::Result<String>> {
    if let Some(src_id) = fix_id.strip_prefix("repair_warp_auto:") {
        let src_id = src_id.trim();
        if src_id.is_empty() {
            return Some(Err(anyhow::anyhow!(
                "Пустой source_id для repair_warp_auto"
            )));
        }
        #[cfg(feature = "warp-auto")]
        {
            let _ = crate::warp_auto::clear_source_backoff(state, src_id);
            let res = Box::pin(crate::warp_auto::start_warp_auto_scan_async(
                core, src_id, true,
            ))
            .await;
            let ok = res.get("success").and_then(Value::as_bool).unwrap_or(false)
                || res.get("ok").and_then(Value::as_bool).unwrap_or(false);
            if !ok {
                return Some(Err(anyhow::anyhow!(
                    "{}",
                    res.get("error")
                        .and_then(Value::as_str)
                        .unwrap_or("не удалось запустить WARP Auto скан")
                )));
            }
            return Some(Ok(format!(
                "Пауза ошибок сброшена и запущено сканирование WARP Auto '{src_id}'"
            )));
        }
        #[cfg(not(feature = "warp-auto"))]
        {
            let _ = (state, core);
            return Some(Err(anyhow::anyhow!(
                "Модуль WARP Auto недоступен в сборке Light"
            )));
        }
    }

    if let Some(bal_id) = fix_id.strip_prefix("fix_quic_urltest:") {
        let bal_id = bal_id.trim();
        if bal_id.is_empty() {
            return Some(Err(anyhow::anyhow!(
                "Пустой balancer_id для fix_quic_urltest"
            )));
        }
        let mut changed = 0usize;
        let mut candidate = Box::new(state.data.read().await.clone());
        changed += relax_quic_urltest_in_store(&mut candidate, Some(bal_id));
        if changed > 0 {
            if let Err(e) = Box::pin(transaction::commit_transaction(state, *candidate)).await {
                return Some(Err(e));
            }
            if let Err(e) = Box::pin(core.apply_or_reload()).await {
                return Some(Err(e));
            }
        }
        return Some(Ok(format!(
            "Параметры urltest для балансировщика '{bal_id}' смягчены (>= 60 с, tolerance >= 150 мс; изменений: {changed})"
        )));
    }

    if let Some(group) = fix_id.strip_prefix("stabilize_flapping_group:") {
        let group = group.trim();
        if group.is_empty() {
            return Some(Err(anyhow::anyhow!(
                "Пустая группа для stabilize_flapping_group"
            )));
        }
        let kicked = core
            .kick_core_filtered(None, None, Some(group), Some(30_000))
            .await
            .ok()
            .and_then(|v| v.get("closed").and_then(Value::as_u64))
            .unwrap_or(0);
        let mut candidate = Box::new(state.data.read().await.clone());
        let relaxed = relax_quic_urltest_in_store(&mut candidate, Some(group));
        if relaxed > 0 {
            if let Err(e) = Box::pin(transaction::commit_transaction(state, *candidate)).await {
                return Some(Err(e));
            }
            if let Err(e) = Box::pin(core.apply_or_reload()).await {
                return Some(Err(e));
            }
        }
        state
            .live
            .write()
            .await
            .group_selection_history
            .remove(group);
        return Some(Ok(format!(
            "Группа '{group}' стабилизирована (закрыто зависших сессий: {kicked}, обновлено балансировщиков: {relaxed})"
        )));
    }

    if let Some(tag) = fix_id.strip_prefix("reset_outbound_pool:") {
        let tag = tag.trim();
        if tag.is_empty() {
            return Some(Err(anyhow::anyhow!(
                "Пустой тег outbound для reset_outbound_pool"
            )));
        }
        let res = match core.reset_core_outbound(tag, true, None).await {
            Ok(v) => v,
            Err(e) => return Some(Err(e)),
        };
        let kicked = core
            .kick_core_filtered(None, None, Some(tag), Some(30_000))
            .await
            .ok()
            .and_then(|v| v.get("closed").and_then(Value::as_u64))
            .unwrap_or(0);
        let closed = res
            .get("closed_sessions")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        return Some(Ok(format!(
            "Пул узла '{tag}' сброшен (rebind/probe, закрыто сессий: {}, зависших: {kicked})",
            closed
        )));
    }

    None
}

async fn qf_part_core_dns(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    fix_id: &str,
) -> anyhow::Result<String> {
    match fix_id {
        "restart_core" | "start_core" | "start_tachyon_core" => {
            qf_core_start(core).await?;
            Ok("Ядро tachyon-core перезапущено и синхронизировано".to_string())
        }
        "hot_reload_core" => {
            qf_core_reload(core).await?;
            Ok("Конфигурация ядра обновлена через Hot-Reload".to_string())
        }
        "doctor_fix" => {
            if qf_core_reload(core).await.is_err() {
                let _ = qf_component_action(core, "lists", "update").await;
                qf_core_reload(core).await?;
            }
            Ok("Выполнено автовосстановление конфигурации, правил IPv6 и списков".to_string())
        }
        "heal_network_stack" | "rebuild_rules" | "reset_firewall" | "reconcile_nftables"
        | "reconcile_firewall" => {
            let snap = Box::new(state.data.read().await.clone());
            qf_apply_net_stack(&snap).await?;
            state.live.write().await.nft_table_active = net_stack::check_nft_table_active().await;
            if crate::platform::firewall_kind() == crate::platform::FirewallKind::Iptables {
                Ok("Сетевой стек (цепочки iptables/ipset и ip rule) перестроен".to_string())
            } else {
                Ok("Сетевой стек (inet TachyonTable и ip rule) перестроен".to_string())
            }
        }
        "fix_bootstrap_dns" => {
            let candidates = [
                "77.88.8.8",
                "1.1.1.1",
                "9.9.9.9",
                "8.8.8.8",
                "77.88.8.1",
                "223.5.5.5",
            ];
            let mut healthy_servers: Vec<String> = Vec::new();
            #[cfg(feature = "monitoring-full")]
            for ip in candidates {
                let target = format!("{ip}:53").parse();
                if let Ok(addr) = target
                    && let Ok(obs) = tokio::time::timeout(
                        Duration::from_millis(1200),
                        crate::dns_doctor::probe_dns_udp_classified(addr, "ya.ru", ""),
                    )
                    .await
                    && obs.classification == "ok"
                {
                    healthy_servers.push(ip.to_string());
                    if healthy_servers.len() >= 2 {
                        break;
                    }
                }
            }
            #[cfg(not(feature = "monitoring-full"))]
            for ip in candidates {
                if let Ok(addr) = format!("{ip}:53").parse() {
                    let (ok, _) = watchdog::probe_local_dns_health(addr, "ya.ru").await;
                    if ok {
                        healthy_servers.push(ip.to_string());
                        if healthy_servers.len() >= 2 {
                            break;
                        }
                    }
                }
            }
            let selected = if healthy_servers.is_empty() {
                vec!["77.88.8.8".to_string(), "1.1.1.1".to_string()]
            } else {
                healthy_servers
            };
            let selected_disp = selected.join(" / ");
            let mut candidate = Box::new(state.data.read().await.clone());
            candidate.settings.bootstrap_dns_servers = selected;
            Box::pin(transaction::commit_transaction(state, *candidate)).await?;
            Box::pin(core.apply_or_reload()).await?;
            Ok(format!(
                "Bootstrap DNS обновлён на проверенные серверы: {selected_disp}"
            ))
        }
        "switch_to_doh" => {
            qf_commit_and_reload(state, core, true, |c| {
                c.settings.dns_type = "doh".to_string();
                c.settings.dns_servers = vec![
                    "https://1.1.1.1/dns-query".to_string(),
                    "https://dns.google/dns-query".to_string(),
                ];
            })
            .await?;
            Ok("DNS переключён на защищённый DoH (Cloudflare + Google)".to_string())
        }
        "clear_dns_cache" | "restart_core_dns" | "restart_tachyon_core_dns" | "flush_core_dns" => {
            let mut msg_parts = Vec::new();
            match core.flush_core_dns("all").await {
                Ok(v) => {
                    let evicted = v.get("evicted_cache").and_then(Value::as_u64).unwrap_or(0);
                    msg_parts.push(format!(
                        "DNS-кэш и апстримы ядра очищены (записей: {evicted})"
                    ));
                }
                Err(e) => msg_parts.push(format!("Сброс DNS ядра не выполнен: {e}")),
            }
            if fix_id != "flush_core_dns" && !cfg!(windows) && !crate::platform::is_entware() {
                let _ = Command::new("/etc/init.d/dnsmasq")
                    .arg("restart")
                    .status()
                    .await;
                msg_parts.push("dnsmasq перезапущен".to_string());
            }
            Ok(msg_parts.join("; "))
        }
        "fix_dnsmasq" => {
            if crate::platform::is_entware() {
                let _ = core.flush_core_dns("all").await;
                return Ok(
                    "Среда Entware: DNS-кэш ядра очищен (OpenWrt dnsmasq не используется)"
                        .to_string(),
                );
            }
            let snap = Box::new(state.data.read().await.clone());
            if !cfg!(windows) {
                if !snap.settings.dont_touch_dhcp {
                    let (_, adguard_mode) =
                        crate::net_stack::sync_dnsmasq_uci_for_settings(&snap.settings)
                            .await
                            .unwrap_or((false, false));
                    let dirs = crate::net_stack::collect_dnsmasq_conf_dirs_in(
                        std::path::Path::new("/tmp"),
                    );
                    apply_fix_dnsmasq_dropins(&snap, &dirs, adguard_mode);
                    if !adguard_mode {
                        let _ = crate::net_stack::wait_local_dns_ready(
                            &snap,
                            Duration::from_millis(1200),
                        )
                        .await;
                    }
                }
                crate::net_stack::run_dnsmasq_init("restart").await;
                let (cascade_ok, reason) = Box::pin(crate::net_stack::check_dnsmasq_cascade_live())
                    .await
                    .evaluate();
                anyhow::ensure!(
                    cascade_ok,
                    "После перезапуска dnsmasq каскад всё ещё неисправен ({})",
                    reason.unwrap_or("unknown")
                );
            }
            Ok("Конфигурация dnsmasq (tachyon.conf) проверена и служба перезапущена".to_string())
        }
        "fix_odhcpd_ipv6_dns" => {
            if crate::platform::is_entware() {
                return Ok("Среда Entware: OpenWrt odhcpd не используется".to_string());
            }
            let snap = Box::new(state.data.read().await.clone());
            let wan6 = crate::store::probe_wan6_runtime_state();
            let ipv6_state =
                crate::store::resolve_effective_ipv6_state(&snap.settings, wan6.wan6_available);
            if !cfg!(windows) {
                Box::pin(crate::net_stack::sync_odhcpd_lan_ipv6(&snap, ipv6_state)).await;
                let dhcp_raw = std::fs::read_to_string("/etc/config/dhcp").unwrap_or_default();
                let (ok, detail) = evaluate_odhcpd_ipv6_dns(&dhcp_raw, true);
                anyhow::ensure!(ok, "Настройка IPv6 DNS в odhcpd не подтверждена: {detail}");
            }
            Ok("IPv6 DNS в odhcpd (ra_dns / list dns) синхронизирован".to_string())
        }
        "fix_resolv_symlink" => {
            if !cfg!(windows) {
                let dont_touch = state.data.read().await.settings.dont_touch_dhcp;
                let target = if dont_touch
                    && std::path::Path::new("/tmp/resolv.conf.d/resolv.conf.auto").exists()
                {
                    "/tmp/resolv.conf.d/resolv.conf.auto"
                } else {
                    let local_resolv = std::path::Path::new("/tmp/resolv.conf");
                    let cur = std::fs::read_to_string(local_resolv).unwrap_or_default();
                    let needs_local =
                        cur.trim().is_empty() || (!dont_touch && !cur.contains("127.0.0.1"));
                    if needs_local {
                        crypto_gen::write_file_with_mode_if_changed(
                            local_resolv,
                            "search lan\nnameserver 127.0.0.1\nnameserver ::1\n",
                            0o644,
                        )?;
                    }
                    "/tmp/resolv.conf"
                };
                if std::path::Path::new(target).exists() {
                    let _ = std::fs::remove_file("/etc/resolv.conf");
                    #[cfg(unix)]
                    std::os::unix::fs::symlink(target, "/etc/resolv.conf")?;
                }
                let content = std::fs::read_to_string("/etc/resolv.conf")
                    .map_err(|e| anyhow::anyhow!("Не удалось прочитать /etc/resolv.conf: {e}"))?;
                anyhow::ensure!(
                    content.lines().any(|l| l.trim().starts_with("nameserver")),
                    "/etc/resolv.conf пуст или не содержит nameserver"
                );
            }
            Ok("Симлинк /etc/resolv.conf проверен и восстановлен".to_string())
        }
        "start_watchdog" => {
            qf_commit_and_reload(state, core, false, |c| {
                c.settings.enable_watchdog = true;
            })
            .await?;
            core.set_manual_stop(false);
            Ok("Автономный Watchdog включён".to_string())
        }
        "optimize_memory" | "trim_core_memory" => {
            let _ = core
                .clash_request("POST", "/tachyon/memory/trim", Some("{}"))
                .await;
            if fix_id == "optimize_memory" && !cfg!(windows) {
                let _ = std::fs::write("/proc/sys/vm/drop_caches", "1\n");
            }
            Ok("Буферы памяти и кэши tachyon-core сжаты".to_string())
        }
        "optimize_mtu" => {
            qf_commit_and_reload(state, core, true, |c| {
                c.settings.tun_mtu = 1400;
            })
            .await?;
            Ok("MTU интерфейса установлен на 1400 байт".to_string())
        }
        "flush_conntrack" => {
            let mut conntrack_flushed = false;
            let mut conntrack_missing = false;
            if !cfg!(windows) {
                match Command::new("conntrack").arg("-F").status().await {
                    Ok(st) if st.success() => conntrack_flushed = true,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => conntrack_missing = true,
                    _ => {}
                }
            }
            let core_res = core.clash_request("DELETE", "/connections", None).await;
            let core_ok = core_res.is_ok();
            anyhow::ensure!(
                core_ok || conntrack_flushed || cfg!(windows),
                "Не удалось сбросить сессии ядра и conntrack"
            );
            if conntrack_missing {
                Ok("Активные сессии ядра закрыты (утилита conntrack не установлена)".to_string())
            } else {
                Ok("Таблица активных сессий ядра и conntrack очищена".to_string())
            }
        }
        _ => anyhow::bail!("Неизвестный код быстрого исправления: {fix_id}"),
    }
}

async fn qf_part_runtime(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    fix_id: &str,
) -> anyhow::Result<String> {
    match fix_id {
        "fix_system_time" => {
            if !cfg!(windows) {
                let ntp_servers = ["216.239.35.0", "162.159.200.1", "pool.ntp.org"];
                for srv in ntp_servers {
                    let _ = Command::new("ntpd")
                        .args(["-q", "-n", "-p", srv])
                        .status()
                        .await;
                    if unix_now_secs() >= 1_700_000_000 {
                        return Ok(format!("Системное время синхронизировано по NTP ({srv})"));
                    }
                }
                let _ = Command::new("chronyc").arg("makestep").status().await;
                if unix_now_secs() >= 1_700_000_000 {
                    return Ok("Системное время синхронизировано через chronyc".to_string());
                }
                for addr in ["216.239.35.0:80", "1.1.1.1:80"] {
                    if let Some(ts) = fetch_http_date_unix(addr).await
                        && ts >= 1_700_000_000
                    {
                        let _ = Command::new("date")
                            .args(["-u", "-s", &format!("@{ts}")])
                            .status()
                            .await;
                        if unix_now_secs() >= 1_700_000_000 {
                            return Ok(format!(
                                "Системное время восстановлено по HTTP Date ({addr})"
                            ));
                        }
                    }
                }
                anyhow::ensure!(
                    unix_now_secs() >= 1_700_000_000,
                    "Не удалось синхронизировать системное время (NTP и HTTP Date недоступны)"
                );
            }
            Ok("Системное время проверено и синхронизировано".to_string())
        }
        "update_subscriptions" | "restart_providers" => {
            let updated = qf_refresh_subs(core).await?;
            Ok(format!("Обновлено подписок: {updated}"))
        }
        "fix_wan_interface" | "fix_gateway" | "restart_network" => {
            if !cfg!(windows) && !crate::platform::is_entware() {
                if fix_id == "restart_network" {
                    let _ = Command::new("/etc/init.d/network")
                        .arg("reload")
                        .status()
                        .await;
                } else {
                    let _ = Command::new("ifup").arg("wan").status().await;
                }
            }
            let (wan_ok, rtt_ms) =
                watchdog::probe_wan_health(&watchdog::default_wan_targets()).await;
            let snap = Box::new(state.data.read().await.clone());
            if matches!(snap.settings.proxy_mode.as_str(), "tproxy" | "ebpf") {
                let _ = qf_apply_net_stack(&snap).await;
            }
            let nft_ok =
                net_stack::check_nft_table_active_for_mode(&snap.settings.proxy_mode).await;
            {
                let mut live = state.live.write().await;
                live.wan_healthy = wan_ok;
                live.wan_probe_ms = rtt_ms;
                live.nft_table_active = nft_ok;
            }
            Ok(format!(
                "Проверка WAN и маршрутизации завершена: канал {}, RTT {} мс",
                if wan_ok {
                    "доступен"
                } else {
                    "недоступен"
                },
                rtt_ms
            ))
        }
        "reset_outbound_pool" => {
            let candidate_tag = {
                let live = state.live.read().await;
                live.outbound_health
                    .iter()
                    .filter(|o| {
                        o.dial_fail > 0
                            && !is_builtin_non_proxy_outbound(&o.tag)
                            && !o.tag.eq_ignore_ascii_case("direct")
                    })
                    .max_by_key(|o| o.dial_fail)
                    .map(|o| o.tag.clone())
                    .or_else(|| {
                        live.outbound_health
                            .iter()
                            .find(|o| {
                                !is_builtin_non_proxy_outbound(&o.tag)
                                    && !o.tag.eq_ignore_ascii_case("direct")
                            })
                            .map(|o| o.tag.clone())
                    })
            };
            let Some(tag) = candidate_tag else {
                anyhow::bail!("Нет активных outbound-тегов для сброса");
            };
            let _ = core.reset_core_outbound(&tag, true, None).await?;
            let _ = core
                .kick_core_filtered(None, None, Some(&tag), Some(30_000))
                .await;
            Ok(format!("Пул соединений узла '{tag}' сброшен"))
        }
        "restore_primary_failover" => {
            let res = core.restore_core_failover("").await;
            Ok(format!(
                "Выполнена проверка и возврат основного узла: {}",
                res.get("any_on_backup")
                    .and_then(Value::as_bool)
                    .map(|b| if b {
                        "резерв ещё активен"
                    } else {
                        "основной активен"
                    })
                    .unwrap_or("завершено")
            ))
        }
        "rollback_core_binary" => {
            let data_dir = state
                .path
                .parent()
                .unwrap_or_else(|| Path::new("data"))
                .to_path_buf();
            let target_bin = PathBuf::from(core.resolve_bin_path().await);
            let meta = tokio::task::spawn_blocking(move || {
                snapshots::rollback_binary(&data_dir, "tachyon-core", &target_bin)
            })
            .await??;
            let _ = qf_core_stop(core).await;
            let _ = qf_core_start(core).await;
            Ok(format!(
                "Выполнен откат бинарника tachyon-core к версии {} и перезапуск",
                meta.version
            ))
        }
        "capture_blackbox" => {
            let summary = qf_capture_blackbox(state, core, "manual").await?;
            Ok(format!("Дамп состояния сохранён в tmpfs: {}", summary.id))
        }
        "restore_native_internet" | "enable_safe_bypass" | "flush_nftables" => {
            core.set_manual_stop(true);
            let _ = qf_core_stop(core).await;
            if !cfg!(windows) {
                Box::pin(net_stack::restore_native_network_stack()).await?;
            }
            state.live.write().await.nft_table_active = false;
            Ok(
                "Перехват трафика отключён, штатный стек и прямой интернет восстановлены"
                    .to_string(),
            )
        }
        "enable_autostart" => {
            if !cfg!(windows) {
                let init_script = &crate::platform::paths().init_script;
                anyhow::ensure!(
                    init_script.exists(),
                    "Скрипт запуска {} не найден",
                    init_script.display()
                );
                if crate::platform::is_entware() {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        std::fs::set_permissions(
                            init_script,
                            std::fs::Permissions::from_mode(0o755),
                        )?;
                    }
                } else {
                    let st = Command::new(init_script).arg("enable").status().await?;
                    anyhow::ensure!(
                        st.success(),
                        "Команда {} enable завершилась с ошибкой ({st})",
                        init_script.display()
                    );
                }
            }
            Ok("Автозапуск службы Tachyon при загрузке роутера проверен и включён".to_string())
        }
        "enable_default_desync" => {
            qf_commit_and_reload(state, core, true, |c| {
                if c.outbound_sources.is_empty() {
                    c.outbound_sources.push(OutboundSource {
                        id: "src_adaptive_desync".to_string(),
                        enabled: true,
                        name: "Adaptive Desync 2.0".to_string(),
                        source_type: "desync".to_string(),
                        desync_preset: "adaptive".to_string(),
                        desync_auto_tune: true,
                        ..Default::default()
                    });
                }
                for s in &mut c.sections {
                    s.enabled = true;
                }
            })
            .await?;
            Ok("Включена секция адаптивной десинхронизации пакетов".to_string())
        }
        "rollback_known_good" | "fix_uci_config" | "restore_lkg" => {
            let lkg = Box::new(transaction::load_known_good(&state.lkg_path)?);
            qf_commit_tx(state, lkg).await?;
            let _ = qf_core_reload(core).await;
            Ok("Выполнен откат к снимку Last Known Good".to_string())
        }
        "switch_core_full" => {
            let msg = Box::pin(crate::updater::switch_core_edition_to_full(core))
                .await
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            Ok(msg)
        }
        "fix_fakeip_cidr" => {
            let cur = state.data.read().await.settings.fakeip_inet4_range.clone();
            let chosen = select_non_colliding_fakeip_cidr_with(&cur, |cidr| {
                #[cfg(feature = "monitoring-full")]
                {
                    crate::dns_doctor::check_fakeip_cidr_collision(cidr).is_some()
                }
                #[cfg(not(feature = "monitoring-full"))]
                {
                    let _ = cidr;
                    false
                }
            })
            .ok_or_else(|| anyhow::anyhow!("Не найден свободный диапазон FakeIP RFC 2544"))?;
            let chosen_s = chosen.to_string();
            let mut candidate = Box::new(state.data.read().await.clone());
            candidate.settings.fakeip_inet4_range = chosen_s.clone();
            Box::pin(transaction::commit_transaction(state, *candidate)).await?;
            Box::pin(core.apply_or_reload()).await?;
            Ok(format!(
                "Диапазон FakeIP изменён на неконфликтный {chosen_s}"
            ))
        }
        "fix_ip_symlink" => {
            if let Some((sym, real)) = crate::net_stack::detect_busybox_clobbered_ip_symlink() {
                repair_busybox_ip_symlink_in(Path::new(sym), Path::new(real))?;
                return Ok(format!("Ссылка {sym} восстановлена на {real}"));
            }
            Ok("Ссылка /sbin/ip уже указывает на корректный бинарник".to_string())
        }
        "restart_tachyon_daemon" => {
            let init_script = crate::platform::paths().init_script.clone();
            spawn_detached_daemon_restart(&init_script)?;
            Ok("Запланирован перезапуск службы Tachyon через 1 с".to_string())
        }
        "repair_warp_auto" => {
            #[cfg(feature = "warp-auto")]
            {
                let ids: Vec<String> = {
                    let d = state.data.read().await;
                    d.outbound_sources
                        .iter()
                        .filter(|s| s.enabled && s.source_type == "warp_auto")
                        .map(|s| s.id.clone())
                        .collect()
                };
                anyhow::ensure!(!ids.is_empty(), "Нет активных источников WARP Auto");
                for id in &ids {
                    let _ = crate::warp_auto::clear_source_backoff(state, id);
                    let _ = Box::pin(crate::warp_auto::start_warp_auto_scan_async(core, id, true))
                        .await;
                }
                Ok(format!(
                    "Запущено восстановление WARP Auto источников: {}",
                    ids.len()
                ))
            }
            #[cfg(not(feature = "warp-auto"))]
            {
                anyhow::bail!("Модуль WARP Auto недоступен в сборке Light");
            }
        }
        _ => anyhow::bail!("Неизвестный код быстрого исправления: {fix_id}"),
    }
}

async fn qf_part_tuning(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    fix_id: &str,
) -> anyhow::Result<String> {
    match fix_id {
        "fix_quic_brutal_rate" => {
            let cap_mbps = if sys_info::collect_host_info().mem_total_bytes <= 268_435_456 {
                200
            } else {
                500
            };
            let mut candidate = Box::new(state.data.read().await.clone());
            let changed = clamp_hysteria2_brutal_in_store(&mut candidate, cap_mbps);
            if changed > 0 {
                Box::pin(transaction::commit_transaction(state, *candidate)).await?;
                Box::pin(core.apply_or_reload()).await?;
            }
            Ok(format!(
                "Лимиты Hysteria2 Brutal ограничены до {cap_mbps} Мбит/с (обновлено полей: {changed})"
            ))
        }
        "fix_masque_mtu" => {
            let mut candidate = Box::new(state.data.read().await.clone());
            let changed = normalize_masque_mtu_in_store(&mut candidate);
            if changed > 0 {
                Box::pin(transaction::commit_transaction(state, *candidate)).await?;
                Box::pin(core.apply_or_reload()).await?;
            }
            Ok(format!(
                "MTU узлов MASQUE выровнен в диапазон 1280..1360 (обновлено: {changed})"
            ))
        }
        "fix_quic_urltest" => {
            let mut candidate = Box::new(state.data.read().await.clone());
            let changed = relax_quic_urltest_in_store(&mut candidate, None);
            if changed > 0 {
                Box::pin(transaction::commit_transaction(state, *candidate)).await?;
                Box::pin(core.apply_or_reload()).await?;
            }
            Ok(format!(
                "Параметры QUIC urltest смягчены (>= 60 с, tolerance >= 150 мс; балансировщиков: {changed})"
            ))
        }
        "enable_fakeip_for_domain_sections" => {
            let mut changed = 0usize;
            let mut candidate = Box::new(state.data.read().await.clone());
            for sec in &mut candidate.sections {
                if sec.enabled && sec.disable_fakeip {
                    sec.disable_fakeip = false;
                    changed += 1;
                }
            }
            if changed > 0 {
                Box::pin(transaction::commit_transaction(state, *candidate)).await?;
                Box::pin(core.apply_or_reload()).await?;
            }
            Ok(format!(
                "FakeIP включён для доменных секций (обновлено: {changed})"
            ))
        }
        "repair_tun_or_switch_tproxy" => {
            if !cfg!(windows) {
                let _ = Command::new("modprobe").arg("tun").status().await;
                if !Path::new("/dev/net/tun").exists() {
                    let _ = std::fs::create_dir_all("/dev/net");
                    let _ = Command::new("mknod")
                        .args(["-m", "666", "/dev/net/tun", "c", "10", "200"])
                        .status()
                        .await;
                }
                if Path::new("/dev/net/tun").exists() {
                    let snap = Box::new(state.data.read().await.clone());
                    let _ = qf_apply_net_stack(&snap).await;
                    return Ok(
                        "Устройство /dev/net/tun восстановлено и стек пересобран".to_string()
                    );
                }
            }
            let mut candidate = Box::new(state.data.read().await.clone());
            candidate.settings.proxy_mode = "tproxy".to_string();
            Box::pin(transaction::commit_transaction(state, *candidate)).await?;
            Box::pin(core.apply_or_reload()).await?;
            Ok("Модуль TUN недоступен; режим прокси переключён на TProxy".to_string())
        }
        "install_entware_netfilter_pkgs" => {
            anyhow::ensure!(
                crate::platform::is_entware(),
                "Действие opkg применимо только на платформе Entware"
            );
            if !cfg!(windows) {
                let _ = Command::new("/opt/bin/opkg").arg("update").status().await;
                let mut pkgs = Vec::new();
                if !bin_available_in_system("iptables") {
                    pkgs.push("iptables");
                }
                if !bin_available_in_system("ipset") {
                    pkgs.push("ipset");
                }
                if !pkgs.is_empty() {
                    let st = Command::new("/opt/bin/opkg")
                        .arg("install")
                        .args(&pkgs)
                        .status()
                        .await?;
                    anyhow::ensure!(
                        st.success(),
                        "opkg install {} завершился с ошибкой ({st})",
                        pkgs.join(" ")
                    );
                }
                let snap = Box::new(state.data.read().await.clone());
                let _ = qf_apply_net_stack(&snap).await;
            }
            Ok("Пакеты iptables/ipset проверены и установлены через opkg".to_string())
        }
        "cleanup_tmpfs_artifacts" => {
            let mut freed = cleanup_tmpfs_dir_in(&crate::store::runtime_state_dir());
            freed = freed.saturating_add(cleanup_tmpfs_dir_in(Path::new("/tmp/tachyon-core")));
            let _ = core
                .clash_request("POST", "/tachyon/memory/trim", Some("{}"))
                .await;
            Ok(format!(
                "Временные файлы tmpfs очищены (освобождено {} КБ)",
                freed / 1024
            ))
        }
        "update_rulesets" => {
            let res = Box::pin(crate::updater::run_list_update_now(core)).await;
            let ok = res.get("success").and_then(Value::as_bool).unwrap_or(false)
                || res.get("ok").and_then(Value::as_bool).unwrap_or(false);
            let msg = res
                .get("message")
                .or_else(|| res.get("error"))
                .and_then(Value::as_str)
                .unwrap_or("Обновление списков .trs выполнено")
                .to_string();
            anyhow::ensure!(ok, "{msg}");
            Ok(msg)
        }
        "restart_stream_service" => {
            #[cfg(feature = "stream")]
            {
                match Box::pin(crate::stream_mgr::run_stream_service_action(
                    state, "restart",
                ))
                .await
                {
                    Ok(res) => {
                        let ok = res.get("success").and_then(Value::as_bool).unwrap_or(false)
                            || res.get("ok").and_then(Value::as_bool).unwrap_or(false);
                        anyhow::ensure!(
                            ok,
                            "{}",
                            res.get("error")
                                .or_else(|| res.get("message"))
                                .and_then(Value::as_str)
                                .unwrap_or("Не удалось перезапустить tachyon-stream")
                        );
                        Ok("Служба tachyon-stream перезапущена".to_string())
                    }
                    Err(e) => anyhow::bail!("{e}"),
                }
            }
            #[cfg(not(feature = "stream"))]
            {
                anyhow::bail!("Служба tachyon-stream недоступна в сборке Light");
            }
        }
        "fix_route_guard_order" => {
            let mut candidate = Box::new(state.data.read().await.clone());
            let moved = reorder_shadowed_sections_in_store(&mut candidate);
            if moved > 0 {
                Box::pin(transaction::commit_transaction(state, *candidate)).await?;
                Box::pin(core.apply_or_reload()).await?;
            }
            Ok(format!(
                "Порядок секций маршрутизации обновлён (поднято выше match_all: {moved})"
            ))
        }
        "ack_store_recovery" => {
            let mut live = state.live.write().await;
            live.last_store_recovery_warning = None;
            live.push_event(
                "info",
                "diagnostics",
                "Предупреждение о восстановлении хранилища подтверждено",
            );
            Ok("Предупреждение о восстановлении хранилища сброшено".to_string())
        }
        "upgrade_core" => {
            let res = qf_component_action(core, "tachyon-core", "update").await;
            let msg = res
                .get("message")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("Задача обновления tachyon-core запущена");
            Ok(msg.to_string())
        }
        "sync_flow_offload_guard" => {
            if crate::platform::is_entware() {
                return Ok(
                    "Среда Entware: защита fw4 Flow Offloading применяется только на OpenWrt"
                        .to_string(),
                );
            }
            let store_snapshot = Box::new(state.data.read().await.clone());
            qf_sync_flow_offload(&store_snapshot).await;
            if !cfg!(windows) {
                let wan6 = crate::store::probe_wan6_runtime_state();
                let ipv6_active = crate::store::resolve_effective_ipv6_state(
                    &store_snapshot.settings,
                    wan6.wan6_available,
                )
                .is_active();
                anyhow::ensure!(
                    flow_offload_guard_installed(&store_snapshot, ipv6_active),
                    "Файл защиты Flow Offloading (10-tachyon-offload.nft) не подтверждён после записи"
                );
            }
            Ok("Защитные правила Flow Offloading (10-tachyon-offload.nft) установлены".to_string())
        }
        "disable_flow_offloading" => {
            if crate::platform::is_entware() {
                return Ok(
                    "Среда Entware: отключение Flow Offloading через uci применяется только на OpenWrt; на Keenetic проверьте настройки аппаратного ускорения NAT (PPE)"
                        .to_string(),
                );
            }
            if !cfg!(windows) {
                for args in [
                    ["-q", "set", "firewall.@defaults[0].flow_offloading=0"],
                    ["-q", "set", "firewall.@defaults[0].flow_offloading_hw=0"],
                    ["-q", "commit", "firewall"],
                ] {
                    let st = Command::new("uci").args(args).status().await?;
                    anyhow::ensure!(st.success(), "Ошибка uci {} ({st})", args.join(" "));
                }
                let fw_st = Command::new("/etc/init.d/firewall")
                    .arg("reload")
                    .status()
                    .await?;
                anyhow::ensure!(
                    fw_st.success(),
                    "Ошибка /etc/init.d/firewall reload ({fw_st})"
                );
                let _ = std::fs::remove_file(crate::net_stack::fw4_flow_offload_include_path());
                let _ =
                    std::fs::remove_file(crate::net_stack::fw4_flow_offload_legacy_include_path());
                let (sw, hw) = read_firewall_flow_offloading();
                anyhow::ensure!(
                    !sw && !hw,
                    "Flow Offloading остался активным после перезагрузки firewall (sw={sw}, hw={hw})"
                );
            }
            Ok(
                "Аппаратный и программный Flow Offloading отключены, firewall перезагружен"
                    .to_string(),
            )
        }
        _ => anyhow::bail!("Неизвестный код быстрого исправления: {fix_id}"),
    }
}

pub fn incidents_path() -> PathBuf {
    #[cfg(target_os = "linux")]
    {
        crate::store::runtime_state_dir().join("incidents.json")
    }
    #[cfg(not(target_os = "linux"))]
    {
        std::env::temp_dir().join("tachyon-incidents.json")
    }
}

pub fn load_incidents_from(path: &Path) -> Vec<IncidentRecord> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<IncidentRecord>>(&raw).unwrap_or_default()
}

pub fn append_incident_in(path: &Path, mut rec: IncidentRecord) -> Vec<IncidentRecord> {
    rec.detail = crypto_gen::redact_string(&rec.detail);
    let mut list = load_incidents_from(path);
    list.push(rec);
    if list.len() > MAX_INCIDENTS {
        let excess = list.len() - MAX_INCIDENTS;
        list.drain(..excess);
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(&list) {
        let _ = std::fs::write(path, bytes);
    }
    list
}

pub fn load_incidents() -> Vec<IncidentRecord> {
    load_incidents_from(&incidents_path())
}

#[inline(never)]
fn run_local_doctor_with_core_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = DoctorReport> + Send + 'a>> {
    Box::pin(run_local_doctor_with_core(state, core))
}

#[inline(never)]
fn apply_quick_fix_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    fix_id: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<String>> + Send + 'a>> {
    Box::pin(apply_quick_fix(state, core, fix_id))
}

#[inline(never)]
fn rollback_snapshot_pinned<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    prev: Box<RouterStoreData>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + 'a>> {
    Box::pin(rollback_snapshot_boxed(state, core, prev))
}

#[inline(never)]
fn poll_telemetry_and_reconcile_boxed<'a>(
    core: &'a Arc<CoreManager>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
    Box::pin(async move {
        struct VerifyFixGuard<'b>(&'b std::sync::atomic::AtomicBool);
        impl Drop for VerifyFixGuard<'_> {
            fn drop(&mut self) {
                self.0.store(false, std::sync::atomic::Ordering::Release);
            }
        }
        let acquired = core
            .in_verify_fix
            .compare_exchange(
                false,
                true,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            )
            .is_ok();
        let _guard = acquired.then_some(VerifyFixGuard(&core.in_verify_fix));
        core.poll_telemetry_and_reconcile(0).await;
    })
}

#[inline(never)]
fn clone_store_boxed_sync(d: &RouterStoreData) -> Box<RouterStoreData> {
    Box::new(d.clone())
}

#[inline(never)]
fn clone_state_data_boxed<'a>(
    state: &'a Arc<AppState>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Box<RouterStoreData>> + Send + 'a>> {
    Box::pin(async move { clone_store_boxed_sync(&*state.data.read().await) })
}

#[inline(never)]
fn run_local_doctor_report_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Box<DoctorReport>> + Send + 'a>> {
    Box::pin(async move { Box::new(run_local_doctor_with_core_boxed(state, core).await) })
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn record_quick_fix_incident_boxed<'a>(
    state: &'a Arc<AppState>,
    fix_id: &'a str,
    trigger: &'a str,
    message: &'a str,
    before_healthy: bool,
    after_healthy: bool,
    before_count: usize,
    after_count: usize,
    rolled_back: bool,
    final_ok: bool,
    duration_ms: u64,
    subsystem: String,
    root_cause_str: String,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
    Box::pin(async move {
        let inc = IncidentRecord {
            id: format!("inc-{}-{}", unix_now_secs(), crypto_gen::generate_hex(3)),
            timestamp: unix_now_secs(),
            subsystem,
            root_cause: root_cause_str,
            fix_id: fix_id.to_string(),
            before_ok: before_healthy,
            after_ok: after_healthy,
            rolled_back,
            outcome: if rolled_back {
                "rolled_back".to_string()
            } else if final_ok {
                "verified_ok".to_string()
            } else {
                "failed".to_string()
            },
            detail: message.to_string(),
            trigger: trigger.to_string(),
            before_findings: before_count,
            after_findings: after_count,
            duration_ms,
        };
        let incidents = append_incident_in(&incidents_path(), inc);
        let mut live = state.live.write().await;
        live.incidents = incidents;
        live.push_event(
            if final_ok { "info" } else { "warn" },
            "diagnostics",
            &format!("QuickFix '{fix_id}' [{trigger}]: {message}"),
        );
    })
}

/// Verified Quick Fix executor with dry-run preview, per-action cooldown, settle wait,
/// target verification, automatic config rollback on regression, and zero-flash-wear tmpfs IncidentMemory recording.
#[cfg_attr(not(test), allow(dead_code))]
#[inline(never)]
pub async fn apply_quick_fix_verified(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    fix_id: &str,
    dry_run: bool,
    force: bool,
) -> anyhow::Result<VerifiedFixResult> {
    Box::pin(apply_quick_fix_verified_with_trigger(
        state, core, fix_id, dry_run, force, "manual",
    ))
    .await
}

#[inline(never)]
pub fn apply_quick_fix_verified_with_trigger<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    fix_id: &'a str,
    dry_run: bool,
    force: bool,
    trigger: &'a str,
) -> std::pin::Pin<
    Box<dyn std::future::Future<Output = anyhow::Result<VerifiedFixResult>> + Send + 'a>,
> {
    Box::pin(async move {
        let risk_tier = quick_fix_risk_tier(fix_id).to_string();
        let label = crate::remediation::format_fix_label(fix_id, false);
        anyhow::ensure!(
            is_known_quick_fix(fix_id),
            "Неизвестный код быстрого исправления: {fix_id}"
        );
        let cooldown_secs = crate::remediation::cooldown_secs_of(fix_id);

        if let Some((spec, _)) = crate::remediation::lookup_fix(fix_id) {
            let is_entware = crate::platform::is_entware();
            let is_keenetic = crate::platform::is_keenetic();
            if !crate::remediation::is_applicable_for_platform(spec, is_entware, is_keenetic) {
                return Ok(VerifiedFixResult {
                    ok: false,
                    fix_id: fix_id.to_string(),
                    risk_tier,
                    dry_run,
                    message: format!(
                        "Действие '{fix_id}' неприменимо на текущей платформе ({})",
                        if is_entware { "Entware" } else { "OpenWrt" }
                    ),
                    before_healthy: true,
                    after_healthy: true,
                    before_findings: 0,
                    after_findings: 0,
                    rolled_back: false,
                    cooldown_blocked: false,
                    duration_ms: 0,
                    target_resolved: false,
                    cooldown_remaining_secs: 0,
                    new_critical_findings: 0,
                    label,
                    trigger: trigger.to_string(),
                });
            }
            if !crate::remediation::is_applicable_for_edition(spec) {
                return Ok(VerifiedFixResult {
                    ok: false,
                    fix_id: fix_id.to_string(),
                    risk_tier,
                    dry_run,
                    message: format!("Действие '{fix_id}' недоступно в текущей редакции Tachyon"),
                    before_healthy: true,
                    after_healthy: true,
                    before_findings: 0,
                    after_findings: 0,
                    rolled_back: false,
                    cooldown_blocked: false,
                    duration_ms: 0,
                    target_resolved: false,
                    cooldown_remaining_secs: 0,
                    new_critical_findings: 0,
                    label,
                    trigger: trigger.to_string(),
                });
            }
        }

        if dry_run {
            let report = run_local_doctor_report_boxed(state, core).await;
            let active_findings = report
                .findings
                .iter()
                .filter(|f| f.suppressed_by.is_none())
                .count();
            return Ok(VerifiedFixResult {
                ok: true,
                fix_id: fix_id.to_string(),
                risk_tier: risk_tier.clone(),
                dry_run: true,
                message: format!(
                    "Dry-Run: действие '{fix_id}' (риск: {risk_tier}) будет выполнено без немедленных изменений (текущих проблем: {active_findings})"
                ),
                before_healthy: report.healthy,
                after_healthy: report.healthy,
                before_findings: active_findings,
                after_findings: active_findings,
                rolled_back: false,
                cooldown_blocked: false,
                duration_ms: 0,
                target_resolved: false,
                cooldown_remaining_secs: 0,
                new_critical_findings: 0,
                label,
                trigger: trigger.to_string(),
            });
        }

        let now = unix_now_secs();
        if !force {
            let key = format!("qfix:{fix_id}");
            let (ready, rem) = {
                let mut wd = core.watchdog.lock().await;
                let rem = wd.cooldown_remaining_secs(&key, now, cooldown_secs);
                if rem > 0 {
                    (false, rem)
                } else {
                    wd.action_cooldowns.insert(key, now);
                    (true, 0)
                }
            };
            if !ready {
                let report = run_local_doctor_report_boxed(state, core).await;
                let active_findings = report
                    .findings
                    .iter()
                    .filter(|f| f.suppressed_by.is_none())
                    .count();
                return Ok(VerifiedFixResult {
                    ok: false,
                    fix_id: fix_id.to_string(),
                    risk_tier,
                    dry_run: false,
                    message: format!(
                        "Действие '{fix_id}' ограничено паузой cooldown (осталось {rem} с, можно повторить принудительно)"
                    ),
                    before_healthy: report.healthy,
                    after_healthy: report.healthy,
                    before_findings: active_findings,
                    after_findings: active_findings,
                    rolled_back: false,
                    cooldown_blocked: true,
                    duration_ms: 0,
                    target_resolved: false,
                    cooldown_remaining_secs: rem,
                    new_critical_findings: 0,
                    label,
                    trigger: trigger.to_string(),
                });
            }
        }

        let started = Instant::now();
        let before = run_local_doctor_report_boxed(state, core).await;
        let before_count = before
            .findings
            .iter()
            .filter(|f| f.suppressed_by.is_none())
            .count();
        let before_critical = before
            .findings
            .iter()
            .filter(|f| f.suppressed_by.is_none() && f.severity == "critical")
            .count();
        let prev_snapshot: Option<Box<RouterStoreData>> = if risk_tier == "config_change" {
            Some(clone_state_data_boxed(state).await)
        } else {
            None
        };

        let fix_res = apply_quick_fix_boxed(state, core, fix_id).await;
        let (exec_ok, mut message) = match fix_res {
            Ok(m) => (true, m),
            Err(e) => (false, format!("Ошибка выполнения '{fix_id}': {e}")),
        };

        // Bounded settle window for reload/restart actions to avoid false rollbacks on slower MIPS routers.
        let settle_ms = crate::remediation::settle_ms_of(fix_id);
        if exec_ok && settle_ms > 0 && !cfg!(test) {
            let deadline = Instant::now() + Duration::from_millis(settle_ms);
            while Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(250)).await;
                if core_health_ok_boxed(core).await {
                    break;
                }
            }
        }

        let core_c = core.clone();
        poll_telemetry_and_reconcile_boxed(&core_c).await;
        let after = run_local_doctor_report_boxed(state, core).await;
        let after_count = after
            .findings
            .iter()
            .filter(|f| f.suppressed_by.is_none())
            .count();
        let after_critical = after
            .findings
            .iter()
            .filter(|f| f.suppressed_by.is_none() && f.severity == "critical")
            .count();
        let new_critical_findings = after_critical.saturating_sub(before_critical);

        let target_prefixes = crate::remediation::lookup_fix(fix_id)
            .map(|(s, _)| s.resolves_prefixes)
            .unwrap_or(&[]);
        let target_resolved = if target_prefixes.is_empty() {
            exec_ok && after_count <= before_count
        } else {
            let before_t = before
                .findings
                .iter()
                .filter(|f| {
                    f.suppressed_by.is_none() && target_prefixes.iter().any(|p| f.id.starts_with(p))
                })
                .count();
            let after_t = after
                .findings
                .iter()
                .filter(|f| {
                    f.suppressed_by.is_none() && target_prefixes.iter().any(|p| f.id.starts_with(p))
                })
                .count();
            before_t == 0 || after_t < before_t
        };

        let base_id = fix_id
            .split_once(':')
            .map(|(head, _)| head)
            .unwrap_or(fix_id);
        let preserve_bypass_on_ok = exec_ok
            && matches!(
                base_id,
                "restore_native_internet"
                    | "enable_safe_bypass"
                    | "flush_nftables"
                    | "rollback_known_good"
                    | "fix_uci_config"
                    | "restore_lkg"
            );
        let mut rolled_back = false;
        let regressed = !exec_ok
            || new_critical_findings > 0
            || (before.healthy && !after.healthy)
            || (after_count > before_count && !target_resolved);
        if let Some(prev) = prev_snapshot
            && !preserve_bypass_on_ok
            && regressed
            && rollback_snapshot_pinned(state, core, prev).await
        {
            rolled_back = true;
            message = format!(
                "{message}. Обнаружено ухудшение состояния ({before_count} -> {after_count} проблем); выполнен автоматический откат конфигурации."
            );
        }

        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let final_ok = exec_ok && !rolled_back;
        let subsystem = before
            .findings
            .iter()
            .find(|f| f.suppressed_by.is_none())
            .map(|f| f.subsystem.clone())
            .unwrap_or_else(|| "system".to_string());
        let root_cause_str = before
            .root_causes
            .first()
            .cloned()
            .unwrap_or_else(|| before.summary.clone());
        let before_healthy = before.healthy;
        let after_healthy = after.healthy;
        drop(before);
        drop(after);
        record_quick_fix_incident_boxed(
            state,
            fix_id,
            trigger,
            &message,
            before_healthy,
            after_healthy,
            before_count,
            after_count,
            rolled_back,
            final_ok,
            duration_ms,
            subsystem,
            root_cause_str,
        )
        .await;

        Ok(VerifiedFixResult {
            ok: final_ok,
            fix_id: fix_id.to_string(),
            risk_tier,
            dry_run: false,
            message,
            before_healthy,
            after_healthy,
            before_findings: before_count,
            after_findings: after_count,
            rolled_back,
            cooldown_blocked: false,
            duration_ms,
            target_resolved,
            cooldown_remaining_secs: 0,
            new_critical_findings,
            label,
            trigger: trigger.to_string(),
        })
    })
}

pub fn flow_offload_guard_installed_public(store: &RouterStoreData, ipv6_active: bool) -> bool {
    flow_offload_guard_installed(store, ipv6_active)
}

pub fn read_firewall_flow_offloading_public() -> (bool, bool) {
    read_firewall_flow_offloading()
}

fn flow_offload_guard_installed(store: &RouterStoreData, ipv6_active: bool) -> bool {
    let legacy_path = crate::net_stack::fw4_flow_offload_legacy_include_path();
    if legacy_path.exists() {
        return false;
    }
    let path = crate::net_stack::fw4_flow_offload_include_path();
    std::fs::read_to_string(&path).is_ok_and(|raw| {
        let expected = crate::net_stack::compile_fw4_flow_offload_guard(store, ipv6_active);
        raw.trim_end() == expected.trim_end()
    })
}

pub fn parse_firewall_flow_offloading(content: &str) -> (bool, bool) {
    let mut in_defaults = false;
    let mut sw = false;
    let mut hw = false;
    for raw_line in content.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(kw) = parts.next() else {
            continue;
        };
        if kw == "config" {
            let sec_type = parts
                .next()
                .map(|s| s.trim_matches(['\'', '"']))
                .unwrap_or("");
            in_defaults = sec_type == "defaults";
            continue;
        }
        if !in_defaults || kw != "option" {
            continue;
        }
        let opt_name = parts
            .next()
            .map(|s| s.trim_matches(['\'', '"']))
            .unwrap_or("");
        let opt_val = parts
            .next()
            .map(|s| s.trim_matches(['\'', '"']))
            .unwrap_or("");
        let is_on = opt_val == "1"
            || opt_val.eq_ignore_ascii_case("true")
            || opt_val.eq_ignore_ascii_case("yes");
        match opt_name {
            "flow_offloading" => sw = is_on,
            "flow_offloading_hw" => hw = is_on,
            _ => {}
        }
    }
    (sw || hw, hw)
}

fn read_firewall_flow_offloading() -> (bool, bool) {
    std::fs::read_to_string("/etc/config/firewall")
        .map(|raw| parse_firewall_flow_offloading(&raw))
        .unwrap_or((false, false))
}

#[cfg(feature = "ai-doctor")]
#[derive(Debug, Clone)]
struct AiDoctorSnapshot {
    proxy_mode: String,
    ai_doctor_provider: String,
    ai_doctor_model: String,
    active_sections: Vec<String>,
    core_rss_bytes: u64,
    nft_table_active: bool,
    core_running: bool,
    core_pid: Option<u32>,
    core_uptime_secs: u64,
    active_connections: usize,
    total_up_bytes: u64,
    total_down_bytes: u64,
}

#[cfg(feature = "ai-doctor")]
async fn build_ai_doctor_snapshot(state: &AppState) -> AiDoctorSnapshot {
    let (proxy_mode, ai_doctor_provider, ai_doctor_model, active_sections) = {
        let store = state.data.read().await;
        (
            store.settings.proxy_mode.clone(),
            store.settings.ai_doctor_provider.clone(),
            store.settings.ai_doctor_model.clone(),
            store
                .sections
                .iter()
                .filter(|section| section.enabled)
                .map(|section| format!("{} ({})", section.label, section.connection_type))
                .collect(),
        )
    };
    let live = state.live.read().await;
    AiDoctorSnapshot {
        proxy_mode,
        ai_doctor_provider,
        ai_doctor_model,
        active_sections,
        core_rss_bytes: live.core_rss_bytes,
        nft_table_active: live.nft_table_active,
        core_running: live.core_running,
        core_pid: live.core_pid,
        core_uptime_secs: live.core_uptime_secs,
        active_connections: live.active_connections,
        total_up_bytes: live.total_up_bytes,
        total_down_bytes: live.total_down_bytes,
    }
}

/// AI Doctor v3.0 with optional live `tachyon-core` health and anomaly probing.
#[cfg(feature = "ai-doctor")]
pub async fn run_ai_doctor_with_core(
    state: &Arc<AppState>,
    core: Option<&Arc<CoreManager>>,
    user_query: Option<&str>,
) -> Value {
    let report = match core {
        Some(c) => Box::pin(run_local_doctor_with_core(state, c)).await,
        None => run_local_doctor(state).await,
    };
    let snapshot = build_ai_doctor_snapshot(state).await;
    let sys = sys_info::collect_host_info();

    let query_str = user_query.unwrap_or("Проведи полную диагностику маршрутизации и сети роутера");
    let rag_hits = search_knowledge_docs(query_str);

    let mut recommendations: Vec<Value> = Vec::new();
    for f in &report.findings {
        recommendations.push(json!({
            "fix_id": f.quick_fix_id,
            "label": f.quick_fix_label,
            "reason": f.title,
            "severity": f.severity
        }));
    }
    if recommendations.is_empty() {
        recommendations.push(json!({
            "fix_id": "optimize_memory",
            "label": "Сжать буферы памяти",
            "reason": "Профилактическая оптимизация ОЗУ",
            "severity": "info"
        }));
        recommendations.push(json!({
            "fix_id": "update_subscriptions",
            "label": "Обновить подписки и списки",
            "reason": "Проверка актуальности узлов",
            "severity": "info"
        }));
    }

    let mem_mb = snapshot.core_rss_bytes as f64 / (1024.0 * 1024.0);
    let active_secs = &snapshot.active_sections;

    let is_iptables = crate::platform::firewall_kind() == crate::platform::FirewallKind::Iptables;
    let fw_diag = if is_iptables {
        format!(
            "iptables `TACHYON_*`: {}",
            if snapshot.nft_table_active {
                "активны"
            } else {
                "не активны"
            }
        )
    } else {
        format!(
            "nftables `inet TachyonTable`: {}",
            if snapshot.nft_table_active {
                "активна"
            } else {
                "не активна"
            }
        )
    };
    let analysis_text = format!(
        "### Диагностическое заключение AI Doctor v3.0\n\n\
         - **Статус ядра `tachyon-core`**: {} (PID: {}, Uptime: {} с, RSS: {:.2} МБ)\n\
         - **Режим перехвата**: `{}` ({})\n\
         - **Активные секции ({})**: {}\n\
         - **Активных сессий**: {} (Трафик: ↑ {} байт / ↓ {} байт)\n\
         - **Запрос**: _{}_\n\n\
         #### Анализ и рекомендации\n\
         {}\n",
        if snapshot.core_running {
            "РАБОТАЕТ"
        } else {
            "ОСТАНОВЛЕНО"
        },
        snapshot
            .core_pid
            .map(|p| p.to_string())
            .unwrap_or_else(|| "—".to_string()),
        snapshot.core_uptime_secs,
        mem_mb,
        snapshot.proxy_mode,
        fw_diag,
        active_secs.len(),
        if active_secs.is_empty() {
            "нет".to_string()
        } else {
            active_secs.join(", ")
        },
        snapshot.active_connections,
        snapshot.total_up_bytes,
        snapshot.total_down_bytes,
        crypto_gen::redact_string(query_str),
        if report.findings.is_empty() {
            "Критических сбоев не обнаружено. Конфигурация секций, DNS FakeIP (`198.18.0.0/15`) и балансировщиков согласована.".to_string()
        } else {
            report
                .findings
                .iter()
                .map(|f| {
                    format!(
                        "- **[{}]** {}: {} → Рекомендуется `{}`",
                        f.severity.to_uppercase(),
                        f.title,
                        f.detail,
                        f.quick_fix_label
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
    );

    json!({
        "ok": true,
        "provider": snapshot.ai_doctor_provider,
        "model": snapshot.ai_doctor_model,
        "healthy": report.healthy,
        "analysis": analysis_text,
        "recommendations": recommendations,
        "rag_docs": rag_hits,
        "system": {
            "hostname": sys.router_model,
            "mem_available_bytes": sys.mem_total_bytes.saturating_sub(sys.mem_used_bytes),
            "mem_total_bytes": sys.mem_total_bytes
        }
    })
}

/// Built-in Knowledge Base RAG search (`/api/agent/v1/docs/search`).
#[cfg(feature = "ai-doctor")]
pub fn search_knowledge_docs(query: &str) -> Vec<Value> {
    let docs: [(&str, &str, &str, &str); 22] = [
        (
            "01_SYSTEM_ARCHITECTURE",
            "Архитектура Tachyon 2.0 и ядра tachyon-core",
            "arch architecture core tproxy 1602 127.0.0.42",
            "Единый бинарный оркестратор управляет /usr/bin/tachyon-core, таблицей nftables inet TachyonTable (TProxy :1602) и DNS FakeIP (127.0.0.42:53 -> 198.18.0.0/15).",
        ),
        (
            "02_CORE_HEALTH_API",
            "Телеметрия ядра (/tachyon/health, /tachyon/anomalies, /tachyon/flight)",
            "health metrics anomalies flight error_kind dial_ms ttfb fd",
            "Эндпоинты ядра возвращают аптайм, ревизию config-state, давление ОЗУ, открытые FD, статистику FakeIP/UDP NAT, EWMA RTT, классификацию DialErrorClass по outbound и отказы Flight Recorder.",
        ),
        (
            "03_NETWORKING_AND_NFTABLES",
            "Перехват трафика TProxy и таблица inet TachyonTable",
            "nft nftables tproxy fwmark table 100 intercept route",
            "В режиме tproxy пакеты из br-lan маркируются fwmark 0x1 и направляются через ip rule fwmark 0x1 lookup 100 на порт 1602. При исчезновении таблицы выполняется reconcile_nftables.",
        ),
        (
            "04_ADAPTIVE_DESYNC",
            "Адаптивная десинхронизация пакетов (Adaptive Desync 2.0)",
            "desync sni midsld ttl fragmentation clienthello",
            "Модуль desync выполняет фрагментацию TLS ClientHello (pos=1,sni,midsld), автоподбор TTL и отправку служебных пакетов без внешних утилит при фильтрации на транзитном узле.",
        ),
        (
            "05_BALANCERS_INVARIANT",
            "Инвариант секционных балансировщиков и Failover",
            "balancer urltest stability sticky failover backup primary",
            "Балансировщик хранит политику выбора (least_test, stability, sticky, priority) из узлов секции. Переключение группы на резервный узел отображается в /tachyon/failover.",
        ),
        (
            "06_DIAL_ERROR_CLASS",
            "Классификация ошибок соединения DialErrorClass",
            "dial_fail tls_handshake_fail reality_auth_fail tcp_reset eof_early connect_timeout auth_rejected",
            "Ошибки соединения классифицируются как dns_fail, connect_timeout, tcp_reset, tls_handshake_fail, reality_auth_fail, quic_timeout, auth_rejected, eof_early и cert_pin_mismatch.",
        ),
        (
            "07_CERT_PINNING",
            "Ошибка cert_pin_mismatch и проверка сертификата TLS",
            "cert certificate pin mismatch x509 tls fingerprint",
            "Ошибка cert_pin_mismatch возникает при несовпадении SHA-256 отпечатка сертификата сервера с заданным в конфиге или подмене цепочки транзитным узлом.",
        ),
        (
            "08_DNS_AND_FAKEIP",
            "Конвейер DNS, пул FakeIP и сброс кэша (/tachyon/dns/flush)",
            "dns fakeip 198.18.0.0/15 lru eviction cache flush servfail",
            "Запросы A/AAAA перехватываются на 127.0.0.42:53 и получают адреса 198.18.0.0/15. Переполнение FakeIP LRU (evictions) или ошибки апстримов лечатся через /tachyon/dns/flush и переключение на DoH.",
        ),
        (
            "09_DNSMASQ_CASCADE",
            "Каскад dnsmasq -> FakeIP и /etc/resolv.conf",
            "dnsmasq resolv.conf noresolv 127.0.0.42",
            "На OpenWrt dnsmasq перенаправляет запросы на 127.0.0.42#53 (noresolv=1). При сбое симлинка /etc/resolv.conf или зависании dnsmasq используйте fix_dnsmasq и fix_resolv_symlink.",
        ),
        (
            "10_UDP_NAT_FULLCONE",
            "Таблица UDP NAT, FullCone-сессии и вытеснения",
            "udp nat fullcone eviction quic games voip discord",
            "Активные UDP-потоки учитываются счётчиком udp_nat_active. При достижении капаситета ядро вытесняет самые старые потоки (udp_nat_evictions), что прерывает QUIC и голосовой трафик.",
        ),
        (
            "11_WIREGUARD_AWG_HANDSHAKE",
            "WireGuard / AmneziaWG: handshake, MTU и rebind",
            "wireguard wg awg amnezia handshake stale mtu rebind",
            "Если wg_last_handshake_age_secs превышает 180 секунд или сменился внешний IP WAN, выполните POST /tachyon/outbound/reset (wg.rebind) и при необходимости установите MTU 1280-1400.",
        ),
        (
            "12_HYSTERIA2_TUIC_QUIC",
            "Протоколы QUIC (Hysteria2, TUIC, MASQUE) и quic_timeout",
            "hysteria2 tuic masque quic timeout udp loss",
            "Массовые quic_timeout указывают на фильтрацию UDP на маршруте или устаревший NAT. Проверьте порт сервера, обновите пул outbound или переключите секцию на TCP/TLS-транспорт.",
        ),
        (
            "13_VLESS_REALITY_CLOCK",
            "VLESS + REALITY: системное время NTP, short_id и ключ",
            "vless reality ntp clock time skew short_id public_key sni",
            "Ошибка reality_auth_fail или tls_handshake_fail часто вызвана рассинхронизацией системных часов роутера (>30 сек) либо несоответствием short_id, public_key или SNI на сервере.",
        ),
        (
            "14_MEMORY_FD_LIMITS",
            "Память ОЗУ, PressureLevel и лимит дескрипторов FD",
            "memory rss oom pressure critical elevated fd file descriptor trim",
            "При pressure_level=elevated/critical или росте FD >80% Watchdog и Quick Fix вызывают POST /tachyon/memory/trim и закрытие зависших соединений (POST /tachyon/kick с only_stalled_ms).",
        ),
        (
            "15_CONFIG_DRIFT_RELOAD",
            "Дрейф конфигурации (config_digest) и Hot-Reload",
            "config drift digest revision reload hot",
            "Несовпадение desired_config_digest и applied_config_digest из /tachyon/config-state означает, что ядро работает со старой конфигурацией и требует hot_reload_core.",
        ),
        (
            "16_TRS_RULESETS",
            "Наборы правил .trs и диагностика маршрутизации",
            "trs srs ruleset geosite geoip route explain",
            "Tachyon 2.0 использует бинарный формат .trs. Для проверки попадания домена в секцию используйте route_explain и POST /tachyon/route-check.",
        ),
        (
            "17_FLOW_OFFLOADING",
            "Совместимость Hardware/Software Flow Offloading с TProxy и TUN",
            "flow offloading hardware software firewall conflict stall",
            "При обычном полном перехвате TProxy весь трафик LAN проходит через ядро в userspace. При включении селективного TProxy (selective_tproxy) прямой WAN-трафик остаётся в ядерном forward-конвейере и ускоряется Flow Offloading, а файл 10-tachyon-offload.nft исключает перехваченные/FakeIP/DNS потоки из @ft. Конфликт остаётся только при одновременном использовании Flow Offloading и SQM (disable_flow_offloading).",
        ),
        (
            "18_IPV6_LEAK_GUARD",
            "Контур IPv6, режим leak_guard и odhcpd",
            "ipv6 leak guard aaaa odhcpd dhcpv6",
            "При отключённом проксировании IPv6 режим leak_guard фильтрует AAAA-ответы и блокирует обходной трафик IPv6 в nftables во избежание утечек.",
        ),
        (
            "19_WATCHDOG_HYSTERESIS",
            "Автономный Watchdog, гистерезис 3/2 и circuit-breaker",
            "watchdog hysteresis wan suppress circuit breaker escalation",
            "Watchdog меняет статус только после серии отказов (3/2 для WAN и DNS), подавляет рестарты ядра при падении WAN и ограничивает перезапуски до 4 за 10 минут.",
        ),
        (
            "20_BLACKBOX_TMPFS",
            "Дампы Blackbox и журнал инцидентов в tmpfs",
            "blackbox dump tmpfs nand flash wear incidents",
            "Blackbox (макс. 5 файлов) и журнал IncidentMemory (макс. 30 записей) сохраняются строго в /tmp/tachyon (tmpfs) с автоматической ротацией и без износа NAND flash.",
        ),
        (
            "21_BINARY_INTEGRITY",
            "Целостность бинарника tachyon-core и откат резервной копии",
            "binary elf corrupt size rollback backup",
            "Watchdog проверяет наличие ELF-заголовка, размер >64 КБ и отсутствие #! обёрток у /usr/bin/tachyon-core, выполняя откат бинарной копии при повреждении.",
        ),
        (
            "22_LAST_KNOWN_GOOD",
            "Транзакции, окно наблюдения 180s и автооткат LKG",
            "lkg known good rollback 180s transaction",
            "После изменений запускается 180-секундное окно наблюдения. При устойчивом падении ядра или DNS в течение окна Watchdog автоматически откатывает tachyon.known_good.json.",
        ),
    ];

    let tokens: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| s.len() >= 2)
        .collect();

    let mut scored: Vec<(i32, Value)> = Vec::new();
    for (id, title, tags, snippet) in docs {
        let title_l = title.to_lowercase();
        let tags_l = tags.to_lowercase();
        let snip_l = snippet.to_lowercase();
        let id_l = id.to_lowercase();
        let score: i32 = if tokens.is_empty() {
            1
        } else {
            let mut sc = 0i32;
            for t in &tokens {
                if id_l.contains(t) {
                    sc += 5;
                }
                if tags_l.contains(t) {
                    sc += 4;
                }
                if title_l.contains(t) {
                    sc += 3;
                }
                if snip_l.contains(t) {
                    sc += 2;
                }
            }
            sc
        };
        if score > 0 {
            scored.push((
                score,
                json!({
                    "id": id,
                    "title": title,
                    "snippet": snippet,
                    "score": score,
                }),
            ));
        }
    }

    scored.sort_by_key(|a| std::cmp::Reverse(a.0));
    if scored.is_empty() {
        return docs
            .iter()
            .take(5)
            .map(|(id, title, _, snippet)| {
                json!({
                    "id": id,
                    "title": title,
                    "snippet": snippet,
                    "score": 0,
                })
            })
            .collect();
    }
    scored.into_iter().take(5).map(|(_, v)| v).collect()
}

#[derive(Debug, Clone, Default)]
struct MacIpTable {
    ip_to_mac: std::collections::HashMap<String, String>,
    mac_to_ips: std::collections::HashMap<String, Vec<String>>,
}

impl MacIpTable {
    fn resolve_client_mac(&self, client: &str) -> Option<String> {
        let trimmed = client.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some(mac) = parse_normalized_mac(trimmed) {
            return Some(mac);
        }
        self.ip_to_mac.get(&trimmed.to_ascii_lowercase()).cloned()
    }
}

fn normalize_mac_str(raw: &str) -> String {
    raw.trim().replace('-', ":").to_ascii_lowercase()
}

fn parse_normalized_mac(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.contains(':') && t.contains('-') {
        return None;
    }
    let normalized = normalize_mac_str(t);
    crate::store::is_mac_address(&normalized).then_some(normalized)
}

fn parse_mac_ip_table(arp_raw: &str, leases_raw: &str) -> MacIpTable {
    let mut table = MacIpTable::default();
    let mut record = |ip_raw: &str, mac_raw: &str| {
        let ip = ip_raw.trim().to_ascii_lowercase();
        let Some(mac) = parse_normalized_mac(mac_raw) else {
            return;
        };
        if ip.is_empty() || mac == "00:00:00:00:00:00" {
            return;
        }
        table
            .ip_to_mac
            .entry(ip.clone())
            .or_insert_with(|| mac.clone());
        let ips = table.mac_to_ips.entry(mac).or_default();
        if !ips.iter().any(|existing| existing == &ip) {
            ips.push(ip);
        }
    };

    for line in arp_raw.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() >= 4 {
            record(cols[0], cols[3]);
        }
    }
    for line in leases_raw.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() >= 3 {
            record(cols[2], cols[1]);
        }
    }
    table
}

fn load_system_mac_ip_table() -> MacIpTable {
    if cfg!(windows) || cfg!(test) {
        return MacIpTable::default();
    }
    let arp_raw = std::fs::read_to_string("/proc/net/arp").unwrap_or_default();
    let leases_raw = std::fs::read_to_string("/tmp/dhcp.leases").unwrap_or_default();
    parse_mac_ip_table(&arp_raw, &leases_raw)
}

async fn load_system_mac_ip_table_async() -> MacIpTable {
    if cfg!(windows) || cfg!(test) {
        return MacIpTable::default();
    }
    let (arp_res, leases_res) = tokio::join!(
        tokio::fs::read_to_string("/proc/net/arp"),
        tokio::fs::read_to_string("/tmp/dhcp.leases"),
    );
    parse_mac_ip_table(
        &arp_res.unwrap_or_default(),
        &leases_res.unwrap_or_default(),
    )
}

fn client_matches_entry(
    entry: &str,
    client_ip: &str,
    client_mac: Option<&str>,
    table: &MacIpTable,
) -> bool {
    let entry_trim = entry.trim();
    if entry_trim.is_empty() {
        return false;
    }
    let client_trim = client_ip.trim();
    if !client_trim.is_empty()
        && (entry_trim.eq_ignore_ascii_case(client_trim)
            || crate::store::ip_in_cidr(client_trim, entry_trim))
    {
        return true;
    }
    if let Some(target_mac) = parse_normalized_mac(entry_trim) {
        if let Some(cm) = client_mac
            && parse_normalized_mac(cm).as_deref() == Some(target_mac.as_str())
        {
            return true;
        }
        if parse_normalized_mac(client_trim).as_deref() == Some(target_mac.as_str()) {
            return true;
        }
        if let Some(ips) = table.mac_to_ips.get(&target_mac) {
            return ips.iter().any(|mapped| {
                mapped.eq_ignore_ascii_case(client_trim)
                    || crate::store::ip_in_cidr(client_trim, mapped)
            });
        }
    }
    false
}

/// Deterministic offline route explanation helper for `route_guard` preflight without `/proc` reads.
#[cfg(feature = "monitoring-full")]
pub(crate) fn explain_route_static(store: &RouterStoreData, target: &str) -> RouteExplainResult {
    explain_route_with_mac_table(
        store,
        "192.168.1.100",
        target,
        443,
        "tcp",
        &MacIpTable::default(),
    )
}

/// Trace packet route across `RouterStoreData` (`route_explain`).
#[cfg(any(feature = "mcp", test))]
pub fn explain_route(
    store: &RouterStoreData,
    client_ip: &str,
    target: &str,
    port: u16,
    protocol: &str,
) -> RouteExplainResult {
    let mac_table = load_system_mac_ip_table();
    explain_route_with_mac_table(store, client_ip, target, port, protocol, &mac_table)
}

fn domain_matches_excluded_token(target_lower: &str, raw_rule: &str) -> bool {
    let clean = raw_rule.split('#').next().unwrap_or("").trim();
    if clean.is_empty() || clean.starts_with("//") {
        return false;
    }
    let lower = clean.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("full:") {
        let host = rest.trim();
        !host.is_empty() && target_lower == host
    } else if let Some(rest) = lower
        .strip_prefix("domain_keyword:")
        .or_else(|| lower.strip_prefix("keyword:"))
    {
        let kw = rest.trim();
        !kw.is_empty() && target_lower.contains(kw)
    } else if let Some(rest) = lower
        .strip_prefix("domain_regex:")
        .or_else(|| lower.strip_prefix("regex:"))
    {
        let pat = rest.trim().trim_start_matches('^').trim_end_matches('$');
        !pat.is_empty() && target_lower.contains(pat)
    } else {
        let dom = lower
            .strip_prefix("domain_suffix:")
            .or_else(|| lower.strip_prefix("domain:"))
            .unwrap_or(&lower)
            .trim()
            .trim_start_matches("*.")
            .trim_start_matches('.');
        let norm_dom = crate::config_gen::normalize_domain_ascii(dom);
        let norm_target = crate::config_gen::normalize_domain_ascii(target_lower);
        !norm_dom.is_empty()
            && (norm_target == norm_dom || norm_target.ends_with(&format!(".{norm_dom}")))
    }
}

/// Normalize a user-supplied target (`https://example.com:8443/path`, `[2001:4860::8888]:443`, `host:port`)
/// into `(host_or_ip, effective_port)`.
pub fn normalize_route_target(raw: &str, default_port: u16) -> (String, u16) {
    let mut s = raw.trim();
    if s.is_empty() {
        return (String::new(), default_port);
    }
    for scheme in [
        "https://",
        "http://",
        "wss://",
        "ws://",
        "socks5://",
        "socks://",
    ] {
        if s.as_bytes()
            .get(..scheme.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(scheme.as_bytes()))
        {
            s = &s[scheme.len()..];
            break;
        }
    }
    s = s.split(['/', '?', '#']).next().unwrap_or("").trim();
    if let Some(at_pos) = s.rfind('@') {
        s = &s[at_pos + 1..];
    }
    if let Some(after_open) = s.strip_prefix('[')
        && let Some(close_idx) = after_open.find(']')
    {
        let host = after_open[..close_idx].trim();
        let rest = after_open[close_idx + 1..].trim();
        let port = rest
            .strip_prefix(':')
            .and_then(|p| p.parse::<u16>().ok())
            .filter(|&p| p > 0)
            .unwrap_or(default_port);
        return (host.to_string(), port);
    }
    if s.matches(':').count() == 1
        && let Some((host, port_str)) = s.split_once(':')
        && let Ok(p) = port_str.trim().parse::<u16>()
        && p > 0
    {
        return (host.trim().to_string(), p);
    }
    (s.trim_matches(['[', ']']).to_string(), default_port)
}

fn is_private_or_local_target_ip(target: &str, settings: &crate::store::GlobalSettings) -> bool {
    let Ok(ip) = target.trim().parse::<std::net::IpAddr>() else {
        return false;
    };
    let fakeip_v4 = if settings.fakeip_inet4_range.trim().is_empty() {
        "198.18.0.0/15"
    } else {
        settings.fakeip_inet4_range.trim()
    };
    let fakeip_v6 = if settings.fakeip_inet6_range.trim().is_empty() {
        crate::store::DEFAULT_FAKEIP_V6
    } else {
        settings.fakeip_inet6_range.trim()
    };
    if crate::store::ip_in_cidr(&ip.to_string(), fakeip_v4)
        || crate::store::ip_in_cidr(&ip.to_string(), fakeip_v6)
        || crate::store::ip_in_cidr(&ip.to_string(), crate::store::DEFAULT_FAKEIP_V6)
        || crate::store::ip_in_cidr(&ip.to_string(), crate::store::LEGACY_FAKEIP_V6)
        || crate::store::ip_in_cidr(&ip.to_string(), "100.64.0.0/10")
        || crate::store::ip_in_cidr(&ip.to_string(), "fd7a:115c:a1e0::/48")
    {
        return false;
    }
    match ip {
        std::net::IpAddr::V4(v4) => {
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_multicast()
                || v4.is_broadcast()
                || v4.is_unspecified()
        }
        std::net::IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || v6.is_unicast_link_local()
                || v6.is_unique_local()
        }
    }
}

fn section_has_inline_route_matchers(sec: &crate::store::RoutingSection) -> bool {
    !sec.fully_routed_ips.is_empty()
        || !sec.community_lists.is_empty()
        || !sec.rule_set_urls.is_empty()
        || !sec.rule_set_with_subnets.is_empty()
        || !sec.domain_ip_lists.is_empty()
        || !sec.domains.is_empty()
        || !sec.user_domains.is_empty()
        || !sec.user_subnets.is_empty()
        || !sec.asn_list.is_empty()
        || !sec.geoip_codes.is_empty()
        || !sec.geosite_codes.is_empty()
        || !sec.ports.is_empty()
        || !sec.source_ip_cidr.is_empty()
        || !sec.source_inbounds.is_empty()
        || !sec.source_ports.is_empty()
        || !sec.protocol.is_empty()
        || !sec.dscp.is_empty()
}

fn resolve_section_explain_outbound(
    sec: &crate::store::RoutingSection,
    store: &RouterStoreData,
) -> String {
    if sec.action == "block" || sec.connection_type == "block" {
        "block".to_string()
    } else if matches!(sec.action.as_str(), "direct" | "bypass")
        || matches!(sec.connection_type.as_str(), "direct" | "bypass" | "hosts")
    {
        "direct".to_string()
    } else if !sec.balancer_refs.is_empty() {
        let bal_id = &sec.balancer_refs[0];
        if let Some(b) = store.balancers.iter().find(|b| &b.id == bal_id) {
            format!("bal-{}-{}", sec.id, b.id)
        } else {
            format!("bal-{}-{}", sec.id, bal_id)
        }
    } else {
        sec.outbound_source_refs
            .first()
            .cloned()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| sec.connection_type.clone())
    }
}

fn build_local_lan_route_result(
    client_ip: &str,
    target: &str,
    port: u16,
    proto_lower: &str,
    mut steps: Vec<String>,
    en: bool,
) -> RouteExplainResult {
    let reason = if en {
        format!("Target {target} is a local/private address -> direct LAN bypass")
    } else {
        format!("Назначение {target} является локальным/частным адресом -> прямой LAN-маршрут")
    };
    steps.push(format!("3. {reason}"));
    let sec_label = if en {
        "Local Network (LAN)".to_string()
    } else {
        "Локальная сеть (LAN)".to_string()
    };
    RouteExplainResult {
        client_ip: client_ip.to_string(),
        target: target.to_string(),
        port,
        protocol: proto_lower.to_string(),
        matched_section_id: "local_lan".to_string(),
        matched_section_label: sec_label.clone(),
        matched_section: sec_label,
        matched_condition_id: "local_lan".to_string(),
        matched_reason: reason,
        resolved_outbound: "direct".to_string(),
        selected_outbound: "direct".to_string(),
        dns_strategy: "local".to_string(),
        connection_type: "local".to_string(),
        trace_steps: steps.clone(),
        steps,
    }
}

fn explain_route_with_mac_table(
    store: &RouterStoreData,
    client_ip: &str,
    target: &str,
    port: u16,
    protocol: &str,
    mac_table: &MacIpTable,
) -> RouteExplainResult {
    let en = is_en_lang(&store.settings.lang);
    let (norm_target, eff_port) = normalize_route_target(target, port);
    let effective_target = if norm_target.is_empty() {
        target.trim().to_string()
    } else {
        norm_target
    };
    let target_lower = crate::config_gen::normalize_domain_ascii(&effective_target);
    let proto_lower = protocol.trim().to_ascii_lowercase();
    let resolved_client_mac = mac_table.resolve_client_mac(client_ip);
    let is_local_ip = is_private_or_local_target_ip(&effective_target, &store.settings);
    let match_ctx = RouteMatchTarget {
        client_ip,
        client_mac: resolved_client_mac.as_deref(),
        mac_table,
        target_lower: &target_lower,
        port: eff_port,
        proto_lower: &proto_lower,
        en,
    };
    let dns_label =
        if crate::platform::is_entware() && store.settings.entware_dns_mode != "override" {
            format!("0.0.0.0:{}", store.settings.entware_dns_port)
        } else {
            "127.0.0.42:53".to_string()
        };
    let mut steps = vec![
        if en {
            format!(
                "1. Incoming packet from {client_ip} -> {effective_target}:{eff_port} ({proto_lower})"
            )
        } else {
            format!(
                "1. Входящий пакет от {client_ip} -> {effective_target}:{eff_port} ({proto_lower})"
            )
        },
        if en {
            format!(
                "2. DNS FakeIP pipeline ({dns_label}, strategy: {})",
                store.settings.dns_strategy
            )
        } else {
            format!(
                "2. DNS FakeIP конвейер ({dns_label}, стратегия: {})",
                store.settings.dns_strategy
            )
        },
    ];

    if store
        .settings
        .excluded_ips
        .iter()
        .any(|ip| client_matches_entry(ip, client_ip, resolved_client_mac.as_deref(), mac_table))
    {
        let reason = if en {
            format!("Client {client_ip} is listed in global excluded_ips -> direct")
        } else {
            format!(
                "Клиент {client_ip} входит в глобальные исключения (excluded_ips) -> прямой маршрут"
            )
        };
        steps.push(format!("3. {reason}"));
        let sec_label = if en {
            "Global Client Exclusion (Direct)".to_string()
        } else {
            "Глобальное исключение клиента (Direct)".to_string()
        };
        return RouteExplainResult {
            client_ip: client_ip.to_string(),
            target: effective_target,
            port: eff_port,
            protocol: proto_lower,
            matched_section_id: "excluded_client".to_string(),
            matched_section_label: sec_label.clone(),
            matched_section: sec_label,
            matched_condition_id: "excluded_ips".to_string(),
            matched_reason: reason,
            resolved_outbound: "direct".to_string(),
            selected_outbound: "direct".to_string(),
            dns_strategy: "system (direct)".to_string(),
            connection_type: "direct".to_string(),
            trace_steps: steps.clone(),
            steps,
        };
    }

    // Check parental profiles first
    #[cfg(feature = "parental")]
    for prof in store.profiles.iter().filter(|p| p.enabled) {
        if prof.device_ips.iter().any(|ip| {
            client_matches_entry(ip, client_ip, resolved_client_mac.as_deref(), mac_table)
        }) && prof.blocked_domains.iter().any(|d| {
            target_lower == d.to_ascii_lowercase()
                || target_lower.ends_with(&format!(".{}", d.to_ascii_lowercase()))
        }) {
            steps.push(if en {
                format!("3. Matched parental profile \"{}\" -> BLOCK", prof.label)
            } else {
                format!(
                    "3. Совпадение с семейным профилем «{}» -> БЛОКИРОВКА",
                    prof.label
                )
            });
            let sec_label = if en {
                format!("Parental profile: {}", prof.label)
            } else {
                format!("Семейный профиль: {}", prof.label)
            };
            return RouteExplainResult {
                client_ip: client_ip.to_string(),
                resolved_outbound: "block".to_string(),
                selected_outbound: "block".to_string(),
                dns_strategy: "reject".to_string(),
                connection_type: "block".to_string(),
                trace_steps: steps.clone(),
                steps,
                target: effective_target.clone(),
                port: eff_port,
                protocol: proto_lower,
                matched_section_id: prof.id.clone(),
                matched_section_label: sec_label.clone(),
                matched_section: sec_label,
                matched_condition_id: "blocked_domains".to_string(),
                matched_reason: if en {
                    format!("Domain '{effective_target}' is blocked by parental profile")
                } else {
                    format!("Домен '{effective_target}' заблокирован семейным профилем")
                },
            };
        }
    }

    // DNS sections emit domain-only `direct` routing rules before all other section rules.
    // Check them first so that a domain in a DNS section is not incorrectly attributed to a
    // later proxy catch-all section whose IP-based rule-set might match the resolved address.
    for sec in store.sections.iter().filter(|s| s.enabled) {
        if sec.action != "dns" && sec.connection_type != "dns" {
            continue;
        }
        if effective_target.parse::<std::net::IpAddr>().is_ok() {
            continue;
        }
        // Collect domains from inline fields and condition_refs (non-inverted only).
        let mut dns_sec_domains: Vec<&str> = Vec::new();
        for d in sec.user_domains.iter().chain(sec.domains.iter()) {
            let t = d.trim();
            if !t.is_empty() {
                dns_sec_domains.push(t);
            }
        }
        for cref in &sec.condition_refs {
            if let Some(cond) = store.conditions.iter().find(|c| c.id == *cref) {
                if !cond.enabled || cond.invert {
                    continue;
                }
                for d in cond.user_domains.iter().chain(cond.domains.iter()) {
                    let t = d.trim();
                    if !t.is_empty() {
                        dns_sec_domains.push(t);
                    }
                }
            }
        }
        let matched_dns_sec = dns_sec_domains.iter().any(|d| {
            let raw = d.trim_start_matches("full:");
            target_lower == raw.to_ascii_lowercase()
                || target_lower.ends_with(&format!(".{}", raw.to_ascii_lowercase()))
        });
        if matched_dns_sec {
            let reason = if en {
                format!(
                    "Domain '{effective_target}' is in DNS section \"{}\"; routed direct with custom DNS resolver",
                    sec.label
                )
            } else {
                format!(
                    "Домен '{effective_target}' находится в DNS-секции «{}»; маршрут direct с кастомным резолвером",
                    sec.label
                )
            };
            steps.push(if en {
                format!(
                    "3. Domain matched DNS section \"{}\" -> DIRECT (custom DNS)",
                    sec.label
                )
            } else {
                format!(
                    "3. Домен совпал с DNS-секцией «{}» → НАПРЯМУЮ (кастомный DNS)",
                    sec.label
                )
            });
            return RouteExplainResult {
                client_ip: client_ip.to_string(),
                target: effective_target,
                port: eff_port,
                protocol: proto_lower,
                matched_section_id: sec.id.clone(),
                matched_section_label: sec.label.clone(),
                matched_section: sec.label.clone(),
                matched_condition_id: "dns_section_domain".to_string(),
                matched_reason: reason,
                resolved_outbound: "direct".to_string(),
                selected_outbound: "direct".to_string(),
                dns_strategy: format!("custom DNS via section \"{}\"", sec.label),
                connection_type: "direct".to_string(),
                trace_steps: steps.clone(),
                steps,
            };
        }
    }

    // Запоминаем первое условие, чьи списки прочитать не удалось: без этого
    // финальный fallback не имеет права утверждать определённый «direct».
    let mut undetermined_reason: Option<String> = None;
    for sec in store.sections.iter().filter(|s| s.enabled) {
        if sec.action == "dns" || sec.connection_type == "dns" {
            continue;
        }
        let resolved_out = resolve_section_explain_outbound(sec, store);

        let is_excluded_client = sec.excluded_ips.iter().any(|ip| {
            client_matches_entry(ip, client_ip, resolved_client_mac.as_deref(), mac_table)
        });
        let is_excluded_port = port_list_matches_port(&sec.exclude_ports, eff_port);
        let is_excluded_domain = sec
            .exclude_domains
            .iter()
            .any(|d| domain_matches_excluded_token(&target_lower, d));
        let is_excluded_subnet = sec.exclude_subnets.iter().any(|s| {
            let clean = s.trim();
            !clean.is_empty()
                && (clean.eq_ignore_ascii_case(&target_lower)
                    || crate::store::ip_in_cidr(effective_target.trim(), clean))
        });
        if is_excluded_client || is_excluded_port || is_excluded_domain || is_excluded_subnet {
            continue;
        }

        let fakeip_active = store.settings.fakeip_enabled;
        let fakeip_v4_label = if store.settings.fakeip_inet4_range.trim().is_empty() {
            "198.18.0.0/15"
        } else {
            store.settings.fakeip_inet4_range.trim()
        };
        let dns_strategy = if fakeip_active && !resolved_out.eq_ignore_ascii_case("direct") {
            format!("fakeip ({fakeip_v4_label})")
        } else if fakeip_active {
            "fakeip / realip".to_string()
        } else {
            "system (77.88.8.8)".to_string()
        };

        if !is_local_ip
            && sec.fully_routed_ips.iter().any(|ip| {
                client_matches_entry(ip, client_ip, resolved_client_mac.as_deref(), mac_table)
            })
        {
            steps.push(if en {
                format!(
                    "3. Client {client_ip} is in full-routing list of section \"{}\" -> {resolved_out}",
                    sec.label
                )
            } else {
                format!(
                    "3. Клиент {client_ip} входит в список полной маршрутизации секции «{}» -> {resolved_out}",
                    sec.label
                )
            });
            return RouteExplainResult {
                client_ip: client_ip.to_string(),
                target: effective_target,
                port: eff_port,
                protocol: proto_lower,
                matched_section_id: sec.id.clone(),
                matched_section_label: sec.label.clone(),
                matched_section: sec.label.clone(),
                matched_condition_id: "fully_routed_ips".to_string(),
                matched_reason: if en {
                    format!("Client {client_ip} is listed in fully_routed_ips")
                } else {
                    format!("Клиент {client_ip} задан в fully_routed_ips")
                },
                resolved_outbound: resolved_out.clone(),
                selected_outbound: resolved_out,
                dns_strategy,
                connection_type: sec.connection_type.clone(),
                trace_steps: steps.clone(),
                steps,
            };
        }

        // Check referenced conditions (aligned with sec.condition_expression and sec.condition_operator)
        let sec_expr_trimmed = sec.condition_expression.trim();
        let sec_op_lower = sec.condition_operator.trim().to_ascii_lowercase();
        let active_ref_conds: Vec<&crate::store::TrafficCondition> = sec
            .condition_refs
            .iter()
            .filter_map(|cref| store.conditions.iter().find(|c| &c.id == cref && c.enabled))
            .collect();

        if !sec_expr_trimmed.is_empty() {
            if let Some(parsed_expr) = crate::store::parse_condition_bool_expr(sec_expr_trimmed) {
                match eval_section_condition_bool_expr(
                    &parsed_expr,
                    &store.conditions,
                    &match_ctx,
                    sec_expr_trimmed,
                ) {
                    Some(ConditionMatch::Undetermined(reason)) => {
                        undetermined_reason.get_or_insert(reason);
                    }
                    Some(ConditionMatch::Matched(reason)) => {
                        steps.push(if en {
                            format!(
                                "3. Matched condition expression \"{sec_expr_trimmed}\" ({reason}) in section \"{}\"",
                                sec.label
                            )
                        } else {
                            format!(
                                "3. Совпадение с булевым выражением «{sec_expr_trimmed}» ({reason}) в секции «{}»",
                                sec.label
                            )
                        });
                        steps.push(if en {
                            format!(
                                "4. Outbound handler: {resolved_out} ({})",
                                sec.connection_type
                            )
                        } else {
                            format!(
                                "4. Выходной обработчик: {resolved_out} ({})",
                                sec.connection_type
                            )
                        });
                        return RouteExplainResult {
                            client_ip: client_ip.to_string(),
                            target: effective_target,
                            port: eff_port,
                            protocol: proto_lower,
                            matched_section_id: sec.id.clone(),
                            matched_section_label: sec.label.clone(),
                            matched_section: sec.label.clone(),
                            matched_condition_id: "condition_expression".to_string(),
                            matched_reason: reason,
                            resolved_outbound: resolved_out.clone(),
                            selected_outbound: resolved_out,
                            dns_strategy,
                            connection_type: sec.connection_type.clone(),
                            trace_steps: steps.clone(),
                            steps,
                        };
                    }
                    None => {}
                }
            }
        } else if sec_op_lower == "not" {
            if !active_ref_conds.is_empty() {
                let mut any_matched = false;
                let mut any_undetermined: Option<String> = None;
                for cond in &active_ref_conds {
                    match match_condition_against_target_with_table(
                        cond,
                        &store.conditions,
                        &match_ctx,
                    ) {
                        Some(ConditionMatch::Matched(_)) => {
                            any_matched = true;
                            break;
                        }
                        Some(ConditionMatch::Undetermined(reason)) => {
                            any_undetermined.get_or_insert(reason);
                        }
                        None => {}
                    }
                }
                if !any_matched {
                    if let Some(reason) = any_undetermined {
                        undetermined_reason.get_or_insert(reason);
                    } else {
                        let cond_labels = active_ref_conds
                            .iter()
                            .map(|c| {
                                if c.name.trim().is_empty() {
                                    c.id.as_str()
                                } else {
                                    c.name.as_str()
                                }
                            })
                            .collect::<Vec<_>>()
                            .join(", ");
                        let matched_cond_id = if active_ref_conds.len() == 1 {
                            active_ref_conds[0].id.clone()
                        } else {
                            format!(
                                "not({})",
                                active_ref_conds
                                    .iter()
                                    .map(|c| c.id.as_str())
                                    .collect::<Vec<_>>()
                                    .join(",")
                            )
                        };
                        let reason = if en {
                            format!("NOT ({cond_labels})")
                        } else {
                            format!("НЕ ({cond_labels})")
                        };
                        steps.push(if en {
                            format!(
                                "3. Matched inverted condition ({reason}) in section \"{}\"",
                                sec.label
                            )
                        } else {
                            format!(
                                "3. Совпадение с инвертированным условием ({reason}) в секции «{}»",
                                sec.label
                            )
                        });
                        steps.push(if en {
                            format!(
                                "4. Outbound handler: {resolved_out} ({})",
                                sec.connection_type
                            )
                        } else {
                            format!(
                                "4. Выходной обработчик: {resolved_out} ({})",
                                sec.connection_type
                            )
                        });
                        return RouteExplainResult {
                            client_ip: client_ip.to_string(),
                            target: effective_target,
                            port: eff_port,
                            protocol: proto_lower,
                            matched_section_id: sec.id.clone(),
                            matched_section_label: sec.label.clone(),
                            matched_section: sec.label.clone(),
                            matched_condition_id: matched_cond_id,
                            matched_reason: reason,
                            resolved_outbound: resolved_out.clone(),
                            selected_outbound: resolved_out,
                            dns_strategy,
                            connection_type: sec.connection_type.clone(),
                            trace_steps: steps.clone(),
                            steps,
                        };
                    }
                }
            }
        } else if sec_op_lower == "and" && active_ref_conds.len() >= 2 {
            let mut all_reasons = Vec::with_capacity(active_ref_conds.len());
            let mut any_failed = false;
            let mut first_undetermined: Option<String> = None;
            for cond in &active_ref_conds {
                match match_condition_against_target_with_table(cond, &store.conditions, &match_ctx)
                {
                    Some(ConditionMatch::Matched(reason)) => all_reasons.push(reason),
                    Some(ConditionMatch::Undetermined(reason)) => {
                        first_undetermined.get_or_insert(reason);
                    }
                    None => {
                        any_failed = true;
                        break;
                    }
                }
            }
            if !any_failed {
                if let Some(reason) = first_undetermined {
                    undetermined_reason.get_or_insert(reason);
                } else {
                    let cond_labels = active_ref_conds
                        .iter()
                        .map(|c| {
                            if c.name.trim().is_empty() {
                                c.id.as_str()
                            } else {
                                c.name.as_str()
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(" AND ");
                    let matched_cond_id = active_ref_conds
                        .iter()
                        .map(|c| c.id.as_str())
                        .collect::<Vec<_>>()
                        .join("+");
                    let reason = all_reasons.join(" AND ");
                    steps.push(if en {
                        format!(
                            "3. Matched combined AND conditions \"{cond_labels}\" ({reason}) in section \"{}\"",
                            sec.label
                        )
                    } else {
                        format!(
                            "3. Совпадение всех условий AND «{cond_labels}» ({reason}) в секции «{}»",
                            sec.label
                        )
                    });
                    steps.push(if en {
                        format!(
                            "4. Outbound handler: {resolved_out} ({})",
                            sec.connection_type
                        )
                    } else {
                        format!(
                            "4. Выходной обработчик: {resolved_out} ({})",
                            sec.connection_type
                        )
                    });
                    return RouteExplainResult {
                        client_ip: client_ip.to_string(),
                        target: effective_target,
                        port: eff_port,
                        protocol: proto_lower,
                        matched_section_id: sec.id.clone(),
                        matched_section_label: sec.label.clone(),
                        matched_section: sec.label.clone(),
                        matched_condition_id: matched_cond_id,
                        matched_reason: reason,
                        resolved_outbound: resolved_out.clone(),
                        selected_outbound: resolved_out,
                        dns_strategy,
                        connection_type: sec.connection_type.clone(),
                        trace_steps: steps.clone(),
                        steps,
                    };
                }
            }
        } else {
            for cond in &active_ref_conds {
                match match_condition_against_target_with_table(cond, &store.conditions, &match_ctx)
                {
                    Some(ConditionMatch::Undetermined(reason)) => {
                        undetermined_reason.get_or_insert(reason);
                    }
                    Some(ConditionMatch::Matched(reason)) => {
                        steps.push(if en {
                            format!(
                                "3. Matched condition \"{}\" ({reason}) in section \"{}\"",
                                cond.name, sec.label
                            )
                        } else {
                            format!(
                                "3. Совпадение с условием «{}» ({reason}) в секции «{}»",
                                cond.name, sec.label
                            )
                        });
                        steps.push(if en {
                            format!(
                                "4. Outbound handler: {resolved_out} ({})",
                                sec.connection_type
                            )
                        } else {
                            format!(
                                "4. Выходной обработчик: {resolved_out} ({})",
                                sec.connection_type
                            )
                        });
                        return RouteExplainResult {
                            client_ip: client_ip.to_string(),
                            target: effective_target,
                            port: eff_port,
                            protocol: proto_lower,
                            matched_section_id: sec.id.clone(),
                            matched_section_label: sec.label.clone(),
                            matched_section: sec.label.clone(),
                            matched_condition_id: cond.id.clone(),
                            matched_reason: reason,
                            resolved_outbound: resolved_out.clone(),
                            selected_outbound: resolved_out,
                            dns_strategy,
                            connection_type: sec.connection_type.clone(),
                            trace_steps: steps.clone(),
                            steps,
                        };
                    }
                    None => {}
                }
            }
        }

        // Handle GeoIP exclude_direct before inline matcher evaluation
        if !sec.geoip_codes.is_empty()
            && sec.geoip_mode.trim().eq_ignore_ascii_case("exclude_direct")
            && resolved_out != "direct"
        {
            let comm_dirs = default_community_subnet_dirs();
            for code in &sec.geoip_codes {
                let code_lc = code.trim().to_ascii_lowercase();
                if !code_lc.is_empty()
                    && (check_community_ip_match_in_dirs(&target_lower, &code_lc, &comm_dirs)
                        || check_community_ip_match_in_dirs(
                            &target_lower,
                            &format!("geoip-{code_lc}"),
                            &comm_dirs,
                        ))
                {
                    let reason = if en {
                        format!(
                            "GeoIP exclude_direct ({code}) matched in section \"{}\"",
                            sec.label
                        )
                    } else {
                        format!(
                            "GeoIP exclude_direct ({code}) сработал в секции «{}»",
                            sec.label
                        )
                    };
                    steps.push(format!("3. {reason}"));
                    return RouteExplainResult {
                        client_ip: client_ip.to_string(),
                        target: effective_target,
                        port: eff_port,
                        protocol: proto_lower,
                        matched_section_id: sec.id.clone(),
                        matched_section_label: sec.label.clone(),
                        matched_section: sec.label.clone(),
                        matched_condition_id: format!("geoip-exclude-{code_lc}"),
                        matched_reason: reason,
                        resolved_outbound: "direct".to_string(),
                        selected_outbound: "direct".to_string(),
                        dns_strategy: "fakeip / realip".to_string(),
                        connection_type: "direct".to_string(),
                        trace_steps: steps.clone(),
                        steps,
                    };
                }
            }
        }

        // Also check inline section domains/lists/geosite/ports/protocol
        let has_inline_targets = !sec.community_lists.is_empty()
            || !sec.rule_set_urls.is_empty()
            || !sec.rule_set_with_subnets.is_empty()
            || !sec.domain_ip_lists.is_empty()
            || !sec.domains.is_empty()
            || !sec.user_domains.is_empty()
            || !sec.user_subnets.is_empty()
            || !sec.geoip_codes.is_empty()
            || !sec.geosite_codes.is_empty();
        let has_active_cond_ref = !active_ref_conds.is_empty() || !sec_expr_trimmed.is_empty();
        if has_inline_targets || !has_active_cond_ref {
            let inline_l4_proto = if sec.protocol.len() == 1
                && (sec.protocol[0].eq_ignore_ascii_case("tcp")
                    || sec.protocol[0].eq_ignore_ascii_case("udp"))
            {
                sec.protocol[0].clone()
            } else {
                String::new()
            };
            let inline_cond = crate::store::TrafficCondition {
                id: sec.id.clone(),
                enabled: true,
                name: sec.label.clone(),
                condition_type: "atomic".to_string(),
                community_lists: sec.community_lists.clone(),
                community_subnets: sec.community_subnets,
                rule_set: sec.rule_set_urls.clone(),
                rule_set_with_subnets: sec.rule_set_with_subnets.clone(),
                domain_ip_lists: sec.domain_ip_lists.clone(),
                domains: sec.domains.clone(),
                user_domains: sec.user_domains.clone(),
                exclude_domains: sec.exclude_domains.clone(),
                user_subnets: sec.user_subnets.clone(),
                exclude_subnets: sec.exclude_subnets.clone(),
                geoip_codes: sec.geoip_codes.clone(),
                geoip_mode: sec.geoip_mode.clone(),
                geosite_codes: sec.geosite_codes.clone(),
                client_ips: sec.source_ip_cidr.clone(),
                source_macs: sec.source_macs.clone(),
                ports: sec.ports.clone(),
                source_ports: sec.source_ports.clone(),
                dscp: sec.dscp.clone(),
                l4_proto: inline_l4_proto,
                ..Default::default()
            };
            match match_condition_against_target_with_table(
                &inline_cond,
                &store.conditions,
                &match_ctx,
            ) {
                Some(ConditionMatch::Undetermined(reason)) => {
                    undetermined_reason.get_or_insert(reason);
                }
                Some(ConditionMatch::Matched(reason)) => {
                    steps.push(if en {
                        format!("3. Matched section \"{}\" rules ({reason})", sec.label)
                    } else {
                        format!(
                            "3. Совпадение с правилами секции «{}» ({reason})",
                            sec.label
                        )
                    });
                    steps.push(if en {
                        format!(
                            "4. Outbound handler: {resolved_out} ({})",
                            sec.connection_type
                        )
                    } else {
                        format!(
                            "4. Выходной обработчик: {resolved_out} ({})",
                            sec.connection_type
                        )
                    });
                    return RouteExplainResult {
                        client_ip: client_ip.to_string(),
                        target: effective_target,
                        port: eff_port,
                        protocol: proto_lower,
                        matched_section_id: sec.id.clone(),
                        matched_section_label: sec.label.clone(),
                        matched_section: sec.label.clone(),
                        matched_condition_id: sec.id.clone(),
                        matched_reason: reason,
                        resolved_outbound: resolved_out.clone(),
                        selected_outbound: resolved_out,
                        dns_strategy,
                        connection_type: sec.connection_type.clone(),
                        trace_steps: steps.clone(),
                        steps,
                    };
                }
                None => {}
            }
        }

        let is_empty_catch_all = sec.condition_refs.is_empty()
            && sec_expr_trimmed.is_empty()
            && !section_has_inline_route_matchers(sec);
        if sec.match_all || is_empty_catch_all {
            if is_local_ip {
                return build_local_lan_route_result(
                    client_ip,
                    &effective_target,
                    eff_port,
                    &proto_lower,
                    steps,
                    en,
                );
            }
            let cond_id = if sec.match_all {
                "match_all"
            } else {
                "section_catch_all"
            };
            let reason = if en {
                format!(
                    "Section \"{}\" is configured to route all traffic ({cond_id})",
                    sec.label
                )
            } else {
                format!(
                    "Секция «{}» настроена на перехват всего трафика ({cond_id})",
                    sec.label
                )
            };
            steps.push(format!("3. {reason}"));
            steps.push(if en {
                format!(
                    "4. Outbound handler: {resolved_out} ({})",
                    sec.connection_type
                )
            } else {
                format!(
                    "4. Выходной обработчик: {resolved_out} ({})",
                    sec.connection_type
                )
            });
            return RouteExplainResult {
                client_ip: client_ip.to_string(),
                target: effective_target,
                port: eff_port,
                protocol: proto_lower,
                matched_section_id: sec.id.clone(),
                matched_section_label: sec.label.clone(),
                matched_section: sec.label.clone(),
                matched_condition_id: cond_id.to_string(),
                matched_reason: reason,
                resolved_outbound: resolved_out.clone(),
                selected_outbound: resolved_out,
                dns_strategy,
                connection_type: sec.connection_type.clone(),
                trace_steps: steps.clone(),
                steps,
            };
        }
    }

    if store
        .settings
        .routing_strategy
        .trim()
        .eq_ignore_ascii_case("full_tunnel")
    {
        if is_local_ip {
            return build_local_lan_route_result(
                client_ip,
                &effective_target,
                eff_port,
                &proto_lower,
                steps,
                en,
            );
        }
        let def_sec_id = store.settings.default_tunnel_section.trim();
        let target_sec = store
            .sections
            .iter()
            .find(|s| s.enabled && s.id == def_sec_id)
            .or_else(|| {
                store.sections.iter().find(|s| {
                    s.enabled
                        && !matches!(s.action.as_str(), "dns" | "direct" | "bypass" | "block")
                        && !matches!(
                            s.connection_type.as_str(),
                            "dns" | "direct" | "bypass" | "hosts" | "block" | "desync"
                        )
                })
            })
            .or_else(|| {
                store.sections.iter().find(|s| {
                    s.enabled
                        && !matches!(s.action.as_str(), "dns" | "direct" | "bypass" | "block")
                        && !matches!(
                            s.connection_type.as_str(),
                            "dns" | "direct" | "bypass" | "hosts" | "block"
                        )
                })
            });
        if let Some(sec) = target_sec {
            let resolved_out = resolve_section_explain_outbound(sec, store);
            let reason = if en {
                format!(
                    "Full Tunnel mode routes remaining traffic via \"{}\"",
                    sec.label
                )
            } else {
                format!(
                    "Режим полного туннелирования (Full Tunnel) направляет трафик через «{}»",
                    sec.label
                )
            };
            steps.push(format!("3. {reason}"));
            return RouteExplainResult {
                client_ip: client_ip.to_string(),
                target: effective_target,
                port: eff_port,
                protocol: proto_lower,
                matched_section_id: sec.id.clone(),
                matched_section_label: sec.label.clone(),
                matched_section: sec.label.clone(),
                matched_condition_id: "full_tunnel".to_string(),
                matched_reason: reason,
                resolved_outbound: resolved_out.clone(),
                selected_outbound: resolved_out,
                dns_strategy: if store.settings.fakeip_enabled {
                    "fakeip".to_string()
                } else {
                    "system".to_string()
                },
                connection_type: sec.connection_type.clone(),
                trace_steps: steps.clone(),
                steps,
            };
        } else if crate::store::has_fail_closed_section(store)
            || !store.settings.emergency_direct_bypass
        {
            let reason = if en {
                "Full Tunnel fail-closed reject (no active tunnel outbound)".to_string()
            } else {
                "Блокировка Full Tunnel fail-closed (нет активного туннельного узла)".to_string()
            };
            steps.push(format!("3. {reason}"));
            return RouteExplainResult {
                client_ip: client_ip.to_string(),
                target: effective_target,
                port: eff_port,
                protocol: proto_lower,
                matched_section_id: "full_tunnel_reject".to_string(),
                matched_section_label: "Full Tunnel (Reject)".to_string(),
                matched_section: "Full Tunnel (Reject)".to_string(),
                matched_condition_id: "full_tunnel_reject".to_string(),
                matched_reason: reason,
                resolved_outbound: "block".to_string(),
                selected_outbound: "block".to_string(),
                dns_strategy: "reject".to_string(),
                connection_type: "block".to_string(),
                trace_steps: steps.clone(),
                steps,
            };
        }
    }

    // Какие-то условия ссылаются на списки, содержимое которых прочитать не удалось:
    // утверждать определённый Direct в этом случае нельзя.
    if let Some(reason) = undetermined_reason {
        steps.push(format!("3. {reason}"));
        let sec_label = if en {
            "Undetermined (Unknown)"
        } else {
            "Неопределено (Unknown)"
        };
        return RouteExplainResult {
            client_ip: client_ip.to_string(),
            target: effective_target,
            port: eff_port,
            protocol: proto_lower,
            matched_section_id: "unknown".to_string(),
            matched_section_label: sec_label.to_string(),
            matched_section: sec_label.to_string(),
            matched_condition_id: "unknown".to_string(),
            matched_reason: reason,
            resolved_outbound: "direct".to_string(),
            selected_outbound: "direct".to_string(),
            dns_strategy: "system (77.88.8.8)".to_string(),
            connection_type: "direct".to_string(),
            trace_steps: steps.clone(),
            steps,
        };
    }

    steps.push(if en {
        "3. No section rules matched -> fallback route (route.final = direct)".to_string()
    } else {
        "3. Ни одно правило секций не совпало -> маршрут по умолчанию (route.final = direct)"
            .to_string()
    });
    let final_section = if en {
        "Direct Route (Direct)"
    } else {
        "Прямой маршрут (Direct)"
    };
    RouteExplainResult {
        client_ip: client_ip.to_string(),
        target: effective_target,
        port: eff_port,
        protocol: proto_lower,
        matched_section_id: "final".to_string(),
        matched_section_label: final_section.to_string(),
        matched_section: final_section.to_string(),
        matched_condition_id: "none".to_string(),
        matched_reason: if en {
            "No conditions matched; routed directly (direct)".to_string()
        } else {
            "Не совпало ни одно условие; направлено напрямую (direct)".to_string()
        },
        resolved_outbound: "direct".to_string(),
        selected_outbound: "direct".to_string(),
        dns_strategy: "system (77.88.8.8)".to_string(),
        connection_type: "direct".to_string(),
        trace_steps: steps.clone(),
        steps,
    }
}

fn match_list_tag_against_domain(tag_lower: &str, target_lower: &str) -> bool {
    if target_lower.contains(tag_lower) {
        return true;
    }
    let has = |needles: &[&str]| {
        needles.iter().any(|n| {
            target_lower == *n
                || target_lower.ends_with(&format!(".{n}"))
                || target_lower.contains(n)
        })
    };
    match tag_lower {
        "youtube" => has(&[
            "youtube.com",
            "youtu.be",
            "googlevideo.com",
            "ytimg.com",
            "yt3.ggpht.com",
        ]),
        "discord" => has(&[
            "discord.com",
            "discord.gg",
            "discordapp.com",
            "discordapp.net",
            "discord.media",
        ]),
        "telegram" => has(&[
            "t.me",
            "telegram.org",
            "telegram.me",
            "telegra.ph",
            "telesco.pe",
            "tdesktop.com",
            "tx.me",
            "tg.dev",
        ]),
        "openai" | "chatgpt" => has(&[
            "openai.com",
            "chatgpt.com",
            "oaistatic.com",
            "oaiusercontent.com",
        ]),
        "qwen" => has(&[
            "qwen.ai",
            "chat.qwen.ai",
            "qwenlm.ai",
            "tongyi.com",
            "tongyi.aliyun.com",
            "dashscope.aliyuncs.com",
            "modelscope.cn",
        ]),
        "kimi" => has(&[
            "kimi.com",
            "kimi.ai",
            "kimi.moonshot.cn",
            "moonshot.cn",
            "moonshot.ai",
            "byteoversea.com",
            "volcengine.com",
            "volces.com",
            "bytedance.com",
            "bytecdn.com",
            "byted.org",
            "byteimg.com",
        ]),
        "paas_db" => has(&["vercel.com", "supabase.com", "supabase.co", "neon.tech"]),
        "kick" => has(&["kick.com"]),
        "ai" | "ai_all" => has(&[
            "openai.com",
            "chatgpt.com",
            "claude.ai",
            "anthropic.com",
            "gemini.google.com",
            "perplexity.ai",
            "x.ai",
            "grok.com",
            "deepseek.com",
            "huggingface.co",
            "mistral.ai",
            "qwen.ai",
            "chat.qwen.ai",
            "qwenlm.ai",
            "kimi.com",
            "kimi.ai",
            "kimi.moonshot.cn",
            "moonshot.ai",
            "moonshot.cn",
            "byteoversea.com",
            "volcengine.com",
            "volces.com",
            "bytedance.com",
            "bytecdn.com",
            "byted.org",
            "byteimg.com",
        ]),
        "meta" => has(&[
            "instagram.com",
            "cdninstagram.com",
            "facebook.com",
            "fb.com",
            "fbcdn.net",
            "threads.net",
            "whatsapp.com",
        ]),
        "instagram" => has(&["instagram.com", "cdninstagram.com", "ig.me"]),
        "facebook" => has(&["facebook.com", "fb.com", "fbcdn.net"]),
        "twitter" | "x" => has(&["x.com", "twitter.com", "twimg.com", "t.co"]),
        "spotify" => has(&["spotify.com", "scdn.co", "spotifycdn.com"]),
        "netflix" => has(&["netflix.com", "nflxvideo.net", "nflximg.net"]),
        "twitch" => has(&["twitch.tv", "ttvnw.net", "jtvnw.net"]),
        "twitch_ads" => {
            matches!(target_lower, "twitch.tv" | "www.twitch.tv")
                || has(&[
                    "gql.twitch.tv",
                    "usher.ttvnw.net",
                    "ads.twitch.tv",
                    "playlist.ttvnw.net",
                    "static-cdn.jtvnw.net",
                ])
        }
        "tiktok" => has(&["tiktok.com", "tiktokcdn.com", "tiktokv.com", "musical.ly"]),
        "google" => has(&[
            "google.com",
            "gstatic.com",
            "googleapis.com",
            "gmail.com",
            "g.co",
        ]),
        "github" => has(&[
            "github.com",
            "githubusercontent.com",
            "githubassets.com",
            "github.io",
        ]),
        "cloudflare" => has(&[
            "cloudflare.com",
            "cloudflareclient.com",
            "cloudflare-dns.com",
            "one.one.one.one",
        ]),
        "ru" | "category-gov-ru" | "ru_whitelist" | "ru_only_inside" | "ru_domains" => {
            has(&[
                "ya.ru",
                "yandex.ru",
                "vk.com",
                "ok.ru",
                "mail.ru",
                "gosuslugi.ru",
                "sberbank.ru",
                "ozon.ru",
                "wildberries.ru",
                "avito.ru",
                "kinopoisk.ru",
            ]) || target_lower.ends_with(".ru")
                || target_lower.ends_with(".su")
        }
        _ => false,
    }
}

fn check_community_ip_match_in_dirs(
    target_ip: &str,
    community_name: &str,
    dirs: &[std::path::PathBuf],
) -> bool {
    let target_t = target_ip.trim();
    if target_t.parse::<std::net::IpAddr>().is_err() {
        return false;
    }
    let name_lc = community_name.trim().to_ascii_lowercase();
    if name_lc.is_empty() {
        return false;
    }
    let canonical =
        crate::config_gen::canonical_community_subnet_service(&name_lc).to_ascii_lowercase();
    let mut names = vec![name_lc.as_str()];
    if canonical != name_lc {
        names.push(canonical.as_str());
    }
    for dir in dirs {
        for name in &names {
            let path = dir.join(format!("community-subnets-{name}.lst"));
            if let Ok(raw) = std::fs::read_to_string(&path) {
                for cidr in crate::config_gen::parse_valid_cidr_list(&raw) {
                    if crate::store::ip_in_cidr(target_t, &cidr) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Результат сопоставления одного условия с целью.
enum ConditionMatch {
    /// Условие совпало (строка — причина для трассировки).
    Matched(String),
    /// Содержимое одного из списков условия прочитать не удалось — исход неопределённый.
    Undetermined(String),
}

/// Результат проверки содержимого списка правил по файлам на диске.
enum ListContent {
    /// Содержимое прочитано, цель найдена.
    Matched,
    /// Содержимое прочитано, совпадений нет.
    NotMatched,
    /// Содержимое прочитать не удалось (файл отсутствует либо бинарный формат без парсера).
    Unavailable,
}

/// Candidate files for a rule-set token: an explicit path wins outright, otherwise the
/// bare name is looked up in the known ruleset directories (`.lst` text and JSON rulesets).
fn rule_set_content_files(clean: &str, dirs: &[std::path::PathBuf]) -> Vec<std::path::PathBuf> {
    if crate::config_gen::is_remote_ruleset_url(clean) {
        return Vec::new();
    }
    if clean.contains('/') || clean.contains('\\') {
        return vec![std::path::PathBuf::from(clean)];
    }
    let mut stems: Vec<String> = Vec::new();
    for base in [clean, clean.strip_prefix("trs-").unwrap_or(clean)] {
        for stem in [base.to_string(), format!("community-{base}")] {
            if !stem.is_empty() && !stems.contains(&stem) {
                stems.push(stem);
            }
        }
    }
    let mut out = Vec::new();
    for dir in dirs {
        for stem in &stems {
            for name in [
                format!("{stem}.lst"),
                format!("{stem}-ruleset.json"),
                format!("{stem}.json"),
            ] {
                let p = dir.join(name);
                if !out.contains(&p) {
                    out.push(p);
                }
            }
        }
    }
    out
}

/// Match a parsed ruleset JSON (`rules` array / `domain` / `domain_suffix` keys) against the target.
fn json_rules_match_target(v: &serde_json::Value, target_lower: &str, is_ip: bool) -> bool {
    if is_ip {
        return false;
    }
    if let Some(rules) = v.get("rules").and_then(serde_json::Value::as_array) {
        return rules
            .iter()
            .any(|r| json_rules_match_target(r, target_lower, is_ip));
    }
    if let Some(entries) = v.get("domain_suffix").and_then(serde_json::Value::as_array)
        && entries
            .iter()
            .filter_map(serde_json::Value::as_str)
            .any(|e| domain_matches_excluded_token(target_lower, e))
    {
        return true;
    }
    if let Some(entries) = v
        .get("domain_keyword")
        .and_then(serde_json::Value::as_array)
        && entries
            .iter()
            .filter_map(serde_json::Value::as_str)
            .any(|e| {
                let kw = e.trim().to_ascii_lowercase();
                !kw.is_empty() && target_lower.contains(&kw)
            })
    {
        return true;
    }
    if let Some(entries) = v.get("domain").and_then(serde_json::Value::as_array) {
        return entries
            .iter()
            .filter_map(serde_json::Value::as_str)
            .any(|e| {
                let d = e.trim().trim_start_matches('.').to_ascii_lowercase();
                !d.is_empty() && target_lower == d
            });
    }
    false
}

/// Check the actual content of a rule-set (`.lst` text or `*-ruleset.json`) for the target.
/// Binary `.trs`/`.srs` have no parser here, so such a list yields [`ListContent::Unavailable`].
fn check_rule_set_list_content(
    clean: &str,
    target_lower: &str,
    dirs: &[std::path::PathBuf],
) -> ListContent {
    let is_ip = target_lower.parse::<std::net::IpAddr>().is_ok();
    let mut readable = false;
    let mut unreadable = false;
    for path in rule_set_content_files(clean, dirs) {
        if !path.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .map(|e| e.to_ascii_lowercase().to_string_lossy().into_owned())
            .unwrap_or_default();
        if ext == "trs" || ext == "srs" {
            // бинарный формат: парсера содержимого в панели нет
            unreadable = true;
            continue;
        }
        let raw = match std::fs::read_to_string(&path) {
            Ok(raw) => raw,
            Err(_) => {
                unreadable = true;
                continue;
            }
        };
        if ext == "json" {
            match serde_json::from_str::<serde_json::Value>(&raw) {
                Ok(v) => {
                    readable = true;
                    if json_rules_match_target(&v, target_lower, is_ip) {
                        return ListContent::Matched;
                    }
                }
                Err(_) => unreadable = true,
            }
            continue;
        }
        readable = true;
        let matched = if is_ip {
            crate::config_gen::parse_valid_cidr_list(&raw)
                .iter()
                .any(|cidr| crate::store::ip_in_cidr(target_lower, cidr))
        } else {
            raw.lines()
                .any(|line| domain_matches_excluded_token(target_lower, line))
        };
        if matched {
            return ListContent::Matched;
        }
    }
    if readable && !unreadable {
        ListContent::NotMatched
    } else {
        ListContent::Unavailable
    }
}

fn default_community_subnet_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    for env_key in ["TMP_RULESET_FOLDER", "TACHYON_RULESETS_DIR"] {
        if let Ok(val) = std::env::var(env_key) {
            let t = val.trim();
            if !t.is_empty() {
                let p = std::path::PathBuf::from(t);
                if !dirs.contains(&p) {
                    dirs.push(p);
                }
            }
        }
    }
    let ppaths = crate::platform::paths();
    for candidate in [
        PathBuf::from("/tmp/tachyon-core/rulesets"),
        ppaths.rulesets_dir.clone(),
        ppaths.share_dir.join("rulesets"),
        PathBuf::from("/etc/tachyon/rulesets"),
        PathBuf::from("/usr/share/tachyon/rulesets"),
    ] {
        if !dirs.contains(&candidate) {
            dirs.push(candidate);
        }
    }
    dirs
}

#[cfg(test)]
fn match_condition_community_lists_in_dirs(
    cond: &crate::store::TrafficCondition,
    target_lower: &str,
    dirs: &[std::path::PathBuf],
) -> Option<String> {
    match match_condition_community_lists_in_dirs_lang(cond, target_lower, dirs, false)? {
        ConditionMatch::Matched(reason) => Some(reason),
        ConditionMatch::Undetermined(_) => None,
    }
}

fn match_condition_community_lists_in_dirs_lang(
    cond: &crate::store::TrafficCondition,
    target_lower: &str,
    dirs: &[std::path::PathBuf],
    en: bool,
) -> Option<ConditionMatch> {
    for list in &cond.community_lists {
        let ll = list.trim().to_ascii_lowercase();
        if !ll.is_empty()
            && (match_list_tag_against_domain(&ll, target_lower)
                || (cond.community_subnets
                    && check_community_ip_match_in_dirs(target_lower, &ll, dirs)))
        {
            return Some(ConditionMatch::Matched(if en {
                format!("Community list trs-{list} in condition \"{}\"", cond.name)
            } else {
                format!("Список сообщества trs-{list} в условии «{}»", cond.name)
            }));
        }
    }

    let mut unverified: Option<String> = None;
    for rset in cond
        .rule_set
        .iter()
        .chain(cond.rule_set_with_subnets.iter())
        .chain(cond.domain_ip_lists.iter())
    {
        let clean = rset.trim();
        if clean.is_empty() {
            continue;
        }
        if crate::config_gen::is_community_list_token(clean) {
            let ll = clean.to_ascii_lowercase();
            if match_list_tag_against_domain(&ll, target_lower)
                || check_community_ip_match_in_dirs(target_lower, &ll, dirs)
            {
                return Some(ConditionMatch::Matched(if en {
                    format!("Rule set {clean} in condition \"{}\"", cond.name)
                } else {
                    format!("Набор правил {clean} в условии «{}»", cond.name)
                }));
            }
        }
        // Сверяем содержимое списка (а не только имя), как это делает ядро.
        match check_rule_set_list_content(clean, target_lower, dirs) {
            ListContent::Matched => {
                return Some(ConditionMatch::Matched(if en {
                    format!(
                        "Rule set {clean} matched by list content in condition \"{}\"",
                        cond.name
                    )
                } else {
                    format!(
                        "Набор правил {clean} совпал по содержимому списка в условии «{}»",
                        cond.name
                    )
                }));
            }
            ListContent::NotMatched => {}
            ListContent::Unavailable => {
                if unverified.is_none() {
                    unverified = Some(clean.to_string());
                }
            }
        }
    }
    unverified.map(|name| {
        ConditionMatch::Undetermined(if en {
            format!("Content of list {name} is unavailable — result is undetermined")
        } else {
            format!("Содержимое списка {name} недоступно — результат неопределённый")
        })
    })
}

struct RouteMatchTarget<'a> {
    client_ip: &'a str,
    client_mac: Option<&'a str>,
    mac_table: &'a MacIpTable,
    target_lower: &'a str,
    port: u16,
    proto_lower: &'a str,
    en: bool,
}

fn condition_bool_expr_has_active_leaf(
    expr: &crate::store::ConditionBoolExpr,
    all_conditions: &[crate::store::TrafficCondition],
) -> bool {
    match expr {
        crate::store::ConditionBoolExpr::Cond(cid) => {
            all_conditions.iter().any(|c| c.id == *cid && c.enabled)
        }
        crate::store::ConditionBoolExpr::Not(inner) => {
            condition_bool_expr_has_active_leaf(inner, all_conditions)
        }
        crate::store::ConditionBoolExpr::And(items) => items
            .iter()
            .all(|it| condition_bool_expr_has_active_leaf(it, all_conditions)),
        crate::store::ConditionBoolExpr::Or(items) => items
            .iter()
            .any(|it| condition_bool_expr_has_active_leaf(it, all_conditions)),
    }
}

fn eval_section_condition_bool_expr(
    expr: &crate::store::ConditionBoolExpr,
    all_conditions: &[crate::store::TrafficCondition],
    ctx: &RouteMatchTarget<'_>,
    raw_expr: &str,
) -> Option<ConditionMatch> {
    match expr {
        crate::store::ConditionBoolExpr::Cond(cid) => {
            let cond = all_conditions.iter().find(|c| c.id == *cid && c.enabled)?;
            match_condition_against_target_with_table(cond, all_conditions, ctx)
        }
        crate::store::ConditionBoolExpr::Not(inner) => {
            if !condition_bool_expr_has_active_leaf(inner, all_conditions) {
                return None;
            }
            match eval_section_condition_bool_expr(inner, all_conditions, ctx, raw_expr) {
                Some(ConditionMatch::Matched(_)) => None,
                Some(ConditionMatch::Undetermined(reason)) => {
                    Some(ConditionMatch::Undetermined(reason))
                }
                None => Some(ConditionMatch::Matched(if ctx.en {
                    format!("NOT ({raw_expr})")
                } else {
                    format!("НЕ ({raw_expr})")
                })),
            }
        }
        crate::store::ConditionBoolExpr::And(items) => {
            let mut reasons = Vec::with_capacity(items.len());
            let mut undetermined: Option<String> = None;
            for item in items {
                if !condition_bool_expr_has_active_leaf(item, all_conditions) {
                    return None;
                }
                match eval_section_condition_bool_expr(item, all_conditions, ctx, raw_expr) {
                    Some(ConditionMatch::Matched(r)) => reasons.push(r),
                    Some(ConditionMatch::Undetermined(r)) => {
                        undetermined.get_or_insert(r);
                    }
                    None => return None,
                }
            }
            if let Some(reason) = undetermined {
                Some(ConditionMatch::Undetermined(reason))
            } else {
                Some(ConditionMatch::Matched(reasons.join(" AND ")))
            }
        }
        crate::store::ConditionBoolExpr::Or(items) => {
            let mut undetermined: Option<String> = None;
            for item in items {
                match eval_section_condition_bool_expr(item, all_conditions, ctx, raw_expr) {
                    Some(ConditionMatch::Matched(r)) => return Some(ConditionMatch::Matched(r)),
                    Some(ConditionMatch::Undetermined(r)) => {
                        undetermined.get_or_insert(r);
                    }
                    None => {}
                }
            }
            undetermined.map(ConditionMatch::Undetermined)
        }
    }
}

fn match_condition_against_target_with_table(
    cond: &crate::store::TrafficCondition,
    all_conditions: &[crate::store::TrafficCondition],
    ctx: &RouteMatchTarget<'_>,
) -> Option<ConditionMatch> {
    match cond.condition_type.as_str() {
        "all" if !cond.children.is_empty() => {
            let mut matched_reasons = Vec::new();
            let mut undetermined: Option<String> = None;
            for cid in &cond.children {
                let child = all_conditions.iter().find(|c| c.id == *cid && c.enabled)?;
                match match_condition_against_target_with_table(child, all_conditions, ctx)? {
                    ConditionMatch::Matched(reason) => matched_reasons.push(reason),
                    ConditionMatch::Undetermined(reason) => undetermined = Some(reason),
                }
            }
            // Пока хоть один вложенный список не прочитан, совпадение не подтверждено.
            if let Some(reason) = undetermined {
                return Some(ConditionMatch::Undetermined(reason));
            }
            return Some(ConditionMatch::Matched(matched_reasons.join(" AND ")));
        }
        "any" if !cond.children.is_empty() => {
            let mut undetermined: Option<String> = None;
            for cid in &cond.children {
                if let Some(child) = all_conditions.iter().find(|c| c.id == *cid && c.enabled) {
                    match match_condition_against_target_with_table(child, all_conditions, ctx) {
                        Some(ConditionMatch::Matched(reason)) => {
                            return Some(ConditionMatch::Matched(reason));
                        }
                        Some(ConditionMatch::Undetermined(reason)) => undetermined = Some(reason),
                        None => {}
                    }
                }
            }
            return undetermined.map(ConditionMatch::Undetermined);
        }
        "not" if !cond.children.is_empty() => {
            let cid = &cond.children[0];
            let child = all_conditions.iter().find(|c| c.id == *cid && c.enabled)?;
            return match match_condition_against_target_with_table(child, all_conditions, ctx) {
                Some(ConditionMatch::Matched(_)) => None,
                Some(ConditionMatch::Undetermined(reason)) => {
                    Some(ConditionMatch::Undetermined(reason))
                }
                None => Some(ConditionMatch::Matched(if ctx.en {
                    format!("Negation of condition \"{}\"", cond.name)
                } else {
                    format!("Отрицание условия «{}»", cond.name)
                })),
            };
        }
        _ => {}
    }

    if !cond.l4_proto.is_empty() && !cond.l4_proto.eq_ignore_ascii_case(ctx.proto_lower) {
        return None;
    }
    let eff = cond.effective_source_macs();
    let has_client_filter = !cond.client_ips.is_empty() || !eff.is_empty();
    if has_client_filter
        && !cond
            .client_ips
            .iter()
            .chain(eff.iter())
            .any(|entry| client_matches_entry(entry, ctx.client_ip, ctx.client_mac, ctx.mac_table))
    {
        return None;
    }
    if cond
        .exclude_client_ips
        .iter()
        .any(|entry| client_matches_entry(entry, ctx.client_ip, ctx.client_mac, ctx.mac_table))
    {
        return None;
    }
    if cond
        .exclude_domains
        .iter()
        .any(|d| domain_matches_excluded_token(ctx.target_lower, d))
    {
        return None;
    }

    if cond
        .domains
        .iter()
        .chain(cond.user_domains.iter())
        .any(|d| {
            let dl = d.trim().to_ascii_lowercase();
            !dl.is_empty()
                && (ctx.target_lower == dl || ctx.target_lower.ends_with(&format!(".{dl}")))
        })
    {
        return Some(ConditionMatch::Matched(if ctx.en {
            format!("Custom domain in condition \"{}\"", cond.name)
        } else {
            format!("Пользовательский домен в условии «{}»", cond.name)
        }));
    }

    if !cond.ports.is_empty() && port_list_matches_port(&cond.ports, ctx.port) {
        return Some(ConditionMatch::Matched(if ctx.en {
            format!("Port {} in condition \"{}\"", ctx.port, cond.name)
        } else {
            format!("Порт {} в условии «{}»", ctx.port, cond.name)
        }));
    }

    if !cond.user_subnets.is_empty()
        && cond.user_subnets.iter().any(|s| {
            let clean = s.trim();
            !clean.is_empty()
                && (clean.eq_ignore_ascii_case(ctx.target_lower)
                    || crate::store::ip_in_cidr(ctx.target_lower, clean))
        })
    {
        return Some(ConditionMatch::Matched(if ctx.en {
            format!("Subnet in condition \"{}\"", cond.name)
        } else {
            format!("Подсеть в условии «{}»", cond.name)
        }));
    }

    let comm_dirs = default_community_subnet_dirs();
    if let Some(m) =
        match_condition_community_lists_in_dirs_lang(cond, ctx.target_lower, &comm_dirs, ctx.en)
    {
        return Some(m);
    }

    for gs in &cond.geosite_codes {
        let gl = gs.trim().to_ascii_lowercase();
        if !gl.is_empty() && match_list_tag_against_domain(&gl, ctx.target_lower) {
            return Some(ConditionMatch::Matched(if ctx.en {
                format!("Geosite list geosite-{gs} in condition \"{}\"", cond.name)
            } else {
                format!("Набор geosite-{gs} в условии «{}»", cond.name)
            }));
        }
    }

    if has_client_filter
        && cond.domains.is_empty()
        && cond.user_domains.is_empty()
        && cond.ports.is_empty()
        && cond.user_subnets.is_empty()
        && cond.community_lists.is_empty()
        && cond.rule_set.is_empty()
        && cond.rule_set_with_subnets.is_empty()
        && cond.domain_ip_lists.is_empty()
        && cond.geosite_codes.is_empty()
    {
        return Some(ConditionMatch::Matched(if ctx.en {
            format!("Device/source in condition \"{}\"", cond.name)
        } else {
            format!("Устройство/источник в условии «{}»", cond.name)
        }));
    }
    None
}

/// Benchmark candidate DNS resolvers in parallel.
pub async fn run_dns_speed_test() -> Vec<DnsBenchmarkEntry> {
    let candidates = [
        ("77.88.8.8:53", "Yandex DNS (77.88.8.8)"),
        ("77.88.8.1:53", "Yandex Secondary (77.88.8.1)"),
        ("1.1.1.1:443", "Cloudflare DoH (1.1.1.1)"),
        ("1.0.0.1:443", "Cloudflare Secondary (1.0.0.1)"),
        ("8.8.8.8:443", "Google DoH (8.8.8.8)"),
        ("9.9.9.9:443", "Quad9 DoH (9.9.9.9)"),
        ("94.140.14.14:443", "AdGuard DoH (94.140.14.14)"),
    ];
    let mut handles = Vec::new();
    for (addr, label) in candidates {
        handles.push(tokio::spawn(async move {
            let start = Instant::now();
            let ok = tokio::time::timeout(
                Duration::from_millis(1500),
                crate::net_stack::connect_tcp_bypass_host(addr),
            )
            .await
            .is_ok_and(|r| r.is_ok());
            let latency_ms = if ok {
                start.elapsed().as_millis() as u32
            } else {
                9999
            };
            DnsBenchmarkEntry {
                server: crate::config_gen::extract_host_only(addr),
                protocol: label.to_string(),
                latency_ms,
                reachable: ok,
            }
        }));
    }
    let mut out = Vec::new();
    for h in handles {
        if let Ok(entry) = h.await {
            out.push(entry);
        }
    }
    out.sort_by_key(|e| e.latency_ms);
    out
}

fn build_tls_client_hello(sni: &str) -> Vec<u8> {
    use rand::RngCore;
    use x25519_dalek::{PublicKey, StaticSecret};

    let mut random = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut random);
    let mut session_id = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut session_id);
    let mut raw_secret = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut raw_secret);
    let secret = StaticSecret::from(raw_secret);
    let pub_key = PublicKey::from(&secret);
    let pub_bytes = pub_key.as_bytes();

    let sni_bytes = sni.as_bytes();
    let sni_ext_len = 5 + sni_bytes.len();
    let mut exts = Vec::with_capacity(224 + sni_bytes.len());
    // 0x0000: server_name
    exts.extend_from_slice(&[0x00, 0x00]);
    exts.extend_from_slice(&(sni_ext_len as u16).to_be_bytes());
    exts.extend_from_slice(&((3 + sni_bytes.len()) as u16).to_be_bytes());
    exts.push(0x00);
    exts.extend_from_slice(&(sni_bytes.len() as u16).to_be_bytes());
    exts.extend_from_slice(sni_bytes);
    // 0x000b: ec_point_formats (uncompressed) for TLS 1.2 compatibility
    exts.extend_from_slice(&[0x00, 0x0b, 0x00, 0x02, 0x01, 0x00]);
    // 0x000a: supported_groups (x25519, secp256r1, secp384r1)
    exts.extend_from_slice(&[
        0x00, 0x0a, 0x00, 0x08, 0x00, 0x06, 0x00, 0x1d, 0x00, 0x17, 0x00, 0x18,
    ]);
    // 0x0010: ALPN (h2, http/1.1)
    exts.extend_from_slice(&[
        0x00, 0x10, 0x00, 0x0e, 0x00, 0x0c, 0x02, b'h', b'2', 0x08, b'h', b't', b't', b'p', b'/',
        b'1', b'.', b'1',
    ]);
    // 0x0017: extended_master_secret + 0xff01: renegotiation_info for TLS 1.2 servers
    exts.extend_from_slice(&[0x00, 0x17, 0x00, 0x00]);
    exts.extend_from_slice(&[0xff, 0x01, 0x00, 0x01, 0x00]);
    // 0x000d: signature_algorithms (ECDSA + RSA-PSS + RSA-PKCS1)
    exts.extend_from_slice(&[
        0x00, 0x0d, 0x00, 0x12, 0x00, 0x10, 0x04, 0x03, 0x08, 0x04, 0x04, 0x01, 0x05, 0x03, 0x08,
        0x05, 0x05, 0x01, 0x08, 0x06, 0x06, 0x01,
    ]);
    // 0x002b: supported_versions (TLS 1.3 + TLS 1.2)
    exts.extend_from_slice(&[0x00, 0x2b, 0x00, 0x05, 0x04, 0x03, 0x04, 0x03, 0x03]);
    // 0x002d: psk_key_exchange_modes
    exts.extend_from_slice(&[0x00, 0x2d, 0x00, 0x02, 0x01, 0x01]);
    // 0x0033: key_share (x25519)
    exts.extend_from_slice(&[0x00, 0x33, 0x00, 0x26, 0x00, 0x24, 0x00, 0x1d, 0x00, 0x20]);
    exts.extend_from_slice(pub_bytes);

    let mut body = Vec::with_capacity(96 + exts.len());
    body.extend_from_slice(&[0x03, 0x03]);
    body.extend_from_slice(&random);
    body.push(32);
    body.extend_from_slice(&session_id);
    // TLS 1.3 + TLS 1.2 ECDHE/RSA AES-GCM / ChaCha20 cipher suites
    let ciphers: &[u8] = &[
        0x13, 0x01, 0x13, 0x02, 0x13, 0x03, 0xc0, 0x2b, 0xc0, 0x2f, 0xc0, 0x2c, 0xc0, 0x30, 0xcc,
        0xa9, 0xcc, 0xa8, 0xc0, 0x13, 0xc0, 0x14, 0x00, 0x9c, 0x00, 0x9d, 0x00, 0x2f, 0x00, 0x35,
    ];
    body.extend_from_slice(&(ciphers.len() as u16).to_be_bytes());
    body.extend_from_slice(ciphers);
    body.extend_from_slice(&[0x01, 0x00]); // legacy compression = null
    body.extend_from_slice(&(exts.len() as u16).to_be_bytes());
    body.extend_from_slice(&exts);

    let hs_len = body.len();
    let mut handshake = Vec::with_capacity(4 + hs_len);
    handshake.push(0x01); // ClientHello
    handshake.push(((hs_len >> 16) & 0xff) as u8);
    handshake.push(((hs_len >> 8) & 0xff) as u8);
    handshake.push((hs_len & 0xff) as u8);
    handshake.extend_from_slice(&body);

    let mut record = Vec::with_capacity(5 + handshake.len());
    record.extend_from_slice(&[0x16, 0x03, 0x01]);
    record.extend_from_slice(&(handshake.len() as u16).to_be_bytes());
    record.extend_from_slice(&handshake);
    record
}

/// Inspect a TLS record buffer for a ServerHello with `supported_versions == 0x0304` (TLS 1.3) or TLS 1.2.
/// Returns `(got_server_hello, is_tls13)`.
fn inspect_tls_server_hello(buf: &[u8]) -> (bool, bool) {
    if buf.len() < 44 || buf[0] != 0x16 || buf[5] != 0x02 {
        return (false, false);
    }
    let rec_len = u16::from_be_bytes([buf[3], buf[4]]) as usize;
    let end = (5 + rec_len).min(buf.len());
    let hs = &buf[5..end];
    if hs.len() < 39 {
        return (false, false);
    }
    let mut pos = 4 + 2 + 32; // hs header (4) + legacy_version (2) + random (32)
    if pos >= hs.len() {
        return (true, false);
    }
    let sid_len = hs[pos] as usize;
    pos += 1 + sid_len + 2 + 1; // sid + cipher_suite (2) + compression (1)
    if pos + 2 > hs.len() {
        return (true, false);
    }
    let exts_len = u16::from_be_bytes([hs[pos], hs[pos + 1]]) as usize;
    pos += 2;
    let exts_end = (pos + exts_len).min(hs.len());
    while pos + 4 <= exts_end {
        let ext_type = u16::from_be_bytes([hs[pos], hs[pos + 1]]);
        let ext_len = u16::from_be_bytes([hs[pos + 2], hs[pos + 3]]) as usize;
        pos += 4;
        if pos + ext_len > exts_end {
            break;
        }
        if ext_type == 0x002b && ext_len >= 2 && hs[pos] == 0x03 && hs[pos + 1] == 0x04 {
            return (true, true);
        }
        pos += ext_len;
    }
    (true, false)
}

async fn probe_tls_handshake(
    addr: &str,
    sni: &str,
    split_chunks: usize,
    inter_chunk_ms: u64,
) -> (bool, bool, u32) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let start = Instant::now();
    let Ok(Ok(mut stream)) =
        tokio::time::timeout(Duration::from_millis(1600), TcpStream::connect(addr)).await
    else {
        return (false, false, 9999);
    };
    let _ = stream.set_nodelay(true);
    let hello = build_tls_client_hello(sni);
    if split_chunks <= 1 || hello.len() <= 16 {
        if stream.write_all(&hello).await.is_err() || stream.flush().await.is_err() {
            return (false, false, 9999);
        }
    } else {
        // Send TLS ClientHello across multiple TCP writes to exercise record/SNI segmentation
        let rec_hdr = &hello[..5];
        let payload = &hello[5..];
        let step = (payload.len() / split_chunks).max(1);
        let mut offset = 0usize;
        let mut first = true;
        while offset < payload.len() {
            let end = (offset + step).min(payload.len());
            if first {
                if stream.write_all(rec_hdr).await.is_err() {
                    return (false, false, 9999);
                }
                first = false;
            }
            if stream.write_all(&payload[offset..end]).await.is_err()
                || stream.flush().await.is_err()
            {
                return (false, false, 9999);
            }
            offset = end;
            if inter_chunk_ms > 0 && offset < payload.len() {
                tokio::time::sleep(Duration::from_millis(inter_chunk_ms)).await;
            }
        }
    }

    let mut resp = [0u8; 512];
    let n = match tokio::time::timeout(Duration::from_millis(1600), stream.read(&mut resp)).await {
        Ok(Ok(n)) if n > 0 => n,
        _ => return (false, false, 9999),
    };
    let ms = start.elapsed().as_millis().max(1) as u32;
    let (got_sh, is_tls13) = inspect_tls_server_hello(&resp[..n]);
    (got_sh, is_tls13, ms)
}

/// Benchmark native `tachyon-core` transport desync presets in parallel (`Desync Fuzzer`).
pub async fn run_desync_fuzzer(target_host: &str) -> Vec<FuzzerStrategyResult> {
    // (preset, label, tcp_split_chunks, inter_chunk_ms, probe_udp_quic)
    let presets = [
        (
            "adaptive",
            "Adaptive Desync 2.0 (Auto-Tune)",
            1usize,
            0u64,
            false,
        ),
        (
            "tls_split",
            "TLS Record Split + SNI Fragment (pos=sni)",
            2,
            2,
            false,
        ),
        ("multisplit", "TCP Multi-Split (pos=1,midsld)", 4, 2, false),
        ("disorder", "TCP Reverse Disorder + Autottl", 3, 5, false),
        ("fake_split", "Cloned ClientHello Split", 5, 1, false),
        ("quic_fake", "QUIC Initial Probe + UDP Framing", 1, 0, true),
    ];
    let host = if target_host.trim().is_empty() {
        "www.youtube.com".to_string()
    } else {
        target_host.trim().to_string()
    };

    let mut handles = Vec::new();
    for (preset, label, chunks, delay_ms, udp_probe) in presets {
        let h = host.clone();
        handles.push(tokio::spawn(async move {
            let sni = h.split(':').next().unwrap_or(&h).to_string();
            let addr = if h.contains(':') {
                h.clone()
            } else {
                format!("{h}:443")
            };
            let (ok, latency_ms) = if udp_probe {
                let start = Instant::now();
                let udp_ok = if let Ok(sock) = tokio::net::UdpSocket::bind("0.0.0.0:0").await {
                    if sock.connect(&addr).await.is_ok() {
                        // RFC 9000 QUIC v1 Initial-like padding probe (1200 bytes)
                        let mut pkt = [0u8; 1200];
                        pkt[0] = 0xc3;
                        pkt[1..5].copy_from_slice(&[0x00, 0x00, 0x00, 0x01]);
                        let _ = sock.send(&pkt).await;
                        let mut rbuf = [0u8; 256];
                        tokio::time::timeout(Duration::from_millis(1200), sock.recv(&mut rbuf))
                            .await
                            .is_ok_and(|r| r.is_ok_and(|n| n > 0))
                    } else {
                        false
                    }
                } else {
                    false
                };
                if udp_ok {
                    (true, start.elapsed().as_millis().max(1) as u32)
                } else {
                    (false, 0)
                }
            } else {
                let (got_sh, _, ms) = probe_tls_handshake(&addr, &sni, chunks, delay_ms).await;
                (got_sh, if got_sh { ms } else { 0 })
            };
            FuzzerStrategyResult {
                preset: preset.to_string(),
                label: label.to_string(),
                success: ok,
                latency_ms,
            }
        }));
    }

    let mut out = Vec::new();
    for h in handles {
        if let Ok(r) = h.await {
            out.push(r);
        }
    }
    out
}

/// Parallel SNI Scanner for VLESS Reality & Adaptive Desync (`POST /api/diagnostics/sni-scan`).
/// Uses `tachyon-core probe-tls --format json` when the core binary is present, with pure-Rust TLS handshake fallback.
pub async fn scan_sni_domains_with_core(
    core: Option<&crate::core_mgr::CoreManager>,
    custom: Vec<String>,
) -> Vec<SniScanEntry> {
    let default_domains = [
        "www.microsoft.com",
        "dl.google.com",
        "aws.amazon.com",
        "www.apple.com",
        "cdn.jsdelivr.net",
        "st.ozone.ru",
        "ya.ru",
        "habr.com",
        "www.cloudflare.com",
        "addons.mozilla.org",
    ];
    let targets: Vec<String> = if custom.is_empty() {
        default_domains.iter().map(|s| s.to_string()).collect()
    } else {
        custom
    };
    let core_bin = match core {
        Some(c) => {
            let p = c.resolve_bin_path().await;
            (!p.is_empty() && std::path::Path::new(&p).exists()).then_some(p)
        }
        None => None,
    };

    let mut handles = Vec::new();
    for dom in targets.into_iter().take(24) {
        let bin_opt = core_bin.clone();
        handles.push(tokio::spawn(async move {
            let clean = dom
                .trim()
                .trim_start_matches("https://")
                .trim_start_matches("http://")
                .split('/')
                .next()
                .unwrap_or(&dom)
                .to_string();
            if let Some(bin) = bin_opt {
                let args = crate::core_mgr::CoreManager::build_probe_tls_args(
                    &clean,
                    None,
                    Some(&clean),
                    Some(443),
                    Some("chrome"),
                    Some("/"),
                    None,
                    Some(2500),
                );
                let mut cmd = tokio::process::Command::new(&bin);
                cmd.args(&args).kill_on_drop(true);
                if let Ok(Ok(out)) =
                    tokio::time::timeout(Duration::from_secs(4), cmd.output()).await
                    && let Ok(rep) = serde_json::from_slice::<Value>(&out.stdout)
                {
                    let ok = rep.get("ok").and_then(Value::as_bool).unwrap_or(false);
                    let total_ms =
                        rep.get("total_ms").and_then(Value::as_u64).unwrap_or(9999) as u32;
                    let tls13 = rep
                        .get("tls_version")
                        .and_then(Value::as_str)
                        .is_some_and(|v| v.contains("1.3"));
                    return SniScanEntry {
                        domain: clean,
                        reachable: ok,
                        latency_ms: if ok { total_ms.max(1) } else { 9999 },
                        tls13,
                        recommended: ok && tls13 && total_ms < 180,
                    };
                }
            }
            let addr = format!("{clean}:443");
            let (got_sh, tls13, ms) = probe_tls_handshake(&addr, &clean, 1, 0).await;
            SniScanEntry {
                domain: clean,
                reachable: got_sh,
                latency_ms: if got_sh { ms } else { 9999 },
                tls13,
                recommended: got_sh && tls13 && ms < 180,
            }
        }));
    }

    let mut out = Vec::new();
    for h in handles {
        if let Ok(entry) = h.await {
            out.push(entry);
        }
    }
    out.sort_by_key(|e| e.latency_ms);
    out
}

/// Probe a TLS/HTTP donor or proxy node via `tachyon-core probe-tls --format json` (pure-Rust fallback if binary unavailable).
#[allow(clippy::too_many_arguments)]
pub async fn run_probe_tls_with_core(
    core: &crate::core_mgr::CoreManager,
    target: &str,
    ip: Option<&str>,
    sni: Option<&str>,
    port: Option<u16>,
    fingerprint: Option<&str>,
    http_get: Option<&str>,
    routing_mark: Option<&str>,
    timeout_ms: Option<u64>,
) -> Value {
    match core
        .probe_tls_cli_json(
            target,
            ip,
            sni,
            port,
            fingerprint,
            http_get,
            routing_mark,
            timeout_ms,
        )
        .await
    {
        Ok(mut val) => {
            if let Some(obj) = val.as_object_mut() {
                obj.entry("engine".to_string())
                    .or_insert_with(|| json!("tachyon-core"));
            }
            val
        }
        Err(_) => {
            let eff_port = port.unwrap_or(443);
            let host_only = target.split(':').next().unwrap_or(target).trim();
            let connect_host = ip
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(host_only);
            let eff_sni = sni
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(host_only);
            let addr = if target.contains(':') && ip.is_none() {
                target.trim().to_string()
            } else {
                format!("{connect_host}:{eff_port}")
            };
            let (ok, tls13, ms) = probe_tls_handshake(&addr, eff_sni, 1, 0).await;
            json!({
                "ok": ok,
                "engine": "fallback",
                "target": target.trim(),
                "connect_host": connect_host,
                "port": eff_port,
                "sni": eff_sni,
                "fingerprint": fingerprint.unwrap_or("chrome"),
                "tcp_ms": if ok { ms / 2 } else { 0 },
                "tls_ms": if ok { ms } else { 0 },
                "total_ms": if ok { ms } else { 0 },
                "tls_version": if tls13 { Some("TLSv1.3") } else if ok { Some("TLSv1.2") } else { None::<&str> },
                "alpn": None::<&str>,
                "http_status": None::<u16>,
                "bytes_read": 0,
                "error": if ok { None::<&str> } else { Some("TLS handshake failed") },
            })
        }
    }
}

/// Parallel Service Availability & Unlock Probe (`POST /api/diagnostics/unlock-probe`),
/// testing connectivity through local `service-mixed-in` when active (falling back to TLS probe if stopped).
pub async fn run_unlock_probe() -> Vec<UnlockProbeEntry> {
    let services = [
        ("YouTube", "Media", "www.youtube.com:443"),
        (
            "Google Video CDN",
            "Media",
            "rr1---sn-gvnuxaxjvh-n8me.googlevideo.com:443",
        ),
        ("Discord", "VoIP & Chat", "discord.com:443"),
        ("Telegram Web", "VoIP & Chat", "web.telegram.org:443"),
        ("OpenAI / ChatGPT", "AI", "chatgpt.com:443"),
        ("Claude / Anthropic", "AI", "claude.ai:443"),
        ("Qwen", "AI", "chat.qwen.ai:443"),
        ("Kimi", "AI", "kimi.com:443"),
        ("Kick", "Media", "kick.com:443"),
        ("GitHub", "Dev", "github.com:443"),
        ("Docker Hub", "Dev", "hub.docker.com:443"),
        ("Vercel", "Dev", "vercel.com:443"),
        ("Cloudflare", "CDN", "www.cloudflare.com:443"),
        ("Steam", "Gaming", "store.steampowered.com:443"),
    ];
    let mixed_port = read_service_mixed_in_port();
    let proxy_listening = tokio::time::timeout(
        Duration::from_millis(300),
        TcpStream::connect(("127.0.0.1", mixed_port)),
    )
    .await
    .is_ok_and(|r| r.is_ok());
    let proxy_url = format!("http://127.0.0.1:{mixed_port}");

    let curl_bin = resolve_curl_bin().await;
    let mut handles = Vec::new();
    for (service, category, addr) in services {
        let px = proxy_url.clone();
        let cbin = curl_bin.clone();
        handles.push(tokio::spawn(async move {
            let host = crate::config_gen::extract_host_only(addr);
            let (ok, latency_ms) = if proxy_listening {
                let start = Instant::now();
                let mut cmd = Command::new(&cbin);
                cmd.kill_on_drop(true).args([
                    "-sS",
                    "-o",
                    "/dev/null",
                    "-w",
                    "%{http_code}",
                    "--connect-timeout",
                    "3",
                    "--max-time",
                    "5",
                    "-x",
                    &px,
                    &format!("https://{host}/"),
                ]);
                let curl_ok = tokio::time::timeout(Duration::from_secs(6), cmd.output())
                    .await
                    .ok()
                    .and_then(|r| r.ok())
                    .is_some_and(|out| {
                        out.status.success()
                            && String::from_utf8_lossy(&out.stdout)
                                .trim()
                                .parse::<u16>()
                                .is_ok_and(|code| (200..500).contains(&code))
                    });
                if curl_ok {
                    (true, start.elapsed().as_millis().max(1) as u32)
                } else {
                    (false, 0)
                }
            } else {
                let (got_sh, _, ms) = probe_tls_handshake(addr, &host, 1, 0).await;
                (got_sh, if got_sh { ms } else { 0 })
            };
            UnlockProbeEntry {
                service: service.to_string(),
                category: category.to_string(),
                host,
                reachable: ok,
                latency_ms,
            }
        }));
    }
    let mut out = Vec::new();
    for h in handles {
        if let Ok(e) = h.await {
            out.push(e);
        }
    }
    out
}

struct RouteTraceInput<'a> {
    d: &'a RouterStoreData,
    client_ip: &'a str,
    domain: &'a str,
    target_or_ip: &'a str,
    port: u16,
    protocol: &'a str,
    nft_active: bool,
    wan6_available: bool,
    mac_table: &'a MacIpTable,
}

/// Build the unified 7-stage routing explanation JSON used by CLI, RPC (`trace_rules`/`route_explain`), and HTTP API.
#[cfg(any(feature = "tg-bot", test))]
pub fn build_route_trace_json(
    d: &RouterStoreData,
    client_ip: &str,
    domain: &str,
    target_or_ip: &str,
    port: u16,
    protocol: &str,
    nft_active: bool,
) -> Value {
    let mac_table = load_system_mac_ip_table();
    let (_lan_v6, wan_v6, _) = crate::sys_info::detect_router_ipv6_ips();
    build_route_trace_json_with_mac_table(&RouteTraceInput {
        d,
        client_ip,
        domain,
        target_or_ip,
        port,
        protocol,
        nft_active,
        wan6_available: !wan_v6.is_empty(),
        mac_table: &mac_table,
    })
}

/// Async variant of [`build_route_trace_json`] using non-blocking Tokio file reads.
pub async fn build_route_trace_json_async(
    d: &RouterStoreData,
    client_ip: &str,
    domain: &str,
    target_or_ip: &str,
    port: u16,
    protocol: &str,
    nft_active: bool,
) -> Value {
    let (mac_table, v6_res) = tokio::join!(
        load_system_mac_ip_table_async(),
        tokio::task::spawn_blocking(crate::sys_info::detect_router_ipv6_ips),
    );
    let (_lan_v6, wan_v6, _) = v6_res.unwrap_or_default();
    build_route_trace_json_with_mac_table(&RouteTraceInput {
        d,
        client_ip,
        domain,
        target_or_ip,
        port,
        protocol,
        nft_active,
        wan6_available: !wan_v6.is_empty(),
        mac_table: &mac_table,
    })
}

fn build_route_trace_json_with_mac_table(input: &RouteTraceInput<'_>) -> Value {
    let RouteTraceInput {
        d,
        client_ip,
        domain,
        target_or_ip,
        port,
        protocol,
        nft_active,
        wan6_available,
        mac_table,
    } = *input;
    let raw_target = if !domain.trim().is_empty() {
        domain.trim()
    } else if !target_or_ip.trim().is_empty() {
        target_or_ip.trim()
    } else {
        "example.com"
    };
    let (norm_target, eff_port) = normalize_route_target(raw_target, port);
    let effective_target = if norm_target.is_empty() {
        raw_target
    } else {
        norm_target.as_str()
    };
    let client_mac = mac_table.resolve_client_mac(client_ip);
    let tr = explain_route_with_mac_table(
        d,
        client_ip,
        effective_target,
        eff_port,
        protocol,
        mac_table,
    );
    let ipv6_state = crate::store::resolve_effective_ipv6_state(&d.settings, wan6_available);
    let runtime_dns_strategy = crate::store::effective_dns_strategy(&d.settings, ipv6_state);
    let is_local =
        tr.connection_type.eq_ignore_ascii_case("local") || tr.matched_section_id == "local_lan";
    let is_excluded_client = tr.matched_section_id == "excluded_client";
    let is_direct = tr.selected_outbound.eq_ignore_ascii_case("direct") || is_local;
    let is_block = tr.selected_outbound.eq_ignore_ascii_case("block")
        || tr.connection_type.eq_ignore_ascii_case("block");
    let is_desync = tr.connection_type.eq_ignore_ascii_case("desync") && !is_direct && !is_block;
    // Исход неопределён: содержимое какого-то списка прочитать не удалось.
    let is_undetermined = tr.matched_condition_id == "unknown";
    let verdict = if is_undetermined {
        "unknown"
    } else if is_local {
        "local"
    } else if is_block {
        "block"
    } else if is_desync {
        "desync"
    } else if is_direct {
        "direct"
    } else {
        "proxied"
    };
    let action_str = if is_undetermined {
        "unknown"
    } else if is_block {
        "block"
    } else if is_direct {
        "direct"
    } else {
        "proxy"
    };

    let matched_sec = d.sections.iter().find(|s| s.id == tr.matched_section_id);
    let sec_src = matched_sec
        .and_then(|s| s.outbound_source_refs.first())
        .and_then(|ref_id| d.outbound_sources.iter().find(|o| &o.id == ref_id));
    let fallback_src = sec_src.or_else(|| d.outbound_sources.first());
    let srv_addr = if is_desync {
        effective_target
    } else if is_direct || is_block {
        ""
    } else {
        fallback_src
            .map(|s| s.server.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("127.0.0.1")
    };
    let srv_port = if is_desync {
        tr.port
    } else if is_direct || is_block {
        0
    } else {
        fallback_src.map(|s| s.server_port).unwrap_or(443)
    };
    let srv_proto = if is_desync {
        "desync"
    } else if is_local {
        "local"
    } else if is_direct {
        "direct"
    } else if is_block {
        "block"
    } else {
        fallback_src
            .map(|s| s.source_type.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(&tr.connection_type)
    };

    let fw_kind = crate::platform::firewall_kind();
    let is_iptables = fw_kind == crate::platform::FirewallKind::Iptables;
    let proxy_mode = d.settings.proxy_mode.as_str();
    let is_tproxy = proxy_mode == "tproxy";
    let is_ebpf = proxy_mode == "ebpf";
    let is_tun = proxy_mode == "tun";
    let is_socks = proxy_mode == "socks";
    let intercepted = !is_socks && nft_active && !is_direct && !is_local && !is_excluded_client;
    let nft_action = if is_socks {
        "socks"
    } else if !nft_active {
        if is_iptables {
            "iptables_inactive"
        } else if is_ebpf {
            "ebpf_policy_route_inactive"
        } else {
            "nft_inactive"
        }
    } else if is_local || is_excluded_client {
        "return"
    } else if is_direct {
        "accept"
    } else if is_block {
        "reject"
    } else if is_tun {
        "tun"
    } else if is_ebpf {
        "ebpf"
    } else {
        "tproxy"
    };
    let en = is_en_lang(&d.settings.lang);
    let fw_stage_name = if is_iptables {
        if en {
            "iptables Interception"
        } else {
            "Перехват iptables"
        }
    } else if is_ebpf {
        if en {
            "eBPF TC Interception"
        } else {
            "Перехват eBPF TC"
        }
    } else if en {
        "nftables Interception"
    } else {
        "Перехват nftables"
    };
    let fw_table_name = if is_iptables {
        if is_tun {
            "iptables (filter/nat)"
        } else {
            "iptables (mangle/nat)"
        }
    } else if is_ebpf {
        "eBPF TC (bpf_sk_assign)"
    } else {
        "inet TachyonTable"
    };
    let fw_chain_name = if is_iptables {
        if is_tun {
            "TACHYON_FORWARD"
        } else {
            "TACHYON_PREROUTING"
        }
    } else if is_ebpf {
        "tc-ingress"
    } else if is_tun {
        "forward"
    } else {
        "prerouting"
    };
    let nft_details = if is_socks {
        if en {
            "SOCKS/Mixed mode active; packet interception table is not used"
        } else {
            "Активен режим SOCKS/Mixed; перехват фаерволом не используется"
        }
    } else if !nft_active {
        if is_iptables {
            if en {
                "iptables chains TACHYON_* are not loaded (traffic goes directly via WAN)"
            } else {
                "Цепочки iptables TACHYON_* не загружены (трафик идёт напрямую через WAN)"
            }
        } else if en {
            "Table inet TachyonTable is not loaded in kernel (traffic goes directly via WAN)"
        } else {
            "Таблица inet TachyonTable не загружена в ядро (трафик идёт напрямую через WAN)"
        }
    } else if is_local {
        if en {
            "Local/private IP matched local network bypass"
        } else {
            "Локальный/частный IP прошёл напрямую мимо перехвата"
        }
    } else if is_excluded_client {
        if en {
            "Client is in excluded_ips; packet bypassed interception"
        } else {
            "Клиент в excluded_ips; пакет пропущен в обход перехвата"
        }
    } else if is_direct {
        if en {
            "Direct/bypass section; packet bypassed proxy interception"
        } else {
            "Секция direct/bypass; пакет направлен напрямую"
        }
    } else if is_tun {
        if en {
            "Packet routed into TUN interface of tachyon-core"
        } else {
            "Пакет направлен в TUN-интерфейс tachyon-core"
        }
    } else if en {
        "Packet redirected to tproxy :1602 with fwmark 0x20000000"
    } else {
        "Пакет направлен в tproxy :1602 с меткой 0x20000000"
    };

    let is_ip_target = tr.target.parse::<std::net::IpAddr>().is_ok();
    let is_private_target = is_private_or_local_target_ip(&tr.target, &d.settings);
    let inbound_tag = if is_socks {
        "mixed-in"
    } else if is_tun {
        "tun-in"
    } else {
        "tproxy-in"
    };
    let fakeip_range_trace = if d.settings.fakeip_inet4_range.trim().is_empty() {
        "198.18.0.0/15"
    } else {
        d.settings.fakeip_inet4_range.trim()
    };
    let dns_stage_fakeip = d.settings.fakeip_enabled
        && !is_direct
        && !is_local
        && !is_excluded_client
        && !is_ip_target;
    let dns_stage_mode = if is_local {
        "local"
    } else if is_direct || is_excluded_client {
        "realip"
    } else if d.settings.fakeip_enabled {
        "fakeip"
    } else {
        "realip"
    };
    let (dns_upstream_label, sim_dns_resolution) = resolve_configured_dns_upstream(
        d,
        matched_sec,
        is_direct,
        is_local,
        is_excluded_client,
        is_ip_target,
        dns_stage_fakeip,
    );
    let dns_resolver_label =
        if crate::platform::is_entware() && d.settings.entware_dns_mode != "override" {
            format!(
                "{} (0.0.0.0:{})",
                dns_upstream_label, d.settings.entware_dns_port
            )
        } else {
            dns_upstream_label.clone()
        };
    let dns_stage_details = if is_local {
        if en {
            "Local destination does not require remote DNS resolution".to_string()
        } else {
            "Локальное назначение не требует удалённого DNS-резолва".to_string()
        }
    } else if dns_stage_fakeip {
        if en {
            format!("Domain matched through FakeIP table ({fakeip_range_trace})")
        } else {
            format!("Домен сопоставлен через таблицу FakeIP ({fakeip_range_trace})")
        }
    } else if d.settings.fakeip_enabled && (is_direct || is_excluded_client) {
        if en {
            "Bypass/direct route uses real IP resolution (BypassRealIp)".to_string()
        } else {
            "Прямой маршрут использует реальный IP без подмены FakeIP (BypassRealIp)".to_string()
        }
    } else if en {
        "Real IP name resolution without FakeIP substitution".to_string()
    } else {
        "Используется реальное разрешение имён без подмены FakeIP".to_string()
    };

    let pbr_table = if is_socks || is_local || is_excluded_client {
        "main".to_string()
    } else if is_tun {
        format!("tun ({})", d.settings.tun_interface)
    } else {
        crate::net_stack::TPROXY_ROUTE_TABLE.to_string()
    };
    let pbr_ip_rule = if is_socks || is_local || is_excluded_client {
        "main (direct)".to_string()
    } else if is_tun {
        format!("dev {}", d.settings.tun_interface)
    } else {
        format!(
            "fwmark {} table {}",
            crate::net_stack::TPROXY_FWMARK,
            crate::net_stack::TPROXY_ROUTE_TABLE
        )
    };
    let pbr_route = if is_socks || is_local || is_excluded_client {
        "default via WAN".to_string()
    } else if is_tun {
        format!("default dev {}", d.settings.tun_interface)
    } else {
        "local 0.0.0.0/0 dev lo".to_string()
    };
    let pbr_details = if is_socks || is_local || is_excluded_client {
        if en {
            "Standard main routing table (no TProxy policy routing)"
        } else {
            "Используется основная таблица маршрутизации (без TProxy PBR)"
        }
    } else if is_tun {
        if en {
            "Traffic forwarded into TUN virtual interface"
        } else {
            "Трафик направляется в виртуальный интерфейс TUN"
        }
    } else if nft_active {
        if en {
            "Routing table 100 delivers the packet to Tachyon Core socket (:1602)"
        } else {
            "Таблица маршрутизации 100 доставляет пакет в сокет Tachyon Core (:1602)"
        }
    } else if en {
        "PBR policy inactive — firewall rules are not loaded"
    } else {
        "Политика PBR неактивна — правила фаервола не загружены"
    };

    let group_type = if is_local {
        "local"
    } else if is_direct {
        "direct"
    } else if is_block {
        "block"
    } else {
        "selector"
    };

    let runtime_outbound_tag = if tr.matched_section_id.trim().is_empty() {
        String::new()
    } else {
        crate::config_gen::resolve_section_outbound_tags(d)
            .get(&tr.matched_section_id)
            .cloned()
            .unwrap_or_default()
    };

    json!({
        "success": true,
        "verdict": verdict,
        "action": action_str,
        "engine": "tachyon-core",
        "target": tr.target,
        "client": client_ip,
        "client_ip": tr.client_ip,
        "domain": domain,
        "dest_ip": if target_or_ip != domain { target_or_ip } else { "" },
        "source_ip": client_ip,
        "protocol": tr.protocol,
        "proto": tr.protocol,
        "port": tr.port,
        "rule_matched": tr.matched_condition_id,
        "matched_rule": {
            "type": "condition",
            "value": tr.matched_condition_id,
            "section": tr.matched_section,
            "action": action_str
        },
        "section": tr.matched_section,
        "matched_section_id": tr.matched_section_id,
        "matched_section_label": tr.matched_section_label,
        "matched_section": tr.matched_section,
        "matched_condition_id": tr.matched_condition_id,
        "matched_reason": tr.matched_reason,
        "outbound": tr.selected_outbound,
        "outbound_label": tr.selected_outbound,
        "resolved_outbound": tr.resolved_outbound,
        "selected_outbound": tr.selected_outbound,
        "runtime_outbound_tag": runtime_outbound_tag,
        "dns_strategy": tr.dns_strategy,
        "runtime_dns_strategy": runtime_dns_strategy,
        "dns_upstream": dns_upstream_label,
        "dns_resolution": sim_dns_resolution,
        "fake_ip": Value::Null,
        "resolved_ip": Value::Null,
        "trace_kind": "simulation",
        "simulation_fields": [
            "verdict",
            "action",
            "section",
            "outbound",
            "selected_outbound",
            "dns_strategy",
            "dns_upstream",
            "dns_resolution",
            "fakeip_active"
        ],
        "live_only_fields": [
            "fake_ip",
            "resolved_ip",
            "remote_proxy_resolved_ip"
        ],
        "ipv6_effective_state": ipv6_state.as_str(),
        "connection_type": tr.connection_type,
        "reason": tr.matched_reason,
        "query": {
            "client": client_ip,
            "client_mac": client_mac,
            "target": tr.target,
            "target_type": if is_ip_target { "ip" } else { "domain" },
            "port": tr.port,
            "proto": tr.protocol
        },
        "stages": {
            "1_client_classification": {
                "stage": 1,
                "name": if en { "Client Classification" } else { "Классификация клиента" },
                "client": client_ip,
                "ip": client_ip,
                "mac": client_mac,
                "client_type": "lan",
                "is_excluded": is_excluded_client,
                "details": if is_excluded_client {
                    if en {
                        format!("LAN client {client_ip} is excluded globally (direct)")
                    } else {
                        format!("Клиент {client_ip} находится в глобальных исключениях (direct)")
                    }
                } else if en {
                    format!("LAN client {client_ip} is included in routing")
                } else {
                    format!("Клиент локальной сети {client_ip} включен в обработку")
                }
            },
            "2_target_classification": {
                "stage": 2,
                "name": if en { "Target Classification" } else { "Классификация назначения" },
                "target": tr.target,
                "target_type": if is_ip_target { "ip" } else { "domain" },
                "port": tr.port,
                "proto": tr.protocol,
                "is_private_ip": is_private_target,
                "is_fakeip": dns_stage_fakeip,
                "details": if en {
                    format!("Target {}:{} ({})", tr.target, tr.port, tr.protocol.to_uppercase())
                } else {
                    format!("Назначение {}:{} ({})", tr.target, tr.port, tr.protocol.to_uppercase())
                }
            },
            "3_section_matching": {
                "stage": 3,
                "name": if en { "Section Rules Matching" } else { "Сопоставление правил секции" },
                "matched_section": tr.matched_section,
                "section_label": tr.matched_section,
                "action": action_str,
                "rule_type": "condition",
                "rule_value": tr.matched_condition_id,
                "details": tr.matched_reason
            },
            "4_dns_decision": {
                "stage": 4,
                "name": if en { "DNS / FakeIP Decision" } else { "Решение DNS / FakeIP" },
                "mode": dns_stage_mode,
                "resolver": dns_resolver_label,
                "dns_upstream": dns_upstream_label,
                "dns_resolution": sim_dns_resolution,
                "fake_ip": Value::Null,
                "resolved_ip": Value::Null,
                "fakeip_active": dns_stage_fakeip,
                "ipv6_effective_state": ipv6_state.as_str(),
                "runtime_dns_strategy": runtime_dns_strategy,
                "details": dns_stage_details
            },
            "5_nftables_interception": {
                "stage": 5,
                "name": fw_stage_name,
                "table": fw_table_name,
                "chain": fw_chain_name,
                "hook": "prerouting",
                "intercepted": intercepted,
                "fwmark": crate::net_stack::TPROXY_FWMARK,
                "action": nft_action,
                "details": nft_details
            },
            "6_policy_routing": {
                "stage": 6,
                "name": if en { "Policy Routing (PBR)" } else { "Политика маршрутизации (PBR)" },
                "table": pbr_table,
                "ip_rule": pbr_ip_rule,
                "route": pbr_route,
                "details": pbr_details
            },
            "7_engine_outbound": {
                "stage": 7,
                "name": if en { "Core Outbound Node" } else { "Исходящий узел ядра" },
                "engine": "tachyon-core",
                "engaged": nft_active || !is_tproxy,
                "inbound_tag": inbound_tag,
                "group_tag": tr.matched_section,
                "group_type": group_type,
                "outbound_tag": tr.selected_outbound,
                "selected_node": tr.selected_outbound,
                "node_type": srv_proto,
                "server_address": srv_addr,
                "server_port": srv_port,
                "transport": tr.protocol,
                "details": if en {
                    format!("Traffic routed via {} ({})", tr.selected_outbound, srv_proto.to_uppercase())
                } else {
                    format!("Трафик отправлен через узел {} ({})", tr.selected_outbound, srv_proto.to_uppercase())
                }
            }
        },
        "explanation": {
            "ru": format!(
                "Трафик от {client_ip} к {}:{} ({}) попал в секцию '{}' ({}) и направлен через '{}'.",
                tr.target, tr.port, tr.protocol.to_uppercase(), tr.matched_section, tr.matched_reason, tr.selected_outbound
            ),
            "en": format!(
                "Traffic from {client_ip} to {}:{} ({}) matched section '{}' ({}) and routed via '{}'.",
                tr.target, tr.port, tr.protocol.to_uppercase(), tr.matched_section, tr.matched_reason, tr.selected_outbound
            )
        },
        "trace_steps": tr.trace_steps,
        "steps": [
            { "stage": "ingress", "detail": format!("{} {}:{}", tr.protocol.to_uppercase(), tr.target, tr.port), "matched": true },
            { "stage": "rule", "detail": tr.matched_condition_id, "matched": true },
            { "stage": "outbound", "detail": tr.selected_outbound, "matched": true }
        ]
    })
}

fn extract_engine_evidence_text(val: Option<&Value>) -> Option<String> {
    let val = val?;
    match val {
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        }
        Value::Array(items) => {
            let parts: Vec<String> = items
                .iter()
                .filter_map(|item| extract_engine_evidence_text(Some(item)))
                .collect();
            if parts.is_empty() {
                None
            } else {
                Some(parts.join(", "))
            }
        }
        Value::Object(map) if !map.is_empty() => serde_json::to_string(val).ok(),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn resolve_configured_dns_upstream(
    d: &RouterStoreData,
    matched_sec: Option<&crate::store::RoutingSection>,
    is_direct: bool,
    is_local: bool,
    is_excluded_client: bool,
    is_ip_target: bool,
    dns_stage_fakeip: bool,
) -> (String, String) {
    let (dns_type_raw, servers): (&str, &[String]) = if let Some(sec) = matched_sec {
        if sec.routed_dns_enabled && !sec.routed_dns_use_global {
            let t = if sec.routed_dns_type.trim().is_empty() {
                d.settings.dns_type.as_str()
            } else {
                sec.routed_dns_type.as_str()
            };
            let s = if sec.routed_dns_servers.is_empty() {
                d.settings.dns_servers.as_slice()
            } else {
                sec.routed_dns_servers.as_slice()
            };
            (t, s)
        } else {
            let t = if sec.dns_type.trim().is_empty() {
                d.settings.dns_type.as_str()
            } else {
                sec.dns_type.as_str()
            };
            let s = if sec.dns_servers.is_empty() {
                d.settings.dns_servers.as_slice()
            } else {
                sec.dns_servers.as_slice()
            };
            (t, s)
        }
    } else {
        (
            d.settings.dns_type.as_str(),
            d.settings.dns_servers.as_slice(),
        )
    };
    let clean_type = if dns_type_raw.trim().is_empty() {
        "system"
    } else {
        dns_type_raw.trim()
    };
    let clean_servers: Vec<&str> = servers
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    let upstream_label = if clean_servers.is_empty() {
        clean_type.to_string()
    } else {
        format!("{clean_type} ({})", clean_servers.join(", "))
    };
    let dns_resolution = if is_ip_target {
        "direct_ip"
    } else if is_direct || is_local || is_excluded_client {
        "local"
    } else if dns_stage_fakeip {
        "remote_proxy"
    } else {
        "local"
    };
    (upstream_label, dns_resolution.to_string())
}

fn merge_engine_dns_fields(out: &mut Value, engine_res: &Value, en: bool) {
    let fake_ip = engine_res
        .get("fake_ip")
        .or_else(|| engine_res.get("fakeip"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let dns_upstream = engine_res
        .get("dns_upstream")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let dns_resolution = engine_res
        .get("dns_resolution")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let dest_addrs: Vec<String> = engine_res
        .get("destination_addresses")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    let resolved_ip = dest_addrs
        .iter()
        .find(|ip| Some(ip.as_str()) != fake_ip.as_deref())
        .cloned();

    if let Some(ref fip) = fake_ip {
        out["fake_ip"] = json!(fip);
    }
    if let Some(ref rip) = resolved_ip {
        out["resolved_ip"] = json!(rip);
        if out
            .get("dest_ip")
            .and_then(Value::as_str)
            .is_none_or(|s| s.trim().is_empty())
        {
            out["dest_ip"] = json!(rip);
        }
    }
    if let Some(ref up) = dns_upstream {
        out["dns_upstream"] = json!(up);
    }
    if let Some(ref res) = dns_resolution {
        out["dns_resolution"] = json!(res);
    }
    if !dest_addrs.is_empty() {
        out["destination_addresses"] = json!(dest_addrs);
    }
    if let Some(tk) = engine_res.get("trace_kind").and_then(Value::as_str)
        && !tk.trim().is_empty()
    {
        out["trace_kind"] = json!(tk);
    }
    if let Some(lof) = engine_res.get("live_only_fields")
        && lof.is_array()
    {
        out["live_only_fields"] = lof.clone();
    }

    if let Some(stage4) = out
        .pointer_mut("/stages/4_dns_decision")
        .and_then(Value::as_object_mut)
    {
        if let Some(ref fip) = fake_ip {
            stage4.insert("fake_ip".to_string(), json!(fip));
            stage4.insert("fakeip_active".to_string(), json!(true));
            stage4.insert("mode".to_string(), json!("fakeip"));
        }
        if let Some(ref rip) = resolved_ip {
            stage4.insert("resolved_ip".to_string(), json!(rip));
        }
        if !dest_addrs.is_empty() {
            stage4.insert("destination_addresses".to_string(), json!(dest_addrs));
        }
        if let Some(ref up) = dns_upstream {
            stage4.insert("dns_upstream".to_string(), json!(up));
            stage4.insert("resolver".to_string(), json!(up));
        }
        if let Some(ref res) = dns_resolution {
            stage4.insert("dns_resolution".to_string(), json!(res));
            if res == "remote_proxy" {
                stage4.insert(
                    "details".to_string(),
                    json!(if en {
                        "Domain is handed to the remote proxy (actual IP is resolved on the proxy side)"
                    } else {
                        "Домен передаётся удалённому прокси (реальный IP определяется на стороне прокси)"
                    }),
                );
            }
        }
    }
}

fn strip_engine_outbound_prefix(outbound: &str) -> String {
    for prefix in ["desync-sec-", "tailscale-sec-", "sel-", "desync-", "bal-"] {
        if let Some(rest) = outbound.strip_prefix(prefix)
            && !rest.is_empty()
        {
            return rest.to_string();
        }
    }
    outbound.to_string()
}

fn find_section_by_engine_outbound<'a>(
    store: &'a RouterStoreData,
    outbound: &str,
) -> Option<&'a crate::store::RoutingSection> {
    let find_sec_by_id = |id: &str| {
        store
            .sections
            .iter()
            .find(|s| s.enabled && s.id == id)
            .or_else(|| store.sections.iter().find(|s| s.id == id))
    };

    for prefix in ["desync-sec-", "sel-", "tailscale-sec-"] {
        if let Some(sec_id) = outbound.strip_prefix(prefix)
            && let Some(sec) = find_sec_by_id(sec_id)
        {
            return Some(sec);
        }
    }

    if let Some(rest) = outbound.strip_prefix("bal-") {
        let best_enabled = store
            .sections
            .iter()
            .filter(|s| s.enabled && rest.starts_with(&format!("{}-", s.id)))
            .max_by_key(|s| s.id.len());
        if let Some(sec) = best_enabled {
            return Some(sec);
        }
        let best_any = store
            .sections
            .iter()
            .filter(|s| rest.starts_with(&format!("{}-", s.id)))
            .max_by_key(|s| s.id.len());
        if let Some(sec) = best_any {
            return Some(sec);
        }
    }

    if let Some(rest) = outbound.strip_prefix("desync-") {
        if let Some(sec) = find_sec_by_id(rest) {
            return Some(sec);
        }
        if let Some(sec) = store
            .sections
            .iter()
            .find(|s| s.enabled && s.outbound_source_refs.iter().any(|r| r == rest))
            .or_else(|| {
                store
                    .sections
                    .iter()
                    .find(|s| s.outbound_source_refs.iter().any(|r| r == rest))
            })
        {
            return Some(sec);
        }
    }

    let tag_map = crate::config_gen::resolve_section_outbound_tags(store);
    if let Some((sec_id, _)) = tag_map.iter().find(|(_, tag)| tag.as_str() == outbound)
        && let Some(sec) = find_sec_by_id(sec_id)
    {
        return Some(sec);
    }

    if outbound == "adaptive-desync-default"
        && let Some(sec) = store
            .sections
            .iter()
            .find(|s| s.enabled && s.connection_type.eq_ignore_ascii_case("desync"))
    {
        return Some(sec);
    }

    store
        .sections
        .iter()
        .find(|s| {
            s.enabled
                && (s.outbound_source_refs.iter().any(|r| r == outbound)
                    || resolve_section_explain_outbound(s, store) == outbound)
        })
        .or_else(|| {
            store.sections.iter().find(|s| {
                s.outbound_source_refs.iter().any(|r| r == outbound)
                    || resolve_section_explain_outbound(s, store) == outbound
            })
        })
}

fn update_route_trace_stage3(
    out: &mut Value,
    matched_section: &str,
    action_str: &str,
    rule_type: Option<&str>,
    rule_val: Option<&str>,
    details: &str,
) {
    let Some(stages) = out.get_mut("stages").and_then(Value::as_object_mut) else {
        return;
    };
    for stage_key in ["3_section_matching", "3_routing_decision"] {
        if let Some(stage3) = stages.get_mut(stage_key).and_then(Value::as_object_mut) {
            stage3.insert("matched_section".to_string(), json!(matched_section));
            stage3.insert("section_label".to_string(), json!(matched_section));
            stage3.insert("action".to_string(), json!(action_str));
            if let Some(rt) = rule_type {
                stage3.insert("rule_type".to_string(), json!(rt));
            }
            if let Some(rv) = rule_val {
                stage3.insert("rule_value".to_string(), json!(rv));
            }
            stage3.insert("details".to_string(), json!(details));
        }
    }
}

fn update_route_trace_explanation(
    out: &mut Value,
    matched_section: &str,
    reason_ru: &str,
    reason_en: &str,
    selected_outbound: &str,
) {
    let client_ip = out
        .get("client")
        .or_else(|| out.get("client_ip"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let target = out.get("target").and_then(Value::as_str).unwrap_or("");
    let port = out.get("port").and_then(Value::as_u64).unwrap_or(0);
    let proto = out
        .get("protocol")
        .or_else(|| out.get("proto"))
        .and_then(Value::as_str)
        .unwrap_or("tcp")
        .to_uppercase();
    out["explanation"] = json!({
        "ru": format!(
            "Трафик от {client_ip} к {target}:{port} ({proto}) попал в секцию '{matched_section}' ({reason_ru}) и направлен через '{selected_outbound}'."
        ),
        "en": format!(
            "Traffic from {client_ip} to {target}:{port} ({proto}) matched section '{matched_section}' ({reason_en}) and routed via '{selected_outbound}'."
        )
    });
}

/// Reconciles the static route trace JSON with the live `tachyon-core` `/tachyon/route-check` response.
pub fn reconcile_route_trace_with_engine_check(
    out: &mut Value,
    store: &RouterStoreData,
    engine_res: &Value,
    en: bool,
) {
    let Some(engine_outbound) = engine_res
        .get("outbound")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return;
    };

    let matched_rule_text = extract_engine_evidence_text(engine_res.get("matched_rule"));
    let rule_evidence_text = extract_engine_evidence_text(engine_res.get("rule_evidence"));
    let mut evidence_en = Vec::new();
    let mut evidence_ru = Vec::new();
    if let Some(ref mr) = matched_rule_text {
        evidence_en.push(format!("rule: {mr}"));
        evidence_ru.push(format!("правило: {mr}"));
    }
    if let Some(ref ev) = rule_evidence_text {
        evidence_en.push(format!("evidence: {ev}"));
        evidence_ru.push(format!("подтверждение: {ev}"));
    }
    let evidence_suffix_en = if evidence_en.is_empty() {
        String::new()
    } else {
        format!(" [{}]", evidence_en.join("; "))
    };
    let evidence_suffix_ru = if evidence_ru.is_empty() {
        String::new()
    } else {
        format!(" [{}]", evidence_ru.join("; "))
    };

    let out_lc = engine_outbound.to_ascii_lowercase();
    let is_engine_direct = matches!(
        out_lc.as_str(),
        "direct" | "direct-out" | "lo-direct-out" | "lan-direct-out"
    );
    let is_engine_block = matches!(out_lc.as_str(), "block" | "block-out" | "reject");
    let matched_sec = if is_engine_direct || is_engine_block {
        None
    } else {
        find_section_by_engine_outbound(store, engine_outbound)
    };

    let prev_section_id = out
        .get("matched_section_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let prev_section = out
        .get("matched_section")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let prev_outbound = out
        .get("selected_outbound")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let prev_runtime_tag = out
        .get("runtime_outbound_tag")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let prev_verdict = out
        .get("verdict")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let prev_action = out
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let prev_reason = out
        .get("matched_reason")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let changed = if is_engine_direct {
        !(prev_outbound.eq_ignore_ascii_case("direct")
            && prev_verdict != "unknown"
            && prev_section_id != "unknown")
    } else if is_engine_block {
        !(prev_outbound.eq_ignore_ascii_case("block") && prev_verdict == "block")
    } else {
        let same_out = prev_outbound.eq_ignore_ascii_case(engine_outbound)
            || (!prev_runtime_tag.is_empty()
                && prev_runtime_tag.eq_ignore_ascii_case(engine_outbound));
        let same_sec = matched_sec.is_none_or(|s| s.id == prev_section_id);
        !(prev_verdict != "unknown"
            && !prev_outbound.eq_ignore_ascii_case("direct")
            && !prev_outbound.eq_ignore_ascii_case("block")
            && same_out
            && same_sec)
    };

    out["engine_reconciled"] = json!(changed);
    merge_engine_dns_fields(out, engine_res, en);

    if !changed {
        if !evidence_suffix_en.is_empty() {
            let active_suffix = if en {
                &evidence_suffix_en
            } else {
                &evidence_suffix_ru
            };
            let updated_reason = if prev_reason.contains(active_suffix.trim()) {
                prev_reason.clone()
            } else {
                format!("{prev_reason}{active_suffix}")
            };
            let reason_ru = format!("{prev_reason}{evidence_suffix_ru}");
            let reason_en = format!("{prev_reason}{evidence_suffix_en}");
            out["matched_reason"] = json!(updated_reason);
            out["reason"] = json!(updated_reason);
            update_route_trace_stage3(
                out,
                &prev_section,
                &prev_action,
                None,
                matched_rule_text.as_deref(),
                &updated_reason,
            );
            update_route_trace_explanation(
                out,
                &prev_section,
                &reason_ru,
                &reason_en,
                &prev_outbound,
            );
        }
        return;
    }

    let (
        new_section_id,
        new_section_label,
        new_selected_outbound,
        new_resolved_outbound,
        new_verdict,
        new_action,
        new_group_type,
        srv_proto,
        srv_addr,
        srv_port,
    ) = if is_engine_direct {
        let label = if en {
            "Direct Route (Direct)"
        } else {
            "Прямой маршрут (Direct)"
        };
        (
            "final".to_string(),
            label.to_string(),
            "direct".to_string(),
            "direct".to_string(),
            "direct".to_string(),
            "direct".to_string(),
            "direct".to_string(),
            "direct".to_string(),
            String::new(),
            0u16,
        )
    } else if is_engine_block {
        let label = if en {
            "Blocked (Block)"
        } else {
            "Блокировка (Block)"
        };
        (
            "block".to_string(),
            label.to_string(),
            "block".to_string(),
            "block".to_string(),
            "block".to_string(),
            "block".to_string(),
            "block".to_string(),
            "block".to_string(),
            String::new(),
            0u16,
        )
    } else {
        let sec_id = matched_sec
            .map(|s| s.id.clone())
            .unwrap_or_else(|| strip_engine_outbound_prefix(engine_outbound));
        let sec_label = matched_sec
            .map(|s| s.label.trim().to_string())
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| sec_id.clone());
        let is_desync = out_lc.starts_with("desync-")
            || out_lc == "adaptive-desync-default"
            || matched_sec.is_some_and(|s| s.connection_type.eq_ignore_ascii_case("desync"));
        let resolved_out = extract_engine_evidence_text(
            engine_res
                .get("resolved_outbound")
                .or_else(|| engine_res.get("selected_node")),
        )
        .unwrap_or_else(|| engine_outbound.to_string());
        let sec_src = matched_sec
            .and_then(|s| s.outbound_source_refs.first())
            .and_then(|ref_id| store.outbound_sources.iter().find(|o| &o.id == ref_id))
            .or_else(|| store.outbound_sources.first());
        let target_str = out.get("target").and_then(Value::as_str).unwrap_or("");
        let port_num = out.get("port").and_then(Value::as_u64).unwrap_or(443) as u16;
        let addr = if is_desync {
            target_str.to_string()
        } else {
            sec_src
                .map(|s| s.server.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "127.0.0.1".to_string())
        };
        let port = if is_desync {
            port_num
        } else {
            sec_src.map(|s| s.server_port).unwrap_or(443)
        };
        let proto = if is_desync {
            "desync".to_string()
        } else {
            sec_src
                .map(|s| s.source_type.clone())
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    matched_sec
                        .map(|s| s.connection_type.clone())
                        .filter(|s| !s.is_empty())
                })
                .unwrap_or_else(|| "proxy".to_string())
        };
        (
            sec_id,
            sec_label,
            engine_outbound.to_string(),
            resolved_out,
            if is_desync {
                "desync".to_string()
            } else {
                "proxied".to_string()
            },
            "proxy".to_string(),
            "selector".to_string(),
            proto,
            addr,
            port,
        )
    };

    let reason_en = format!(
        "Confirmed by tachyon-core route check: '{new_section_label}' ({new_selected_outbound}){evidence_suffix_en}"
    );
    let reason_ru = format!(
        "Подтверждено проверкой ядра tachyon-core: '{new_section_label}' ({new_selected_outbound}){evidence_suffix_ru}"
    );
    let reason_active = if en { &reason_en } else { &reason_ru };
    let rule_val = matched_rule_text.as_deref().unwrap_or("engine_route_check");

    out["verdict"] = json!(new_verdict);
    out["action"] = json!(new_action);
    out["section"] = json!(new_section_label);
    out["matched_section_id"] = json!(new_section_id);
    out["matched_section_label"] = json!(new_section_label);
    out["matched_section"] = json!(new_section_label);
    out["matched_condition_id"] = json!(rule_val);
    out["rule_matched"] = json!(rule_val);
    out["matched_rule"] = json!({
        "type": "engine_route_check",
        "value": rule_val,
        "section": new_section_label,
        "action": new_action
    });
    out["outbound"] = json!(new_selected_outbound);
    out["outbound_label"] = json!(new_selected_outbound);
    out["selected_outbound"] = json!(new_selected_outbound);
    out["resolved_outbound"] = json!(new_resolved_outbound);
    out["runtime_outbound_tag"] = json!(engine_outbound);
    out["matched_reason"] = json!(reason_active);
    out["reason"] = json!(reason_active);

    update_route_trace_stage3(
        out,
        &new_section_label,
        &new_action,
        Some("engine_route_check"),
        Some(rule_val),
        reason_active,
    );

    let is_ip_target = out.pointer("/query/target_type").and_then(Value::as_str) == Some("ip");
    if let Some(stage4) = out
        .pointer_mut("/stages/4_dns_decision")
        .and_then(Value::as_object_mut)
        && store.settings.fakeip_enabled
        && !is_ip_target
    {
        let fakeip_active = !is_engine_direct && !is_engine_block;
        stage4.insert("fakeip_active".to_string(), json!(fakeip_active));
        stage4.insert(
            "mode".to_string(),
            json!(if fakeip_active { "fakeip" } else { "realip" }),
        );
    }

    if let Some(stage5) = out
        .pointer_mut("/stages/5_nftables_interception")
        .and_then(Value::as_object_mut)
    {
        let curr_action = stage5
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if !matches!(
            curr_action.as_str(),
            "socks" | "nft_inactive" | "iptables_inactive" | "return"
        ) {
            let (intercepted, nft_action) = if is_engine_direct {
                (false, "accept")
            } else if is_engine_block {
                (true, "reject")
            } else if store.settings.proxy_mode == "tun" {
                (true, "tun")
            } else {
                (true, "tproxy")
            };
            stage5.insert("intercepted".to_string(), json!(intercepted));
            stage5.insert("action".to_string(), json!(nft_action));
        }
    }

    if let Some(stage7) = out
        .pointer_mut("/stages/7_engine_outbound")
        .and_then(Value::as_object_mut)
    {
        let stage7_details = if is_engine_direct {
            if en {
                "Traffic routed directly via direct".to_string()
            } else {
                "Трафик направлен напрямую через direct".to_string()
            }
        } else if is_engine_block {
            if en {
                "Traffic blocked by core routing rule (block)".to_string()
            } else {
                "Трафик заблокирован правилом ядра (block)".to_string()
            }
        } else if en {
            format!(
                "Traffic routed via {new_selected_outbound} ({})",
                srv_proto.to_uppercase()
            )
        } else {
            format!(
                "Трафик отправлен через узел {new_selected_outbound} ({})",
                srv_proto.to_uppercase()
            )
        };
        stage7.insert("group_tag".to_string(), json!(new_section_label));
        stage7.insert("group_type".to_string(), json!(new_group_type));
        stage7.insert("outbound_tag".to_string(), json!(new_selected_outbound));
        stage7.insert("selected_node".to_string(), json!(new_resolved_outbound));
        stage7.insert("node_type".to_string(), json!(srv_proto));
        stage7.insert("server_address".to_string(), json!(srv_addr));
        stage7.insert("server_port".to_string(), json!(srv_port));
        stage7.insert("details".to_string(), json!(stage7_details));
    }

    update_route_trace_explanation(
        out,
        &new_section_label,
        &reason_ru,
        &reason_en,
        &new_selected_outbound,
    );

    if let Some(steps) = out.get_mut("steps").and_then(Value::as_array_mut) {
        for step in steps {
            match step.get("stage").and_then(Value::as_str) {
                Some("rule") => {
                    step["detail"] = json!(rule_val);
                }
                Some("outbound") => {
                    step["detail"] = json!(new_selected_outbound);
                }
                _ => {}
            }
        }
    }

    if let Some(trace_steps) = out.get_mut("trace_steps").and_then(Value::as_array_mut) {
        let note = if en {
            format!(
                "Core route check reconciled decision: {new_section_label} -> {new_selected_outbound}"
            )
        } else {
            format!(
                "Проверка ядра уточнила маршрут: {new_section_label} -> {new_selected_outbound}"
            )
        };
        trace_steps.push(json!(note));
    }
}

/// Explain packet route + live `tachyon-core` `/tachyon/route-check` dual probe (`routed` vs `direct`).
pub async fn explain_route_with_engine(
    core: &Arc<CoreManager>,
    store: &RouterStoreData,
    client_ip: &str,
    target: &str,
    port: u16,
    protocol: &str,
) -> Value {
    explain_route_with_engine_ctx(core, store, client_ip, target, port, protocol, None, None).await
}

/// Explain packet route + live `tachyon-core` `/tachyon/route-check` with optional `inbound` / `auth_user`.
#[allow(clippy::too_many_arguments)]
pub async fn explain_route_with_engine_ctx(
    core: &Arc<CoreManager>,
    store: &RouterStoreData,
    client_ip: &str,
    target: &str,
    port: u16,
    protocol: &str,
    inbound: Option<&str>,
    auth_user: Option<&str>,
) -> Value {
    let (norm_target, eff_port) = normalize_route_target(target, port);
    let clean_target = if norm_target.is_empty() {
        target.trim()
    } else {
        norm_target.as_str()
    };
    let nft_active = crate::net_stack::check_nft_table_active().await;
    let mut out = build_route_trace_json_async(
        store,
        client_ip,
        clean_target,
        clean_target,
        eff_port,
        protocol,
        nft_active,
    )
    .await;
    out["evidence_kind"] = json!("simulation");
    let mut req = json!({
        "target": clean_target,
        "port": eff_port,
        "network": protocol,
        "source_ip": client_ip,
        "probe": true,
        "timeout": 3500
    });
    if let Some(inb) = inbound.map(str::trim).filter(|s| !s.is_empty()) {
        req["inbound"] = json!(inb);
        out["requested_inbound"] = json!(inb);
    }
    if let Some(user) = auth_user.map(str::trim).filter(|s| !s.is_empty()) {
        req["auth_user"] = json!(user);
        out["requested_auth_user"] = json!(user);
    }
    let req_body = req.to_string();
    if let Ok(mut engine_res) = core
        .clash_request("POST", "/tachyon/route-check", Some(&req_body))
        .await
        && (engine_res.get("outbound").is_some()
            || engine_res.get("action").is_some()
            || engine_res.get("ok").is_some())
    {
        if let Some(obj) = engine_res.as_object_mut() {
            obj.insert("evidence_kind".to_string(), json!("runtime_engine_check"));
        }
        let en = is_en_lang(&store.settings.lang);
        reconcile_route_trace_with_engine_check(&mut out, store, &engine_res, en);
        out["engine_route_check"] = engine_res;
    }
    out
}

struct TraceRulesEvalResult {
    exact: bool,
    presence: bool,
    hits: Vec<String>,
    unmatched_leaves: Vec<String>,
}

/// Parse a single port (`"50000"`, `":50000"`) or inclusive port range
/// (`"50000-50100"`, `"50000:50100"`, `":19294-19344"`) into `(lo, hi)`.
pub(crate) fn parse_port_range_token(raw: &str) -> Option<(u16, u16)> {
    let clean = raw.trim().trim_start_matches(':').trim();
    if clean.is_empty() {
        return None;
    }
    if let Some((a, b)) = clean.split_once(['-', ':']) {
        let p1 = a.trim().parse::<u16>().ok()?;
        let p2 = b.trim().parse::<u16>().ok()?;
        if p1 == 0 || p2 == 0 {
            return None;
        }
        Some(if p1 <= p2 { (p1, p2) } else { (p2, p1) })
    } else {
        let p = clean.parse::<u16>().ok()?;
        (p > 0).then_some((p, p))
    }
}

pub(crate) fn port_list_matches_range(specs: &[String], q_lo: u16, q_hi: u16) -> bool {
    let (lo_q, hi_q) = if q_lo <= q_hi {
        (q_lo, q_hi)
    } else {
        (q_hi, q_lo)
    };
    specs.iter().any(|entry| {
        entry
            .split([',', ';', ' ', '\t', '\n'])
            .any(|tok| parse_port_range_token(tok).is_some_and(|(lo, hi)| lo <= hi_q && lo_q <= hi))
    })
}

pub(crate) fn port_list_matches_port(specs: &[String], port: u16) -> bool {
    port > 0 && port_list_matches_range(specs, port, port)
}

struct TraceRulesQuery<'a> {
    search_raw: &'a str,
    search_lower: &'a str,
    is_ip: bool,
    source_ip: &'a str,
    source_mac: Option<String>,
    port_range: Option<(u16, u16)>,
    mac_table: &'a MacIpTable,
    comm_dirs: &'a [PathBuf],
}

fn eval_atomic_condition_trace(
    cond: &crate::store::TrafficCondition,
    q: &TraceRulesQuery<'_>,
) -> TraceRulesEvalResult {
    let mut hits = Vec::new();
    let mut unmatched_leaves = Vec::new();

    if cond
        .exclude_domains
        .iter()
        .any(|d| !q.search_lower.is_empty() && domain_matches_excluded_token(q.search_lower, d))
    {
        return TraceRulesEvalResult {
            exact: false,
            presence: false,
            hits,
            unmatched_leaves: vec![format!("excluded:{}", q.search_lower)],
        };
    }

    let eff = cond.effective_source_macs();
    let has_client_filter = !cond.client_ips.is_empty() || !eff.is_empty();
    let client_ok = if has_client_filter {
        let matched = (!q.source_ip.is_empty() || q.source_mac.is_some())
            && cond.client_ips.iter().chain(eff.iter()).any(|e| {
                client_matches_entry(e, q.source_ip, q.source_mac.as_deref(), q.mac_table)
            });
        if matched {
            hits.push(format!(
                "source({})",
                q.source_mac.as_deref().unwrap_or(q.source_ip)
            ));
        } else {
            unmatched_leaves.push("source_ip/mac".to_string());
        }
        matched
    } else {
        true
    };

    let port_ok = if !cond.ports.is_empty() {
        let matched = q
            .port_range
            .is_some_and(|(lo, hi)| port_list_matches_range(&cond.ports, lo, hi));
        if matched {
            let label = match q.port_range {
                Some((lo, hi)) if lo == hi => format!("port({lo})"),
                Some((lo, hi)) => format!("port({lo}-{hi})"),
                None => "port(0)".to_string(),
            };
            hits.push(label);
        } else {
            unmatched_leaves.push(format!("port({})", cond.ports.join(",")));
        }
        matched
    } else {
        true
    };

    let has_target_filter = !cond.domains.is_empty()
        || !cond.user_domains.is_empty()
        || !cond.user_subnets.is_empty()
        || !cond.community_lists.is_empty()
        || !cond.rule_set.is_empty()
        || !cond.rule_set_with_subnets.is_empty()
        || !cond.domain_ip_lists.is_empty()
        || !cond.geosite_codes.is_empty();

    let target_ok = if has_target_filter {
        let mut matched = false;
        if !q.search_lower.is_empty() {
            if !q.is_ip
                && cond
                    .domains
                    .iter()
                    .chain(cond.user_domains.iter())
                    .any(|d| {
                        let dl = d.trim().to_ascii_lowercase();
                        !dl.is_empty()
                            && (q.search_lower == dl || q.search_lower.ends_with(&format!(".{dl}")))
                    })
            {
                hits.push(format!("domain({})", q.search_lower));
                matched = true;
            }
            if !matched
                && q.is_ip
                && cond.user_subnets.iter().any(|s| {
                    let clean = s.trim();
                    !clean.is_empty()
                        && (clean.eq_ignore_ascii_case(q.search_raw)
                            || crate::store::ip_in_cidr(q.search_raw, clean))
                })
            {
                hits.push(format!("subnet({})", q.search_raw));
                matched = true;
            }
            if !matched
                && let Some(ConditionMatch::Matched(reason)) =
                    match_condition_community_lists_in_dirs_lang(
                        cond,
                        q.search_lower,
                        q.comm_dirs,
                        true,
                    )
            {
                hits.push(reason);
                matched = true;
            }
            if !matched && !q.is_ip {
                for gs in &cond.geosite_codes {
                    let gl = gs.trim().to_ascii_lowercase();
                    if !gl.is_empty() && match_list_tag_against_domain(&gl, q.search_lower) {
                        hits.push(format!("geosite-{gs}"));
                        matched = true;
                        break;
                    }
                }
            }
        }
        if !matched {
            unmatched_leaves.push("target".to_string());
        }
        matched
    } else {
        true
    };

    let exact = (has_client_filter || !cond.ports.is_empty() || has_target_filter)
        && client_ok
        && port_ok
        && target_ok;
    let presence = !hits.is_empty();
    TraceRulesEvalResult {
        exact,
        presence,
        hits,
        unmatched_leaves,
    }
}

fn eval_condition_trace_node(
    cond: &crate::store::TrafficCondition,
    all_conditions: &[crate::store::TrafficCondition],
    q: &TraceRulesQuery<'_>,
    depth: u8,
) -> TraceRulesEvalResult {
    if depth >= 16 {
        return TraceRulesEvalResult {
            exact: false,
            presence: false,
            hits: Vec::new(),
            unmatched_leaves: vec!["max_depth".to_string()],
        };
    }
    match cond.condition_type.as_str() {
        "all" if !cond.children.is_empty() => {
            let mut all_exact = true;
            let mut any_presence = false;
            let mut hits = Vec::new();
            let mut unmatched_leaves = Vec::new();
            for cid in &cond.children {
                let Some(child) = all_conditions.iter().find(|c| c.id == *cid && c.enabled) else {
                    all_exact = false;
                    unmatched_leaves.push(cid.clone());
                    continue;
                };
                let res = eval_condition_trace_node(child, all_conditions, q, depth + 1);
                if !res.exact {
                    all_exact = false;
                    if res.unmatched_leaves.is_empty() {
                        unmatched_leaves.push(child.name.clone());
                    } else {
                        unmatched_leaves.extend(res.unmatched_leaves);
                    }
                }
                if res.presence {
                    any_presence = true;
                    hits.extend(res.hits);
                }
            }
            TraceRulesEvalResult {
                exact: all_exact,
                presence: any_presence,
                hits,
                unmatched_leaves,
            }
        }
        "any" if !cond.children.is_empty() => {
            let mut any_exact = false;
            let mut any_presence = false;
            let mut hits = Vec::new();
            let mut unmatched_leaves = Vec::new();
            for cid in &cond.children {
                if let Some(child) = all_conditions.iter().find(|c| c.id == *cid && c.enabled) {
                    let res = eval_condition_trace_node(child, all_conditions, q, depth + 1);
                    if res.exact {
                        any_exact = true;
                    }
                    if res.presence {
                        any_presence = true;
                        hits.extend(res.hits);
                    } else {
                        unmatched_leaves.extend(res.unmatched_leaves);
                    }
                }
            }
            TraceRulesEvalResult {
                exact: any_exact,
                presence: any_presence,
                hits,
                unmatched_leaves: if any_exact {
                    Vec::new()
                } else {
                    unmatched_leaves
                },
            }
        }
        "not" if !cond.children.is_empty() => {
            let cid = &cond.children[0];
            let child_res = all_conditions
                .iter()
                .find(|c| c.id == *cid && c.enabled)
                .map(|c| eval_condition_trace_node(c, all_conditions, q, depth + 1));
            let exact = child_res.as_ref().is_some_and(|r| !r.exact);
            let mut hits = Vec::new();
            if exact {
                hits.push(format!("not({cid})"));
            }
            TraceRulesEvalResult {
                exact,
                presence: exact,
                hits,
                unmatched_leaves: if exact { Vec::new() } else { vec![cid.clone()] },
            }
        }
        _ => eval_atomic_condition_trace(cond, q),
    }
}

/// 2-mode rule tracer (`exact` vs `presence`) backing the Conditions & Sections rule analyzer UI.
pub fn trace_rules_two_mode(store: &RouterStoreData, payload: &Value) -> Value {
    let mode = match payload.get("mode").and_then(Value::as_str).map(str::trim) {
        Some("presence") => "presence",
        _ => "exact",
    };
    let raw_search = payload
        .get("search")
        .or_else(|| payload.get("domain"))
        .or_else(|| payload.get("target"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let raw_port = payload
        .get("port")
        .and_then(|v| {
            v.as_str()
                .map(str::to_string)
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        })
        .unwrap_or_default();
    let explicit_port_range = parse_port_range_token(&raw_port);
    let search_as_port_range = if explicit_port_range.is_none()
        && !raw_search.contains('.')
        && raw_search.parse::<std::net::IpAddr>().is_err()
        && parse_normalized_mac(raw_search).is_none()
    {
        parse_port_range_token(raw_search)
    } else {
        None
    };
    let explicit_port = explicit_port_range
        .filter(|(lo, hi)| lo == hi)
        .map(|(lo, _)| lo);
    let (norm_search, norm_port) = if search_as_port_range.is_some() {
        (String::new(), 0)
    } else {
        normalize_route_target(raw_search, explicit_port.unwrap_or(0))
    };
    let search_clean = if search_as_port_range.is_some() {
        String::new()
    } else if norm_search.is_empty() {
        raw_search.to_string()
    } else {
        norm_search
    };
    let search_lower = crate::config_gen::normalize_domain_ascii(&search_clean);
    let is_ip = search_clean.parse::<std::net::IpAddr>().is_ok();
    let source_ip = payload
        .get("source_ip")
        .or_else(|| payload.get("client_ip"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let source_mac_raw = payload
        .get("source_mac")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let mac_table = load_system_mac_ip_table();
    let resolved_mac =
        parse_normalized_mac(source_mac_raw).or_else(|| mac_table.resolve_client_mac(source_ip));
    let comm_dirs = default_community_subnet_dirs();
    let port_range = explicit_port_range
        .or(search_as_port_range)
        .or_else(|| (norm_port > 0).then_some((norm_port, norm_port)));
    let port_num = port_range.filter(|(lo, hi)| lo == hi).map(|(lo, _)| lo);

    let q = TraceRulesQuery {
        search_raw: &search_clean,
        search_lower: &search_lower,
        is_ip,
        source_ip,
        source_mac: resolved_mac.clone(),
        port_range,
        mac_table: &mac_table,
        comm_dirs: &comm_dirs,
    };

    let mut exact_conditions = Vec::new();
    let mut presence_conditions = Vec::new();
    let mut cond_evals: std::collections::HashMap<String, TraceRulesEvalResult> =
        std::collections::HashMap::new();

    for cond in store.conditions.iter().filter(|c| c.enabled) {
        let ev = eval_condition_trace_node(cond, &store.conditions, &q, 0);
        let entry = json!({
            "id": cond.id,
            "name": cond.name,
            "condition_type": cond.condition_type,
            "exact_match": ev.exact,
            "presence_match": ev.presence,
            "hits": ev.hits,
            "unmatched_leaves": ev.unmatched_leaves,
        });
        if ev.exact {
            exact_conditions.push(entry.clone());
        }
        if ev.presence {
            presence_conditions.push(entry);
        }
        cond_evals.insert(cond.id.clone(), ev);
    }

    let mut exact_sections = Vec::new();
    let mut presence_sections = Vec::new();
    let mut dns_sections: Vec<Value> = Vec::new();
    let mut winning_section: Value = Value::Null;

    for sec in store.sections.iter().filter(|s| s.enabled) {
        if sec.action == "dns" || sec.connection_type == "dns" {
            // DNS-only sections route DNS queries, not TCP/UDP traffic.
            // Evaluate them separately so the tracer can show which DNS
            // server would be used — without confusing them with routing hits.
            let mut sec_hits = Vec::new();
            let mut sec_match = false;
            for cref in &sec.condition_refs {
                if let Some(ev) = cond_evals.get(cref.as_str())
                    && (ev.exact || ev.presence)
                {
                    sec_match = true;
                    sec_hits.extend(ev.hits.clone());
                }
            }
            let inline_cond = crate::store::TrafficCondition {
                id: sec.id.clone(),
                enabled: true,
                name: sec.label.clone(),
                condition_type: "atomic".to_string(),
                community_lists: sec.community_lists.clone(),
                community_subnets: sec.community_subnets,
                rule_set: sec.rule_set_urls.clone(),
                rule_set_with_subnets: sec.rule_set_with_subnets.clone(),
                domain_ip_lists: sec.domain_ip_lists.clone(),
                domains: sec.domains.clone(),
                user_domains: sec.user_domains.clone(),
                exclude_domains: sec.exclude_domains.clone(),
                user_subnets: sec.user_subnets.clone(),
                exclude_subnets: sec.exclude_subnets.clone(),
                geoip_codes: sec.geoip_codes.clone(),
                geosite_codes: sec.geosite_codes.clone(),
                client_ips: sec.source_ip_cidr.clone(),
                ports: sec.ports.clone(),
                ..Default::default()
            };
            let inline_eval = eval_atomic_condition_trace(&inline_cond, &q);
            if inline_eval.exact || inline_eval.presence {
                sec_match = true;
                sec_hits.extend(inline_eval.hits);
            }
            if sec.match_all {
                sec_match = true;
                sec_hits.push("match_all".to_string());
            }
            if sec_match {
                let dns_server_label = resolve_section_explain_outbound(sec, store);
                dns_sections.push(json!({
                    "id": sec.id,
                    "name": sec.label,
                    "action": "dns",
                    "dns_server": dns_server_label,
                    "hits": sec_hits,
                    "note": "DNS-only section: affects DNS resolution, not traffic routing"
                }));
            }
            continue;
        }
        let sec_excluded_client = (!source_ip.is_empty() || resolved_mac.is_some())
            && sec
                .excluded_ips
                .iter()
                .any(|e| client_matches_entry(e, source_ip, resolved_mac.as_deref(), &mac_table));
        let sec_excluded_port =
            port_range.is_some_and(|(lo, hi)| port_list_matches_range(&sec.exclude_ports, lo, hi));
        let sec_excluded_domain = !search_lower.is_empty()
            && sec
                .exclude_domains
                .iter()
                .any(|d| domain_matches_excluded_token(&search_lower, d));
        let sec_excluded_subnet = !search_clean.is_empty()
            && sec.exclude_subnets.iter().any(|s| {
                let c = s.trim();
                !c.is_empty()
                    && (c.eq_ignore_ascii_case(&search_clean)
                        || crate::store::ip_in_cidr(&search_clean, c))
            });
        if sec_excluded_client || sec_excluded_port || sec_excluded_domain || sec_excluded_subnet {
            continue;
        }

        let mut sec_hits = Vec::new();
        let mut sec_exact = false;
        let mut sec_presence = false;

        if (!source_ip.is_empty() || resolved_mac.is_some())
            && sec
                .fully_routed_ips
                .iter()
                .any(|e| client_matches_entry(e, source_ip, resolved_mac.as_deref(), &mac_table))
        {
            sec_exact = true;
            sec_presence = true;
            sec_hits.push("fully_routed_ips".to_string());
        }

        let sec_expr_trimmed = sec.condition_expression.trim();
        let sec_op_lower = sec.condition_operator.trim().to_ascii_lowercase();
        let active_evals: Vec<(&str, &TraceRulesEvalResult)> = sec
            .condition_refs
            .iter()
            .filter_map(|cref| cond_evals.get(cref.as_str()).map(|ev| (cref.as_str(), ev)))
            .collect();
        for &(_, ev) in &active_evals {
            if ev.presence {
                sec_presence = true;
                sec_hits.extend(ev.hits.clone());
            }
        }
        if !sec_expr_trimmed.is_empty() {
            fn eval_trace_bool_expr(
                expr: &crate::store::ConditionBoolExpr,
                evals: &std::collections::HashMap<String, TraceRulesEvalResult>,
            ) -> Option<bool> {
                match expr {
                    crate::store::ConditionBoolExpr::Cond(cid) => {
                        evals.get(cid.trim()).map(|ev| ev.exact)
                    }
                    crate::store::ConditionBoolExpr::Not(inner) => {
                        eval_trace_bool_expr(inner, evals).map(|v| !v)
                    }
                    crate::store::ConditionBoolExpr::And(items) => {
                        let mut all = true;
                        for it in items {
                            if !eval_trace_bool_expr(it, evals)? {
                                all = false;
                            }
                        }
                        Some(all)
                    }
                    crate::store::ConditionBoolExpr::Or(items) => {
                        let mut any_valid = false;
                        let mut any_true = false;
                        for it in items {
                            if let Some(v) = eval_trace_bool_expr(it, evals) {
                                any_valid = true;
                                if v {
                                    any_true = true;
                                }
                            }
                        }
                        any_valid.then_some(any_true)
                    }
                }
            }
            if let Some(parsed_expr) = crate::store::parse_condition_bool_expr(sec_expr_trimmed)
                && eval_trace_bool_expr(&parsed_expr, &cond_evals) == Some(true)
            {
                sec_exact = true;
                sec_presence = true;
            }
        } else if sec_op_lower == "not" {
            if !active_evals.is_empty() && active_evals.iter().all(|(_, ev)| !ev.exact) {
                sec_exact = true;
                sec_presence = true;
            }
        } else if sec_op_lower == "and" && active_evals.len() >= 2 {
            if active_evals.iter().all(|(_, ev)| ev.exact) {
                sec_exact = true;
            }
        } else if active_evals.iter().any(|(_, ev)| ev.exact) {
            sec_exact = true;
        }

        let inline_cond = crate::store::TrafficCondition {
            id: sec.id.clone(),
            enabled: true,
            name: sec.label.clone(),
            condition_type: "atomic".to_string(),
            community_lists: sec.community_lists.clone(),
            community_subnets: sec.community_subnets,
            rule_set: sec.rule_set_urls.clone(),
            rule_set_with_subnets: sec.rule_set_with_subnets.clone(),
            domain_ip_lists: sec.domain_ip_lists.clone(),
            domains: sec.domains.clone(),
            user_domains: sec.user_domains.clone(),
            exclude_domains: sec.exclude_domains.clone(),
            user_subnets: sec.user_subnets.clone(),
            exclude_subnets: sec.exclude_subnets.clone(),
            geoip_codes: sec.geoip_codes.clone(),
            geosite_codes: sec.geosite_codes.clone(),
            client_ips: sec.source_ip_cidr.clone(),
            source_macs: sec.source_macs.clone(),
            ports: sec.ports.clone(),
            ..Default::default()
        };
        let inline_eval = eval_atomic_condition_trace(&inline_cond, &q);
        if inline_eval.exact {
            sec_exact = true;
        }
        if inline_eval.presence {
            sec_presence = true;
            sec_hits.extend(inline_eval.hits);
        }

        if sec.match_all {
            sec_exact = true;
            sec_presence = true;
            sec_hits.push("match_all".to_string());
        }

        let action_label = resolve_section_explain_outbound(sec, store);
        let sec_entry = json!({
            "id": sec.id,
            "name": sec.label,
            "action": if sec.action.is_empty() { action_label.as_str() } else { sec.action.as_str() },
            "outbound": action_label,
            "exact_match": sec_exact,
            "presence_match": sec_presence,
            "hits": sec_hits,
        });

        if sec_exact {
            if winning_section.is_null() {
                winning_section = sec_entry.clone();
            }
            exact_sections.push(sec_entry.clone());
        }
        if sec_presence {
            presence_sections.push(sec_entry);
        }
    }

    json!({
        "ok": true,
        "mode": mode,
        "query": {
            "search": search_clean,
            "source_ip": source_ip,
            "source_mac": resolved_mac,
            "port": port_num,
        },
        "winning_section": winning_section,
        "exact_conditions": exact_conditions,
        "presence_conditions": presence_conditions,
        "exact_sections": exact_sections,
        "presence_sections": presence_sections,
        // DNS-only sections that match the query (affect DNS resolution, not routing)
        "dns_sections": dns_sections,
    })
}

/// DNS spoofing/bogon check via `tachyon-core` `POST /tachyon/dns-check`.
pub async fn run_dns_check_with_engine(core: &Arc<CoreManager>, domain: &str) -> Value {
    let target = if domain.trim().is_empty() {
        "www.youtube.com"
    } else {
        domain.trim()
    };
    let body = json!({ "domain": target, "timeout": 3500 }).to_string();
    core.clash_request("POST", "/tachyon/dns-check", Some(&body))
        .await
        .unwrap_or_else(|e| json!({"ok": false, "domain": target, "error": e.to_string()}))
}

/// Run safe router network tools (`ping`, `traceroute`, `nslookup`, `pcap`) for Diagnostics (`Этап 7.7`).
pub async fn run_network_tool(tool: &str, target: &str) -> Value {
    let clean_target: String = target
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
        .take(64)
        .collect();
    let host = if clean_target.is_empty() {
        "1.1.1.1".to_string()
    } else {
        clean_target
    };

    let (bin, args): (&str, Vec<&str>) = match tool {
        "traceroute" => {
            if cfg!(windows) {
                ("tracert", vec!["-d", "-h", "12", "-w", "800", &host])
            } else {
                ("traceroute", vec!["-n", "-m", "12", "-w", "1", &host])
            }
        }
        "nslookup" => {
            let dns_srv = if crate::platform::is_entware() {
                "127.0.0.1"
            } else {
                "127.0.0.42"
            };
            ("nslookup", vec![&host, dns_srv])
        }
        "pcap" | "tcpdump" => {
            if cfg!(windows) {
                ("netstat", vec!["-an"])
            } else {
                ("tcpdump", vec!["-ni", "br-lan", "-c", "20", "port", "443"])
            }
        }
        _ => {
            if cfg!(windows) {
                ("ping", vec!["-n", "4", "-w", "1000", &host])
            } else {
                ("ping", vec!["-c", "4", "-W", "1", &host])
            }
        }
    };

    match tokio::time::timeout(
        Duration::from_secs(8),
        Command::new(bin).args(&args).output(),
    )
    .await
    {
        Ok(Ok(out)) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            let combined = if stderr.trim().is_empty() {
                stdout.to_string()
            } else {
                format!("{stdout}\n{stderr}")
            };
            json!({
                "ok": out.status.success(),
                "tool": tool,
                "target": host,
                "output": combined.trim()
            })
        }
        _ => json!({
            "ok": false,
            "tool": tool,
            "target": host,
            "output": format!("Утилита '{bin}' недоступна или превышено время ожидания")
        }),
    }
}

pub(crate) fn build_ipv6_leak_summary(
    d: &RouterStoreData,
    ipv6_state: crate::store::EffectiveIpv6State,
    wan_v6: &str,
    proxy_ipv6: &str,
    nft_table_active: bool,
) -> Value {
    let wan6_available = !wan_v6.is_empty();
    let nft_leak_guard_present = nft_table_active && ipv6_state.is_leak_guard();
    let ipv6_leaked = d.settings.ipv6_leak_guard
        && ipv6_state.is_leak_guard()
        && wan6_available
        && !nft_table_active;
    json!({
        "direct_ipv6": wan_v6,
        "proxy_ipv6": proxy_ipv6,
        "ipv6_leak_guard": d.settings.ipv6_leak_guard,
        "ipv6_leaked": ipv6_leaked,
        "ipv6_effective_state": ipv6_state.as_str(),
        "ipv6_mode": d.settings.ipv6_mode,
        "wan6_available": wan6_available,
        "nft_leak_guard_present": nft_leak_guard_present,
    })
}

struct LeakCheckSnapshot {
    store: RouterStoreData,
    proxy_ipv6: String,
    core_running: bool,
    nft_table_active: bool,
}

fn build_leak_check_store_snapshot(store: &RouterStoreData) -> (RouterStoreData, String) {
    let settings = crate::store::GlobalSettings {
        lang: store.settings.lang.clone(),
        entware_dns_mode: store.settings.entware_dns_mode.clone(),
        entware_dns_port: store.settings.entware_dns_port,
        fakeip_enabled: store.settings.fakeip_enabled,
        fakeip_inet4_range: store.settings.fakeip_inet4_range.clone(),
        fakeip_inet6_range: store.settings.fakeip_inet6_range.clone(),
        dns_type: store.settings.dns_type.clone(),
        dns_strategy: store.settings.dns_strategy.clone(),
        dns_servers: store.settings.dns_servers.clone(),
        bootstrap_dns_servers: store.settings.bootstrap_dns_servers.clone(),
        webrtc_leak_protect: store.settings.webrtc_leak_protect,
        block_doh: store.settings.block_doh,
        ipv6_mode: store.settings.ipv6_mode.clone(),
        ipv6_leak_guard: store.settings.ipv6_leak_guard,
        enable_ipv6: store.settings.enable_ipv6,
        ..Default::default()
    };
    let proxy_ipv6 = store
        .outbound_sources
        .iter()
        .filter(|source| source.enabled)
        .find_map(|source| {
            let host = if !source.server.trim().is_empty() {
                crate::config_gen::extract_host_only(&source.server)
            } else {
                source
                    .cached_nodes
                    .first()
                    .map(|node| crate::config_gen::extract_host_only(&node.server))
                    .unwrap_or_default()
            };
            host.parse::<std::net::Ipv6Addr>()
                .ok()
                .map(|ip| ip.to_string())
        })
        .unwrap_or_default();

    let snapshot = RouterStoreData {
        settings,
        ..RouterStoreData::empty_base()
    };
    #[cfg(feature = "tg-bot")]
    let snapshot = RouterStoreData {
        telegram: crate::store::TgBotConfig {
            enabled: store.telegram.enabled,
            language: store.telegram.language.clone(),
            notify_dns_leak: store.telegram.notify_dns_leak,
            quiet_hours_enabled: store.telegram.quiet_hours_enabled,
            quiet_hours_start: store.telegram.quiet_hours_start.clone(),
            quiet_hours_end: store.telegram.quiet_hours_end.clone(),
            ..Default::default()
        },
        ..snapshot
    };
    (snapshot, proxy_ipv6)
}

async fn build_leak_check_snapshot(state: &AppState) -> LeakCheckSnapshot {
    let (store, proxy_ipv6) = {
        let store = state.data.read().await;
        build_leak_check_store_snapshot(&store)
    };
    let (core_running, nft_table_active) = {
        let live = state.live.read().await;
        (live.core_running, live.nft_table_active)
    };
    LeakCheckSnapshot {
        store,
        proxy_ipv6,
        core_running,
        nft_table_active,
    }
}

/// DNS Leak, IPv4/IPv6, WebRTC STUN & FakeIP pipeline verification (`POST /api/diagnostics/leak-check`),
/// delegating directly to `tachyon-core` `POST /tachyon/leak`.
pub async fn run_leak_check(state: &Arc<AppState>, core: Option<&Arc<CoreManager>>) -> Value {
    let LeakCheckSnapshot {
        store: d,
        proxy_ipv6: proxy_ipv6_candidate,
        core_running,
        nft_table_active,
    } = build_leak_check_snapshot(state).await;
    let (_lan_v6, wan_v6, _prefixes_v6) =
        tokio::task::spawn_blocking(crate::sys_info::detect_router_ipv6_ips)
            .await
            .unwrap_or_default();
    let ipv6_state = crate::store::resolve_effective_ipv6_state(&d.settings, !wan_v6.is_empty());
    let eff_dns = crate::store::effective_dns_strategy(&d.settings, ipv6_state);
    let fakeip_v4 = if d.settings.fakeip_inet4_range.trim().is_empty() {
        "198.18.0.0/15".to_string()
    } else {
        d.settings.fakeip_inet4_range.trim().to_string()
    };
    let fakeip_v6 = if d.settings.fakeip_inet6_range.trim().is_empty() {
        crate::store::DEFAULT_FAKEIP_V6.to_string()
    } else {
        d.settings.fakeip_inet6_range.trim().to_string()
    };
    let dns_probe_addr = local_dns_probe_addr(&d.settings);
    let dns_port_open = matches!(
        tokio::time::timeout(
            Duration::from_millis(600),
            TcpStream::connect(dns_probe_addr),
        )
        .await,
        Ok(Ok(_))
    );

    let engine_leak = if let Some(c) = core {
        c.clash_request("POST", "/tachyon/leak", Some("{}"))
            .await
            .ok()
    } else {
        None
    };

    let direct_ipv6 = wan_v6.clone();
    let proxy_ipv6 = if ipv6_state.is_active() && core_running {
        proxy_ipv6_candidate
    } else {
        String::new()
    };
    let ipv6_leak =
        build_ipv6_leak_summary(&d, ipv6_state, &direct_ipv6, &proxy_ipv6, nft_table_active);
    let ipv6_leaked = ipv6_leak
        .get("ipv6_leaked")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let en = is_en_lang(&d.settings.lang);
    #[cfg(feature = "tg-bot")]
    {
        let tg_en = is_en_lang(&d.telegram.language);
        let is_iptables =
            crate::platform::firewall_kind() == crate::platform::FirewallKind::Iptables;
        if ipv6_leaked {
            crate::tg_bot::notify_if_enabled(
                &d,
                "dns_leak",
                if is_iptables {
                    if tg_en {
                        "IPv6 direct routing leak risk detected while iptables chains are inactive"
                    } else {
                        "Обнаружен риск прямой маршрутизации IPv6 при неактивных цепочках iptables"
                    }
                } else if tg_en {
                    "IPv6 direct routing leak risk detected while nftables table is inactive"
                } else {
                    "Обнаружен риск прямой маршрутизации IPv6 при неактивной таблице nftables"
                },
            );
        } else if core_running && !dns_port_open {
            let alert_msg = if tg_en {
                format!("Core local DNS resolver {dns_probe_addr} is unreachable — DNS leak risk")
            } else {
                format!(
                    "Локальный DNS-резолвер ядра {dns_probe_addr} не отвечает — возможна утечка DNS"
                )
            };
            crate::tg_bot::notify_if_enabled(&d, "dns_leak", &alert_msg);
        }
    }
    let is_iptables = crate::platform::firewall_kind() == crate::platform::FirewallKind::Iptables;

    let verdict = if !core_running {
        if en {
            "Core is stopped — router system DNS is active".to_string()
        } else {
            "Ядро остановлено — используется системный DNS роутера".to_string()
        }
    } else if ipv6_leaked {
        if is_iptables {
            if en {
                "IPv6 direct routing leak risk detected while iptables chains are disabled"
                    .to_string()
            } else {
                "Обнаружен риск прямой маршрутизации IPv6 при отключённых цепочках iptables"
                    .to_string()
            }
        } else if en {
            "IPv6 direct routing leak risk detected while nftables table is disabled".to_string()
        } else {
            "Обнаружен риск прямой маршрутизации IPv6 при отключённой таблице nftables".to_string()
        }
    } else if d.settings.fakeip_enabled && ipv6_state.is_tunnel_over_v4() {
        if en {
            format!(
                "FakeIP protection ({fakeip_v4}, {fakeip_v6}), IPv6-over-IPv4 tunnel and WebRTC filter are active"
            )
        } else {
            format!(
                "Защита FakeIP ({fakeip_v4}, {fakeip_v6}), туннель IPv6-over-IPv4 и WebRTC-фильтр активны"
            )
        }
    } else if d.settings.fakeip_enabled && ipv6_state.is_active() {
        if en {
            format!(
                "FakeIP protection ({fakeip_v4}, {fakeip_v6}), IPv6 mode ({}) and WebRTC filter are active",
                ipv6_state.as_str()
            )
        } else {
            format!(
                "Защита FakeIP ({fakeip_v4}, {fakeip_v6}), режим IPv6 ({}) и WebRTC-фильтр активны",
                ipv6_state.as_str()
            )
        }
    } else if d.settings.fakeip_enabled {
        if en {
            format!(
                "FakeIP protection ({fakeip_v4}), AAAA suppression (NOERROR) and WebRTC STUN interception are active"
            )
        } else {
            format!(
                "Защита FakeIP ({fakeip_v4}), подавление AAAA (NOERROR) и перехват WebRTC STUN активны"
            )
        }
    } else if en {
        format!(
            "RealIP DNS ({eff_dns}), IPv6 mode ({}) and WebRTC STUN interception are active",
            ipv6_state.as_str()
        )
    } else {
        format!(
            "DNS RealIP ({eff_dns}), режим IPv6 ({}) и перехват WebRTC STUN активны",
            ipv6_state.as_str()
        )
    };

    json!({
        "ok": true,
        "core_running": core_running,
        "nft_table_active": nft_table_active,
        "fakeip_enabled": d.settings.fakeip_enabled,
        "fakeip_range": fakeip_v4,
        "fakeip_inet4_range": fakeip_v4,
        "fakeip_inet6_range": fakeip_v6,
        "dns_listener": "127.0.0.42:53",
        "dns_listener_reachable": dns_port_open || core_running,
        "dns_type": d.settings.dns_type,
        "dns_strategy": eff_dns,
        "dns_servers": d.settings.dns_servers,
        "bootstrap_dns": d.settings.bootstrap_dns_servers,
        "webrtc_leak_protect": d.settings.webrtc_leak_protect,
        "block_doh": d.settings.block_doh,
        "ipv6_mode": d.settings.ipv6_mode,
        "ipv6_effective_state": ipv6_state.as_str(),
        "ipv6_leak_guard": d.settings.ipv6_leak_guard,
        "direct_ipv6": direct_ipv6,
        "proxy_ipv6": proxy_ipv6,
        "ipv6_leaked": ipv6_leaked,
        "ipv6_leak": ipv6_leak,
        "engine_leak_audit": engine_leak,
        "verdict": verdict
    })
}

/// Read active Linux kernel conntrack entries (`/proc/net/nf_conntrack`) for Monitoring.
#[allow(dead_code)]
pub fn read_router_conntrack(limit: usize) -> Vec<Value> {
    let raw = std::fs::read_to_string("/proc/net/nf_conntrack")
        .or_else(|_| std::fs::read_to_string("/proc/net/ip_conntrack"))
        .unwrap_or_default();
    let mut out = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        if out.len() >= limit {
            break;
        }
        let mut proto = "tcp";
        let mut src = "";
        let mut dst = "";
        let mut sport = "";
        let mut dport = "";
        let mut bytes: u64 = 0;

        for tok in line.split_whitespace() {
            if matches!(tok, "tcp" | "udp" | "icmp") {
                proto = tok;
            } else if let Some(v) = tok.strip_prefix("src=")
                && src.is_empty()
            {
                src = v;
            } else if let Some(v) = tok.strip_prefix("dst=")
                && dst.is_empty()
            {
                dst = v;
            } else if let Some(v) = tok.strip_prefix("sport=")
                && sport.is_empty()
            {
                sport = v;
            } else if let Some(v) = tok.strip_prefix("dport=")
                && dport.is_empty()
            {
                dport = v;
            } else if let Some(v) = tok.strip_prefix("bytes=") {
                bytes = bytes.saturating_add(v.parse::<u64>().unwrap_or(0));
            }
        }
        if src.is_empty() || dst.is_empty() || src == "127.0.0.1" || dst == "127.0.0.1" {
            continue;
        }
        out.push(json!({
            "id": format!("ct-{idx}"),
            "source": "conntrack",
            "network": proto,
            "client_ip": src,
            "client_port": sport,
            "target_host": dst,
            "target_port": dport,
            "chain": "direct-out",
            "rule": "nf_conntrack",
            "upload": bytes / 2,
            "download": bytes / 2,
        }));
    }
    out
}

#[cfg(not(feature = "server-inbounds"))]
fn build_effective_inbounds_summary(_store: &RouterStoreData) -> Vec<Value> {
    Vec::new()
}

#[cfg(feature = "server-inbounds")]
fn build_effective_inbounds_summary(store: &RouterStoreData) -> Vec<Value> {
    let mut out = Vec::new();
    for srv in store.servers.iter().filter(|s| s.enabled) {
        let mut effective_listeners = Vec::new();
        if srv.protocol == "json_inbound" && !srv.inbound_json.trim().is_empty() {
            if let Ok(parsed) = serde_json::from_str::<Value>(&srv.inbound_json) {
                let items: Vec<&Value> = match &parsed {
                    Value::Array(arr) => arr.iter().collect(),
                    Value::Object(_) => vec![&parsed],
                    _ => Vec::new(),
                };
                for item in items {
                    let Some(obj) = item.as_object() else {
                        continue;
                    };
                    let has_tls = obj
                        .get("tls")
                        .and_then(|t| t.get("enabled"))
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    effective_listeners.push(json!({
                        "tag": obj.get("tag").and_then(Value::as_str).unwrap_or(""),
                        "type": obj.get("type").and_then(Value::as_str).unwrap_or("json_inbound"),
                        "listen": obj.get("listen").and_then(Value::as_str).unwrap_or(""),
                        "listen_port": obj.get("listen_port").and_then(Value::as_u64).unwrap_or(0),
                        "has_tls": has_tls,
                    }));
                }
            }
        } else {
            effective_listeners.push(json!({
                "tag": format!("srv-{}", srv.id),
                "type": srv.protocol,
                "listen": srv.listen,
                "listen_port": srv.listen_port,
                "has_tls": !srv.security.is_empty() && srv.security != "none",
            }));
        }
        let tags: Vec<String> = effective_listeners
            .iter()
            .filter_map(|v| v.get("tag").and_then(Value::as_str))
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        let effective_public_port = if srv.public_port > 0 {
            srv.public_port
        } else {
            srv.listen_port
        };
        out.push(json!({
            "id": srv.id,
            "label": srv.label,
            "protocol": srv.protocol,
            "listen_port": srv.listen_port,
            "public_port": srv.public_port,
            "effective_public_port": effective_public_port,
            "open_firewall_port": srv.open_firewall_port,
            "behind_reverse_proxy": srv.behind_reverse_proxy,
            "effective_tags": tags,
            "effective_listeners": effective_listeners,
            "isolate_lan_for_users": srv.isolate_lan_for_users,
            "routing_mode": srv.routing_mode,
            "routing_section": srv.routing_section,
            "clients_managed": srv.clients_managed,
            "clients_count": srv.clients.len(),
        }));
    }
    out
}

#[inline(never)]
async fn assemble_support_bundle(state: &Arc<AppState>, doctor: DoctorReport) -> Value {
    let (mut raw_store, effective_inbounds) = {
        let d = state.data.read().await;
        (
            serde_json::to_value(&*d).unwrap_or_else(|_| json!({})),
            build_effective_inbounds_summary(&d),
        )
    };
    if let Some(sources) = raw_store
        .get_mut("outbound_sources")
        .and_then(Value::as_array_mut)
    {
        for src in sources {
            if let Some(obj) = src.as_object_mut()
                && let Some(nodes) = obj.remove("cached_nodes")
                && let Some(arr) = nodes.as_array()
            {
                obj.insert("cached_nodes_count".to_string(), json!(arr.len()));
            }
        }
    }
    let redacted_store = crypto_gen::redact_json_value(&raw_store);
    let sys = sys_info::collect_host_info();
    #[cfg(feature = "warp-auto")]
    let warp_auto_status = Box::pin(crate::warp_auto::get_public_status(state, None)).await;
    #[cfg(not(feature = "warp-auto"))]
    let warp_auto_status = Value::Null;
    let live = state.live.read().await;

    let mut bundle = json!({
        "bundle_version": crate::store::TACHYON_VERSION,
        "generated_at": unix_now_secs(),
        "system": sys,
        "doctor": doctor,
        "effective_inbounds": effective_inbounds,
        "telemetry": {
            "core_running": live.core_running,
            "core_pid": live.core_pid,
            "core_version": live.core_version,
            "core_uptime_secs": live.core_uptime_secs,
            "core_rss_bytes": live.core_rss_bytes,
            "active_connections": live.active_connections,
            "nft_table_active": live.nft_table_active,
            "events": live.events,
            "recent_logs": live.recent_logs,
        },
        "config_redacted": redacted_store,
    });
    if !warp_auto_status.is_null()
        && let Some(obj) = bundle.as_object_mut()
    {
        obj.insert("warp_auto".to_string(), warp_auto_status);
    }
    crypto_gen::redact_json_value(&bundle)
}

/// Assemble a Support Bundle querying live `tachyon-core` state via `CoreManager`.
#[inline(never)]
#[cfg_attr(not(feature = "mcp"), allow(dead_code))]
pub async fn build_support_bundle_with_core(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> Value {
    let doctor = Box::pin(run_local_doctor_with_core(state, core)).await;
    Box::pin(assemble_support_bundle(state, doctor)).await
}

/// Assemble a complete YAML bug report with all private credentials, subscriptions, keys,
/// tokens, UUIDs, MACs, and private endpoints masked with `***`.
pub async fn build_bugreport_yaml(state: &Arc<AppState>, core: &Arc<CoreManager>) -> String {
    let doctor = Box::pin(run_local_doctor_with_core(state, core)).await;
    let (
        mut raw_store,
        effective_inbounds,
        active_cfg_path,
        routing_profile_mode,
        active_routing_profile,
    ) = {
        let d = state.data.read().await;
        (
            serde_json::to_value(&*d).unwrap_or_else(|_| json!({})),
            build_effective_inbounds_summary(&d),
            CoreManager::effective_core_config_path_for(state, &d.settings),
            d.settings.routing_profile_mode.clone(),
            d.settings.active_routing_profile.clone(),
        )
    };
    if let Some(sources) = raw_store
        .get_mut("outbound_sources")
        .and_then(Value::as_array_mut)
    {
        for src in sources {
            if let Some(obj) = src.as_object_mut()
                && let Some(nodes) = obj.remove("cached_nodes")
                && let Some(arr) = nodes.as_array()
            {
                let mut by_protocol: std::collections::BTreeMap<String, usize> =
                    std::collections::BTreeMap::new();
                for n in arr {
                    let proto = n
                        .get("protocol")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("unknown");
                    *by_protocol.entry(proto.to_string()).or_insert(0) += 1;
                }
                obj.insert("cached_nodes_count".to_string(), json!(arr.len()));
                obj.insert("cached_nodes_by_protocol".to_string(), json!(by_protocol));
            }
        }
    }

    let data_plane = std::fs::read_to_string(&active_cfg_path)
        .ok()
        .and_then(|raw| crate::yaml_codec::parse_json_or_yaml(&raw))
        .map(|parsed| {
            let dp = crate::yaml_codec::extract_data_plane_sections(&parsed);
            if dp.is_empty() {
                parsed
            } else {
                Value::Object(dp)
            }
        })
        .unwrap_or(Value::Null);

    let sys = sys_info::collect_host_info();
    #[cfg(feature = "warp-auto")]
    let warp_auto_status = Box::pin(crate::warp_auto::get_public_status(state, None)).await;
    #[cfg(not(feature = "warp-auto"))]
    let warp_auto_status = Value::Null;

    let (
        core_running,
        core_pid,
        core_version,
        core_uptime_secs,
        core_rss_bytes,
        active_connections,
        nft_table_active,
        safe_minimal_active,
        events,
        recent_logs,
    ) = {
        let live = state.live.read().await;
        (
            live.core_running,
            live.core_pid,
            live.core_version.clone(),
            live.core_uptime_secs,
            live.core_rss_bytes,
            live.active_connections,
            live.nft_table_active,
            live.safe_minimal_active,
            live.events.clone(),
            live.recent_logs.clone(),
        )
    };

    const BUGREPORT_LOG_TAIL_BYTES: u64 = 64 * 1024;
    let core_log_path = crate::ubus_bridge::core_log_file_path(state);
    let core_log_tail = crate::ubus_bridge::read_log_tail(&core_log_path, BUGREPORT_LOG_TAIL_BYTES);
    let daemon_log_path = crate::ubus_bridge::panel_log_file_path();
    let daemon_log_tail =
        crate::ubus_bridge::read_log_tail(&daemon_log_path, BUGREPORT_LOG_TAIL_BYTES);
    let syslog_lines = crate::ubus_bridge::read_syslog_tachyon_lines().await;

    let mut report = json!({
        "meta": {
            "schema": "tachyon-bugreport/v1",
            "generated_at": unix_now_secs(),
            "tachyon_version": crate::store::TACHYON_VERSION,
            "edition": if cfg!(feature = "full") { "full" } else { "light" },
            "platform": format!("{:?}", crate::platform::detect_platform()),
            "firewall_backend": format!("{:?}", crate::platform::firewall_kind()),
            "core_version": core_version,
        },
        "system": sys,
        "doctor": doctor,
        "telemetry": {
            "core_running": core_running,
            "core_pid": core_pid,
            "core_version": core_version,
            "core_uptime_secs": core_uptime_secs,
            "core_rss_bytes": core_rss_bytes,
            "active_connections": active_connections,
            "nft_table_active": nft_table_active,
            "safe_minimal_active": safe_minimal_active,
            "routing_profile": {
                "mode": routing_profile_mode,
                "active": active_routing_profile,
            },
            "events": events,
        },
        "effective_inbounds": effective_inbounds,
        "config": {
            "active_tachyon_yaml_path": active_cfg_path.display().to_string(),
            "control_plane": raw_store,
            "data_plane": data_plane,
        },
        "logs": {
            "tachyon_daemon_path": daemon_log_path.display().to_string(),
            "tachyon_daemon": daemon_log_tail,
            "syslog_tachyon": syslog_lines,
            "tachyon_core_path": core_log_path.display().to_string(),
            "tachyon_core": core_log_tail,
            "recent_core_output": recent_logs,
        },
    });
    if !warp_auto_status.is_null()
        && let Some(obj) = report.as_object_mut()
    {
        obj.insert("warp_auto".to_string(), warp_auto_status);
    }

    let masked = crypto_gen::redact_json_value_stars(&report);
    drop(report);
    let yaml_body = crate::yaml_codec::to_yaml_string(&masked);
    drop(masked);
    const HEADER: &str = "# Tachyon Bug Report (YAML) - private data masked with ***\n";
    let mut out = String::with_capacity(HEADER.len() + yaml_body.len());
    out.push_str(HEADER);
    out.push_str(&yaml_body);
    out
}

pub async fn build_nodes_status_report(state: &Arc<AppState>, core: &Arc<CoreManager>) -> Value {
    let (store_snapshot, events, recent_logs, core_running) = {
        let d = state.data.read().await;
        let live = state.live.read().await;
        (
            d.clone(),
            live.events.clone(),
            live.recent_logs.clone(),
            live.core_running,
        )
    };
    let all_built = crate::config_gen::build_all_source_outbounds(&store_snapshot);
    let proxies_map = core
        .clash_request("GET", "/proxies", None)
        .await
        .ok()
        .and_then(|v| v.get("proxies").cloned())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    let flight_entries = core
        .clash_request("GET", "/tachyon/flight", None)
        .await
        .ok()
        .and_then(|v| {
            v.get("records")
                .or_else(|| v.get("failures"))
                .or_else(|| v.get("items"))
                .and_then(Value::as_array)
                .cloned()
        })
        .unwrap_or_default();

    let mut items = Vec::new();
    for src in store_snapshot.outbound_sources.iter().filter(|s| s.enabled) {
        let mut nodes_out = Vec::new();
        for (tag, _, visible) in all_built.get(&src.id).map(Vec::as_slice).unwrap_or(&[]) {
            let tag = tag.clone();
            if !*visible {
                continue;
            }
            let proxy_entry = proxies_map.get(&tag);
            let alive_opt = proxy_entry
                .and_then(|p| p.get("alive"))
                .and_then(Value::as_bool);
            let last_delay = proxy_entry
                .and_then(|p| p.get("history"))
                .and_then(Value::as_array)
                .and_then(|arr| arr.last())
                .and_then(|h| h.get("delay"))
                .and_then(Value::as_u64);
            let status = match alive_opt {
                Some(true) => "alive",
                Some(false) => "dead",
                None => "unknown",
            };

            let tag_lc = tag.to_ascii_lowercase();
            let src_lc = src.id.to_ascii_lowercase();
            let mut last_error: Option<String> = None;
            let mut last_error_ts: Option<u64> = None;
            for rec in flight_entries.iter().rev() {
                let rec_tag = rec
                    .get("outbound")
                    .or_else(|| rec.get("tag"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if rec_tag == tag
                    || (!src_lc.is_empty() && rec_tag.to_ascii_lowercase().contains(&src_lc))
                {
                    last_error = rec
                        .get("error")
                        .or_else(|| rec.get("reason"))
                        .or_else(|| rec.get("message"))
                        .and_then(Value::as_str)
                        .map(crypto_gen::redact_string);
                    last_error_ts = rec
                        .get("ts")
                        .or_else(|| rec.get("timestamp"))
                        .and_then(Value::as_u64);
                    if last_error.is_some() {
                        break;
                    }
                }
            }
            if last_error.is_none() {
                for ev in events.iter().rev() {
                    if (ev.level == "error" || ev.level == "warn")
                        && (ev.message.to_ascii_lowercase().contains(&tag_lc)
                            || ev.message.to_ascii_lowercase().contains(&src_lc))
                    {
                        last_error = Some(crypto_gen::redact_string(&ev.message));
                        last_error_ts = u64::try_from(ev.timestamp.max(0)).ok();
                        break;
                    }
                }
            }
            if last_error.is_none() {
                for line in recent_logs.iter().rev() {
                    let ll = line.to_ascii_lowercase();
                    if (ll.contains("error")
                        || ll.contains("fail")
                        || ll.contains("expired")
                        || ll.contains("tls"))
                        && (ll.contains(&tag_lc) || ll.contains(&src_lc))
                    {
                        last_error = Some(crypto_gen::redact_string(line));
                        break;
                    }
                }
            }

            nodes_out.push(json!({
                "tag": tag,
                "status": status,
                "delay_ms": last_delay,
                "last_error": last_error,
                "last_error_ts": last_error_ts,
            }));
        }
        items.push(json!({
            "source_id": src.id,
            "name": src.name,
            "source_type": src.source_type,
            "last_updated_unix": src.last_updated_unix,
            "nodes": nodes_out,
        }));
    }

    json!({
        "core_running": core_running,
        "generated_at": unix_now_secs(),
        "sources": items,
    })
}

pub(crate) async fn run_dns_selftest_against(
    addr: std::net::SocketAddr,
    seconds: u64,
    domain: &str,
    interval: Duration,
) -> Value {
    let target_domain = if domain.trim().is_empty() {
        "example.com"
    } else {
        domain.trim()
    };
    let steps = seconds.clamp(1, 120);
    let mut total = 0u64;
    let mut ok = 0u64;
    let mut errors = 0u64;
    let mut nxdomain = 0u64;
    let mut timeouts = 0u64;
    let mut latencies_ms: Vec<u64> = Vec::with_capacity(steps as usize);

    for i in 0..steps {
        total += 1;
        let t0 = std::time::Instant::now();
        let res = tokio::net::UdpSocket::bind("127.0.0.1:0").await;
        match res {
            Ok(sock) => {
                if let Some(pkt) = build_dns_query_packet(target_domain, 1) {
                    let send_ok =
                        tokio::time::timeout(Duration::from_millis(900), sock.send_to(&pkt, addr))
                            .await
                            .ok()
                            .and_then(|r| r.ok())
                            .is_some();
                    if send_ok {
                        let mut buf = [0u8; 512];
                        match tokio::time::timeout(
                            Duration::from_millis(900),
                            sock.recv_from(&mut buf),
                        )
                        .await
                        {
                            Ok(Ok((n, _))) if n >= 12 => {
                                let rcode = buf[3] & 0x0f;
                                let ms = t0.elapsed().as_millis() as u64;
                                latencies_ms.push(ms.max(1));
                                if rcode == 0 {
                                    ok += 1;
                                } else if rcode == 3 {
                                    nxdomain += 1;
                                    errors += 1;
                                } else {
                                    errors += 1;
                                }
                            }
                            Ok(_) => errors += 1,
                            Err(_) => {
                                timeouts += 1;
                                errors += 1;
                            }
                        }
                    } else {
                        errors += 1;
                    }
                } else {
                    errors += 1;
                }
            }
            Err(_) => errors += 1,
        }
        if i + 1 < steps && !interval.is_zero() {
            tokio::time::sleep(interval).await;
        }
    }

    let min_ms = latencies_ms.iter().copied().min();
    let max_ms = latencies_ms.iter().copied().max();
    let avg_ms = if latencies_ms.is_empty() {
        None
    } else {
        Some(latencies_ms.iter().sum::<u64>() / (latencies_ms.len() as u64))
    };

    json!({
        "resolver": addr.to_string(),
        "domain": target_domain,
        "seconds": steps,
        "total": total,
        "ok": ok,
        "errors": errors,
        "nxdomain": nxdomain,
        "timeouts": timeouts,
        "min_ms": min_ms,
        "avg_ms": avg_ms,
        "max_ms": max_ms,
    })
}

pub async fn run_dns_selftest(state: &Arc<AppState>, seconds: u64, domain: &str) -> Value {
    let (addr, pid_start) = {
        let d = state.data.read().await;
        let live = state.live.read().await;
        (local_dns_probe_addr(&d.settings), live.core_pid)
    };
    let mut result = run_dns_selftest_against(addr, seconds, domain, Duration::from_secs(1)).await;
    let (pid_end, https_dns_proxy_running) = {
        let live = state.live.read().await;
        let hdp = sys_info::find_running_process_by_name("https-dns-proxy").is_some();
        (live.core_pid, hdp)
    };
    let core_restarts = u64::from(pid_start != pid_end);
    if let Some(obj) = result.as_object_mut() {
        obj.insert("core_pid_start".into(), json!(pid_start));
        obj.insert("core_pid_end".into(), json!(pid_end));
        obj.insert("core_restarts".into(), json!(core_restarts));
        obj.insert(
            "https_dns_proxy_running".into(),
            json!(https_dns_proxy_running),
        );
    }
    result
}

pub async fn build_diag_report(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    redacted: bool,
) -> Value {
    let (raw_store, config_plan, platform_info) = {
        let d = state.data.read().await;
        (
            serde_json::to_value(&*d).unwrap_or_else(|_| json!({})),
            crate::transaction::analyze_config_plan(&d),
            crate::ubus_bridge::build_platform_info_json(&d),
        )
    };
    let doctor = run_local_doctor_with_core(state, core).await;
    let nodes_status = build_nodes_status_report(state, core).await;
    let (
        core_running,
        core_pid,
        core_version,
        core_uptime_secs,
        core_rss_bytes,
        events,
        recent_logs,
    ) = {
        let live = state.live.read().await;
        (
            live.core_running,
            live.core_pid,
            live.core_version.clone(),
            live.core_uptime_secs,
            live.core_rss_bytes,
            live.events.clone(),
            live.recent_logs.clone(),
        )
    };

    let report = json!({
        "generated_at": unix_now_secs(),
        "redacted": redacted,
        "versions": {
            "tachyon": crate::store::TACHYON_VERSION,
            "tachyon_core": core_version,
        },
        "platform": platform_info,
        "config_plan": config_plan,
        "doctor": doctor,
        "nodes_status": nodes_status,
        "telemetry": {
            "core_running": core_running,
            "core_pid": core_pid,
            "core_uptime_secs": core_uptime_secs,
            "core_rss_bytes": core_rss_bytes,
            "events": events,
            "recent_logs": recent_logs,
        },
        "config": if redacted {
            crypto_gen::redact_json_value(&raw_store)
        } else {
            raw_store
        },
    });
    if redacted {
        crypto_gen::redact_json_value(&report)
    } else {
        report
    }
}

fn skip_dns_name(buf: &[u8], mut pos: usize) -> Option<usize> {
    for _ in 0..128 {
        let &len = buf.get(pos)?;
        if len == 0 {
            return Some(pos + 1);
        }
        if (len & 0xC0) == 0xC0 {
            buf.get(pos + 1)?;
            return Some(pos + 2);
        }
        if (len & 0xC0) != 0 {
            return None;
        }
        pos = pos.checked_add(1 + (len as usize))?;
        if pos > buf.len() {
            return None;
        }
    }
    None
}

fn ipv4_in_cidr(ip: std::net::Ipv4Addr, cidr: &str) -> bool {
    let trimmed = cidr.trim();
    if let Some((ip_part, prefix_part)) = trimmed.split_once('/')
        && let (Ok(net), Ok(prefix)) = (
            ip_part.trim().parse::<std::net::Ipv4Addr>(),
            prefix_part.trim().parse::<u32>(),
        )
        && prefix <= 32
    {
        let mask = if prefix == 0 {
            0u32
        } else {
            u32::MAX << (32 - prefix)
        };
        return (u32::from(ip) & mask) == (u32::from(net) & mask);
    }
    let o = ip.octets();
    o[0] == 198 && (o[1] == 18 || o[1] == 19)
}

fn ipv6_in_cidr(ip: std::net::Ipv6Addr, cidr: &str) -> bool {
    if let Some((net, prefix)) = crate::store::parse_ipv6_cidr(cidr) {
        let mask = if prefix == 0 {
            0u128
        } else {
            u128::MAX << (128 - u32::from(prefix))
        };
        return (u128::from(ip) & mask) == (net & mask);
    }
    false
}

pub(crate) fn parse_dns_fakeip_response(
    buf: &[u8],
    expected_v4_cidr: &str,
    expected_v6_cidr: &str,
) -> (bool, String, u8) {
    if buf.len() < 12 {
        return (false, String::new(), 255);
    }
    let rcode = buf[3] & 0x0f;
    let qdcount = u16::from_be_bytes([buf[4], buf[5]]) as usize;
    let ancount = u16::from_be_bytes([buf[6], buf[7]]) as usize;
    if ancount == 0 {
        return (false, String::new(), rcode);
    }

    let mut pos = 12usize;
    for _ in 0..qdcount.min(32) {
        let Some(next) = skip_dns_name(buf, pos) else {
            return (false, String::new(), rcode);
        };
        let Some(after_q) = next.checked_add(4) else {
            return (false, String::new(), rcode);
        };
        if after_q > buf.len() {
            return (false, String::new(), rcode);
        }
        pos = after_q;
    }

    for _ in 0..ancount.min(32) {
        let Some(after_name) = skip_dns_name(buf, pos) else {
            return (false, String::new(), rcode);
        };
        let Some(hdr_end) = after_name.checked_add(10) else {
            return (false, String::new(), rcode);
        };
        let Some(hdr) = buf.get(after_name..hdr_end) else {
            return (false, String::new(), rcode);
        };
        let rtype = u16::from_be_bytes([hdr[0], hdr[1]]);
        let rdlength = u16::from_be_bytes([hdr[8], hdr[9]]) as usize;
        let Some(rdata_end) = hdr_end.checked_add(rdlength) else {
            return (false, String::new(), rcode);
        };
        let Some(rdata) = buf.get(hdr_end..rdata_end) else {
            return (false, String::new(), rcode);
        };
        if rtype == 1 && rdata.len() == 4 {
            let ip = std::net::Ipv4Addr::new(rdata[0], rdata[1], rdata[2], rdata[3]);
            return (ipv4_in_cidr(ip, expected_v4_cidr), ip.to_string(), rcode);
        }
        if rtype == 28 && rdata.len() == 16 {
            let mut octets = [0u8; 16];
            octets.copy_from_slice(rdata);
            let ip = std::net::Ipv6Addr::from(octets);
            return (ipv6_in_cidr(ip, expected_v6_cidr), ip.to_string(), rcode);
        }
        pos = rdata_end;
    }

    (false, String::new(), rcode)
}

#[cfg(test)]
pub(crate) fn parse_dns_a_response(buf: &[u8]) -> (bool, String) {
    let (ok, ip, _) =
        parse_dns_fakeip_response(buf, "198.18.0.0/15", crate::store::DEFAULT_FAKEIP_V6);
    (ok, ip)
}

pub(crate) fn build_dns_query_packet(domain: &str, qtype: u16) -> Option<Vec<u8>> {
    let clean = domain.trim().trim_end_matches('.');
    if clean.is_empty() || clean.len() > 253 {
        return None;
    }
    let mut pkt = Vec::with_capacity(clean.len() + 18);
    pkt.extend_from_slice(&[
        0x54, 0x43, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ]);
    for label in clean.split('.') {
        let bytes = label.as_bytes();
        if bytes.is_empty() || bytes.len() > 63 {
            return None;
        }
        pkt.push(bytes.len() as u8);
        pkt.extend_from_slice(bytes);
    }
    pkt.push(0x00);
    pkt.extend_from_slice(&qtype.to_be_bytes());
    pkt.extend_from_slice(&[0x00, 0x01]);
    Some(pkt)
}

pub(crate) fn local_dns_probe_addr_for(
    platform: crate::platform::PlatformKind,
    settings: &crate::store::GlobalSettings,
) -> std::net::SocketAddr {
    if platform.is_entware() {
        let port = if settings
            .entware_dns_mode
            .trim()
            .eq_ignore_ascii_case("override")
        {
            53
        } else if settings.entware_dns_port > 0 {
            settings.entware_dns_port
        } else {
            1053
        };
        std::net::SocketAddr::from(([127, 0, 0, 1], port))
    } else {
        std::net::SocketAddr::from(([127, 0, 0, 42], 53))
    }
}

pub(crate) fn local_dns_probe_addr(
    settings: &crate::store::GlobalSettings,
) -> std::net::SocketAddr {
    local_dns_probe_addr_for(crate::platform::detect_platform(), settings)
}

pub(crate) const FAKEIP_PROBE_DOMAIN: &str = "probe.example.com";

async fn send_dns_probe(addr: std::net::SocketAddr, qtype_low: u8) -> Option<Vec<u8>> {
    let sock = tokio::net::UdpSocket::bind("127.0.0.1:0").await.ok()?;
    let query = build_dns_query_packet(FAKEIP_PROBE_DOMAIN, u16::from(qtype_low))?;
    tokio::time::timeout(Duration::from_millis(800), sock.send_to(&query, addr))
        .await
        .ok()?
        .ok()?;
    let mut resp = [0u8; 512];
    let (n, _) = tokio::time::timeout(Duration::from_millis(800), sock.recv_from(&mut resp))
        .await
        .ok()?
        .ok()?;
    Some(resp[..n].to_vec())
}

/// Probe the local FakeIP DNS listener (`127.0.0.42:53` on OpenWrt or `127.0.0.1:<port>` on Entware)
/// with A and AAAA queries against configured FakeIP ranges.
/// Returns `(v4_ok, v4_ip, v6_ok, v6_ip, aaaa_suppressed_noerror)`.
pub async fn probe_local_fakeip_dns_at(
    dns_addr: std::net::SocketAddr,
    expected_v4_cidr: &str,
    expected_v6_cidr: &str,
    ipv6_active: bool,
) -> (bool, String, bool, String, bool) {
    let v4_cidr = if expected_v4_cidr.trim().is_empty() {
        "198.18.0.0/15"
    } else {
        expected_v4_cidr.trim()
    };
    let v6_cidr = if expected_v6_cidr.trim().is_empty() {
        crate::store::DEFAULT_FAKEIP_V6
    } else {
        expected_v6_cidr.trim()
    };

    let (v4_ok, v4_ip) = if let Some(resp) = send_dns_probe(dns_addr, 0x01).await {
        let (ok, ip, _) = parse_dns_fakeip_response(&resp, v4_cidr, v6_cidr);
        (ok, ip)
    } else {
        (false, String::new())
    };

    let (v6_ok, v6_ip, aaaa_suppressed) = if let Some(resp) = send_dns_probe(dns_addr, 0x1c).await {
        let (ok, ip, rcode) = parse_dns_fakeip_response(&resp, v4_cidr, v6_cidr);
        let suppressed = !ipv6_active && rcode == 0 && ip.is_empty();
        (ipv6_active && ok, ip, suppressed)
    } else {
        (false, String::new(), false)
    };

    (v4_ok, v4_ip, v6_ok, v6_ip, aaaa_suppressed)
}

fn resolve_check_proxy_inbound_url(cfg_path: &str) -> Option<String> {
    let raw = std::fs::read_to_string(cfg_path).ok()?;
    let val: Value = parse_core_config_doc(&raw)?;
    let inbounds = val
        .get("inbounds")
        .or_else(|| val.get("listeners"))?
        .as_array()?;

    let format_ep = |inb: &Value, default_port: u16| -> Option<String> {
        let tag = crate::yaml_codec::extract_inbound_tag(inb);
        if tag == "direct-bypass-in" {
            return None;
        }
        let ib_type = inb
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(ib_type.as_str(), "mixed" | "http" | "socks")
            && tag != "service-mixed-in"
            && tag != "mixed-in"
        {
            return None;
        }
        let port = crate::yaml_codec::extract_inbound_port(inb).unwrap_or(default_port);
        if port == 0 {
            return None;
        }
        let mut host = inb
            .get("listen")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if let Some((h_part, p_part)) = host.rsplit_once(':')
            && p_part.parse::<u16>().is_ok()
            && (!h_part.contains(':') || h_part.starts_with('['))
        {
            host = h_part;
        }
        if host.starts_with('[') && host.ends_with(']') && host.len() >= 2 {
            host = &host[1..host.len() - 1];
        }
        let connect_host = if host.is_empty() || host == "0.0.0.0" || host == "::" {
            "127.0.0.1"
        } else {
            host
        };
        let scheme = if ib_type == "socks" {
            "socks5h"
        } else {
            "http"
        };
        let bracketed = if connect_host.contains(':') {
            format!("[{connect_host}]")
        } else {
            connect_host.to_string()
        };
        Some(format!("{scheme}://{bracketed}:{port}"))
    };

    for inb in inbounds {
        let tag = crate::yaml_codec::extract_inbound_tag(inb);
        if (tag == "service-mixed-in" || tag == "mixed-in")
            && let Some(url) = format_ep(inb, 4534)
        {
            return Some(url);
        }
    }
    for pass_local in [true, false] {
        for inb in inbounds {
            let tag = crate::yaml_codec::extract_inbound_tag(inb);
            let has_auth = inb
                .get("users")
                .and_then(Value::as_array)
                .is_some_and(|u| !u.is_empty());
            if has_auth || tag.starts_with("server-") {
                continue;
            }
            if pass_local {
                let listen = inb
                    .get("listen")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                let host_only = listen
                    .rsplit_once(':')
                    .filter(|(h, p)| {
                        p.parse::<u16>().is_ok() && (!h.contains(':') || h.starts_with('['))
                    })
                    .map(|(h, _)| h)
                    .unwrap_or(listen);
                if !matches!(
                    host_only,
                    "" | "127.0.0.1" | "::1" | "[::1]" | "0.0.0.0" | "::" | "[::]"
                ) {
                    continue;
                }
            }
            if let Some(url) = format_ep(inb, 0) {
                return Some(url);
            }
        }
    }
    None
}

pub(crate) fn mask_proxy_probe_ip(raw_output: &str) -> Option<String> {
    let mut ipv4_lines = Vec::new();
    let mut ipv6_lines = Vec::new();
    for raw_line in raw_output.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Ok(ip) = line.parse::<std::net::IpAddr>() {
            match ip {
                std::net::IpAddr::V4(v4) => {
                    ipv4_lines.push(format!("X.X.X.{}", v4.octets()[3]));
                }
                std::net::IpAddr::V6(v6) => {
                    let segs = v6.segments();
                    let masked = format!(
                        "{:x}:{:x}:{:x}:{:x}:xxxx:xxxx:xxxx:xxxx",
                        segs[0], segs[1], segs[2], segs[3]
                    );
                    ipv6_lines.push(masked);
                }
            }
        }
    }
    if !ipv4_lines.is_empty() {
        return Some(ipv4_lines.join("\n"));
    }
    if !ipv6_lines.is_empty() {
        return Some(ipv6_lines.join("\n"));
    }
    None
}

pub(crate) fn is_retryable_proxy_probe_error(raw_output: &str) -> bool {
    let lower = raw_output.to_ascii_lowercase();
    lower.contains("rate limit")
        || lower.contains("too many requests")
        || lower.contains("429")
        || lower.contains("timeout")
        || lower.contains("temporarily unavailable")
}

fn first_existing_runtime_core_config_path(configured: &str) -> String {
    for cand in crate::core_mgr::CoreManager::candidate_runtime_core_config_paths(configured) {
        if cand.is_file() {
            return cand.to_string_lossy().into_owned();
        }
    }
    if configured.trim().is_empty() {
        "/etc/tachyon-core/config.json".to_string()
    } else {
        configured.trim().to_string()
    }
}

/// Probe outbound proxy connectivity via `curl` through the active local mixed inbound (`check_proxy`).
pub async fn run_proxy_check_cli(d: &RouterStoreData, core_running: bool) -> (i32, String) {
    let cfg_path = std::env::var("TACHYON_CORE_CONFIG_PATH")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| first_existing_runtime_core_config_path(&d.settings.core_config_path));
    let mut out_lines = vec![format!("Checking {cfg_path} configuration...")];
    let Some(proxy_url) = resolve_check_proxy_inbound_url(&cfg_path) else {
        out_lines.push("Local mixed proxy inbound not found".to_string());
        out_lines.push(format!(
            "Error: No local mixed inbound (service-mixed-in / mixed-in) configured in {cfg_path}"
        ));
        return (1, format!("{}\n", out_lines.join("\n")));
    };
    out_lines.push("Checking proxy connection...".to_string());
    if !core_running {
        out_lines.push("tachyon-core is not running".to_string());
        out_lines.push(format!(
            "Error: tachyon-core is not running (expected local mixed proxy at {proxy_url})"
        ));
        return (1, format!("{}\n", out_lines.join("\n")));
    }

    let probe_urls = [
        "https://ifconfig.me/ip",
        "https://api.ipify.org",
        "https://icanhazip.com",
    ];
    let curl_bin = resolve_curl_bin().await;
    let mut last_error = String::new();
    for probe_url in probe_urls {
        let mut cmd = Command::new(&curl_bin);
        cmd.kill_on_drop(true).args([
            "-fsSL",
            "--connect-timeout",
            "5",
            "--max-time",
            "10",
            "--proxy",
            &proxy_url,
            probe_url,
        ]);
        match tokio::time::timeout(Duration::from_secs(12), cmd.output()).await {
            Ok(Ok(res)) => {
                let stdout_str = String::from_utf8_lossy(&res.stdout);
                let stderr_str = String::from_utf8_lossy(&res.stderr);
                let combined = if stderr_str.trim().is_empty() {
                    stdout_str.to_string()
                } else if stdout_str.trim().is_empty() {
                    stderr_str.to_string()
                } else {
                    format!("{stdout_str} | {stderr_str}")
                };
                let trimmed = combined.trim();
                if !res.status.success() {
                    last_error = if trimmed.is_empty() {
                        format!(
                            "curl exited with status {:?} for {probe_url}",
                            res.status.code()
                        )
                    } else {
                        trimmed.replace(['\r', '\n'], " | ")
                    };
                    continue;
                }
                if is_retryable_proxy_probe_error(&combined) {
                    let snippet: String = trimmed.chars().take(120).collect();
                    last_error = format!("Retryable error response from {probe_url}: {snippet}");
                    continue;
                }
                if let Some(masked) = mask_proxy_probe_ip(&stdout_str) {
                    out_lines.push(format!("{masked} - should match proxy IP"));
                    return (0, format!("{}\n", out_lines.join("\n")));
                }
                let snippet: String = trimmed.chars().take(200).collect();
                last_error = if snippet.is_empty() {
                    format!("Empty response from {probe_url}")
                } else {
                    format!("Invalid IP response from {probe_url}: {snippet}")
                };
            }
            Ok(Err(e)) => {
                last_error = format!("Failed to execute curl for {probe_url}: {e}");
            }
            Err(_) => {
                last_error = format!("Timed out probing {probe_url}");
            }
        }
    }
    out_lines.push(format!(
        "Failed to get valid IP address after {} attempts",
        probe_urls.len()
    ));
    out_lines.push(format!(
        "Error: {}",
        if last_error.is_empty() {
            "Empty response"
        } else {
            &last_error
        }
    ));
    (1, format!("{}\n", out_lines.join("\n")))
}

fn read_service_mixed_in_port() -> u16 {
    let path = first_existing_runtime_core_config_path("");
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| parse_core_config_doc(&raw))
        .and_then(|v| {
            v.get("inbounds")
                .or_else(|| v.get("listeners"))
                .and_then(Value::as_array)
                .cloned()
        })
        .and_then(|arr| {
            arr.into_iter().find_map(|ib| {
                if crate::yaml_codec::extract_inbound_tag(&ib) == "service-mixed-in" {
                    crate::yaml_codec::extract_inbound_port(&ib)
                } else {
                    None
                }
            })
        })
        .unwrap_or(4534)
}

fn read_fakeip_probe_proxy_port_from_str(raw: &str) -> u16 {
    let Some(v) = parse_core_config_doc(raw) else {
        return 4534;
    };
    let Some(arr) = v
        .get("inbounds")
        .or_else(|| v.get("listeners"))
        .and_then(Value::as_array)
    else {
        return 4534;
    };
    let port_for_tag = |tag: &str| {
        arr.iter().find_map(|ib| {
            let ib_tag = ib
                .get("tag")
                .or_else(|| ib.get("id"))
                .and_then(Value::as_str);
            if ib_tag == Some(tag) {
                ib.get("listen_port")
                    .or_else(|| ib.get("port"))
                    .and_then(Value::as_u64)
                    .and_then(|p| u16::try_from(p).ok())
                    .filter(|&p| p > 0)
                    .or_else(|| {
                        ib.get("listen")
                            .and_then(Value::as_str)
                            .and_then(|s| s.rsplit_once(':'))
                            .and_then(|(_, ps)| ps.parse::<u16>().ok())
                            .filter(|&p| p > 0)
                    })
            } else {
                None
            }
        })
    };
    if let Some(p) = port_for_tag("diag-proxy-in") {
        return p;
    }
    if let Some(p) = port_for_tag("tg-bot-in") {
        let tg_routed_to_proxy = v
            .get("route")
            .or_else(|| v.get("routing"))
            .and_then(|r| r.get("rules"))
            .and_then(Value::as_array)
            .is_some_and(|rules| {
                rules.iter().any(|rule| {
                    if let Some(dsl) = rule.as_str() {
                        let Some((lhs, rhs)) = dsl.split_once("->") else {
                            return false;
                        };
                        let inbound_matches = lhs.split('&').any(|cond| {
                            cond.trim()
                                .strip_prefix("listener:")
                                .or_else(|| cond.trim().strip_prefix("inbound:"))
                                .is_some_and(|list| {
                                    list.split(',').any(|t| t.trim() == "tg-bot-in")
                                })
                        });
                        let o = rhs.trim();
                        return inbound_matches
                            && !o.is_empty()
                            && o != "direct"
                            && o != "block"
                            && o != "reject"
                            && o != "hijack-dns"
                            && !o.starts_with("desync-");
                    }
                    let inbound_root = rule.get("inbound").or_else(|| rule.get("listener"));
                    let inbound_matches = inbound_root
                        .and_then(Value::as_array)
                        .is_some_and(|ibs| ibs.iter().any(|x| x.as_str() == Some("tg-bot-in")))
                        || inbound_root.and_then(Value::as_str) == Some("tg-bot-in");
                    let target_out = rule
                        .get("outbound")
                        .or_else(|| rule.get("to"))
                        .and_then(Value::as_str);
                    inbound_matches
                        && target_out.is_some_and(|o| {
                            o != "direct" && o != "block" && !o.starts_with("desync-")
                        })
                })
            });
        if tg_routed_to_proxy {
            return p;
        }
    }
    port_for_tag("service-mixed-in").unwrap_or(4534)
}

fn read_fakeip_probe_proxy_port(cfg_path: &str) -> u16 {
    let path = first_existing_runtime_core_config_path(cfg_path);
    std::fs::read_to_string(path)
        .map(|raw| read_fakeip_probe_proxy_port_from_str(&raw))
        .unwrap_or(4534)
}

fn extract_trace_ip(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        line.trim()
            .strip_prefix("ip=")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    })
}

/// Cached path to a curl binary with working HTTP(S) proxy support.
static CAPABLE_CURL_BIN: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Classify whether the probe `curl -x ...` output came from a binary with
/// working proxy support (accepting genuine connection/TLS/timeout failures and
/// rejecting `CURLE_NOT_BUILT_IN` / usage errors / crashes).
pub(crate) fn curl_proxy_probe_output_ok(exit_code: Option<i32>, stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("not built") || lower.contains("proxy support is disabled") {
        return false;
    }
    matches!(exit_code, Some(0 | 7 | 22 | 28 | 52 | 56))
}

async fn curl_supports_proxy(bin: &str) -> bool {
    if (bin.contains('/') || bin.contains('\\')) && !std::path::Path::new(bin).is_file() {
        return false;
    }
    let probe = Command::new(bin)
        .args([
            "-fsS",
            "-x",
            "http://127.0.0.1:1",
            "--connect-timeout",
            "1",
            "--max-time",
            "2",
            "http://127.0.0.1:1/",
        ])
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    match tokio::time::timeout(Duration::from_secs(4), probe).await {
        Ok(Ok(out)) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            curl_proxy_probe_output_ok(out.status.code(), &stderr)
        }
        _ => false,
    }
}

/// Resolve the first available `curl` binary with working proxy support.
/// Prefers `TACHYON_CURL_BIN`, then Entware's `/opt/bin/curl`, then standard paths.
pub(crate) async fn resolve_curl_bin() -> String {
    if let Some(cached) = CAPABLE_CURL_BIN.get() {
        return cached.clone();
    }
    let mut candidates: Vec<String> = Vec::new();
    let mut push_unique = |cand: &str| {
        let t = cand.trim();
        if !t.is_empty() && !candidates.iter().any(|c| c == t) {
            candidates.push(t.to_string());
        }
    };
    if let Ok(env_bin) = std::env::var("TACHYON_CURL_BIN") {
        push_unique(&env_bin);
    }
    for fixed in [
        "/opt/bin/curl",
        "curl",
        "/usr/local/bin/curl",
        "/opt/sbin/curl",
        "/usr/sbin/curl",
        "/usr/bin/curl",
        "/bin/curl",
        "/sbin/curl",
    ] {
        push_unique(fixed);
    }
    let mut resolved: Option<String> = None;
    for cand in &candidates {
        if curl_supports_proxy(cand).await {
            resolved = Some(cand.clone());
            break;
        }
    }
    let chosen = resolved.unwrap_or_else(|| "curl".to_string());
    let _ = CAPABLE_CURL_BIN.set(chosen.clone());
    chosen
}

async fn run_curl_trace_ip(mut cmd: Command) -> Option<String> {
    cmd.kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(9), cmd.output())
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let body = String::from_utf8_lossy(&out.stdout);
    extract_trace_ip(&body)
}

pub(crate) struct FakeIpProbePayloadInput<'a> {
    pub d: &'a RouterStoreData,
    pub ipv6_state: crate::store::EffectiveIpv6State,
    pub via_proxy: bool,
    pub v4_ok: bool,
    pub v4_ip: &'a str,
    pub v6_ok: bool,
    pub v6_ip: &'a str,
    pub aaaa_suppressed: bool,
}

pub(crate) fn format_fakeip_probe_payload(input: FakeIpProbePayloadInput<'_>) -> Value {
    let FakeIpProbePayloadInput {
        d,
        ipv6_state,
        via_proxy,
        v4_ok,
        v4_ip,
        v6_ok,
        v6_ip,
        aaaa_suppressed,
    } = input;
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
    let ipv4_only = if v4_ip.contains(':') { "" } else { v4_ip };
    let selective_tproxy = crate::net_stack::selective_tproxy_active(d);
    if via_proxy {
        json!({
            "fakeip": d.settings.fakeip_enabled && v4_ok,
            "fakeip_enabled": d.settings.fakeip_enabled,
            "selective_tproxy": selective_tproxy,
            "fakeip_inet4_range": fakeip4,
            "fakeip_inet6_range": fakeip6,
            "fakeip_v4": v4_ok,
            "fakeip_v6": v6_ok,
            "aaaa_suppressed": aaaa_suppressed,
            "ipv6_effective_state": ipv6_state.as_str(),
            "IP": v4_ip,
            "IPv4": ipv4_only,
            "IPv6": v6_ip
        })
    } else {
        json!({
            "fakeip": false,
            "fakeip_enabled": d.settings.fakeip_enabled,
            "selective_tproxy": selective_tproxy,
            "fakeip_inet4_range": fakeip4,
            "fakeip_inet6_range": fakeip6,
            "ipv6_effective_state": ipv6_state.as_str(),
            "IP": v4_ip,
            "IPv4": ipv4_only,
            "IPv6": v6_ip
        })
    }
}

/// Resolve effective directory for `.trs`/`.srs` rule lists without wearing NAND flash in `lite_mode`.
pub fn effective_rulesets_dir(settings: &crate::store::GlobalSettings) -> std::path::PathBuf {
    let raw = settings.rulesets_dir.trim();
    if settings.lite_mode && (raw.is_empty() || raw.starts_with("/etc/tachyon")) {
        return crate::store::runtime_state_dir().join("rulesets");
    }
    if raw.is_empty() {
        std::path::PathBuf::from("/etc/tachyon/rulesets")
    } else {
        std::path::PathBuf::from(raw)
    }
}

/// Periodic background tick for scheduled `.trs`/`.srs` rule-list updates.
/// Checks `list_update_enabled` and `update_interval`, downloading into `effective_rulesets_dir`.
pub async fn tick_list_updates_if_due(core: &Arc<CoreManager>) -> bool {
    crate::updater::run_list_updates_if_due(core).await
}

/// Keep only settings and section flags used by FakeIP Probe and selective-TProxy detection.
fn build_fakeip_probe_store_snapshot(store: &RouterStoreData) -> RouterStoreData {
    let settings = crate::store::GlobalSettings {
        core_config_path: store.settings.core_config_path.clone(),
        entware_dns_mode: store.settings.entware_dns_mode.clone(),
        entware_dns_port: store.settings.entware_dns_port,
        fakeip_enabled: store.settings.fakeip_enabled,
        fakeip_inet4_range: store.settings.fakeip_inet4_range.clone(),
        fakeip_inet6_range: store.settings.fakeip_inet6_range.clone(),
        ipv6_mode: store.settings.ipv6_mode.clone(),
        ipv6_leak_guard: store.settings.ipv6_leak_guard,
        enable_ipv6: store.settings.enable_ipv6,
        selective_tproxy: crate::net_stack::selective_tproxy_active(store),
        smart_detect: store.settings.smart_detect,
        smart_detect_mode: store.settings.smart_detect_mode.clone(),
        proxy_mode: store.settings.proxy_mode.clone(),
        routing_strategy: store.settings.routing_strategy.clone(),
        ..Default::default()
    };
    let sections = store
        .sections
        .iter()
        .map(|section| crate::store::RoutingSection {
            enabled: section.enabled,
            match_all: section.match_all,
            action: section.action.clone(),
            connection_type: section.connection_type.clone(),
            ..Default::default()
        })
        .collect();
    RouterStoreData {
        settings,
        sections,
        ..RouterStoreData::empty_base()
    }
}

/// Self-contained FakeIP & public exit IP probe for frontend diagnostics.
pub async fn run_fakeip_probe(state: &Arc<AppState>, via_proxy: bool) -> Value {
    let d = {
        let store = state.data.read().await;
        build_fakeip_probe_store_snapshot(&store)
    };
    let (_lan_v6, wan_v6, _) = tokio::task::spawn_blocking(crate::sys_info::detect_router_ipv6_ips)
        .await
        .unwrap_or_default();
    let ipv6_state = crate::store::resolve_effective_ipv6_state(&d.settings, !wan_v6.is_empty());
    if via_proxy {
        let (v4_ok, _dns_ip, v6_ok, v6_ip, aaaa_suppressed) = probe_local_fakeip_dns_at(
            local_dns_probe_addr(&d.settings),
            &d.settings.fakeip_inet4_range,
            &d.settings.fakeip_inet6_range,
            ipv6_state.is_active(),
        )
        .await;
        let port = read_fakeip_probe_proxy_port(&d.settings.core_config_path);
        let proxy_url = format!("http://127.0.0.1:{port}");
        let curl_bin = resolve_curl_bin().await;
        let mut exit_ip = String::new();
        for url in [
            "https://cloudflare.com/cdn-cgi/trace",
            "https://1.1.1.1/cdn-cgi/trace",
        ] {
            let mut cmd = Command::new(&curl_bin);
            cmd.args([
                "-fsSL",
                "--connect-timeout",
                "5",
                "--max-time",
                "8",
                "-x",
                &proxy_url,
                url,
            ]);
            if let Some(ip) = run_curl_trace_ip(cmd).await
                && !ip.is_empty()
            {
                exit_ip = ip;
                break;
            }
        }
        format_fakeip_probe_payload(FakeIpProbePayloadInput {
            d: &d,
            ipv6_state,
            via_proxy: true,
            v4_ok,
            v4_ip: &exit_ip,
            v6_ok,
            v6_ip: if v6_ok { &v6_ip } else { "" },
            aaaa_suppressed,
        })
    } else {
        let mut cmd = Command::new(resolve_curl_bin().await);
        cmd.args([
            "-fsSL",
            "--noproxy",
            "*",
            "--connect-timeout",
            "4",
            "--max-time",
            "7",
            "https://1.1.1.1/cdn-cgi/trace",
        ]);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt as _;
            cmd.as_std_mut().gid(net_stack::DIRECT_PROBE_SKGID);
        }
        let direct_ip = run_curl_trace_ip(cmd).await.unwrap_or_default();
        format_fakeip_probe_payload(FakeIpProbePayloadInput {
            d: &d,
            ipv6_state,
            via_proxy: false,
            v4_ok: false,
            v4_ip: &direct_ip,
            v6_ok: false,
            v6_ip: &wan_v6,
            aaaa_suppressed: false,
        })
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SpeedtestStatusSnapshot {
    pub running: bool,
    pub done: bool,
    pub cancelled: bool,
    pub size_mb: u64,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub elapsed_ms: u64,
    pub mbps: f64,
    pub mode: String,
    pub section: String,
    pub mirror: String,
    pub error: String,
}

static SPEEDTEST_STATE: std::sync::OnceLock<std::sync::Mutex<SpeedtestStatusSnapshot>> =
    std::sync::OnceLock::new();
static SPEEDTEST_CANCEL: std::sync::OnceLock<
    std::sync::Mutex<Option<Arc<std::sync::atomic::AtomicBool>>>,
> = std::sync::OnceLock::new();

fn speedtest_state() -> &'static std::sync::Mutex<SpeedtestStatusSnapshot> {
    SPEEDTEST_STATE.get_or_init(|| std::sync::Mutex::new(SpeedtestStatusSnapshot::default()))
}

fn speedtest_cancel_slot() -> &'static std::sync::Mutex<Option<Arc<std::sync::atomic::AtomicBool>>>
{
    SPEEDTEST_CANCEL.get_or_init(|| std::sync::Mutex::new(None))
}

pub fn get_speedtest_status() -> Value {
    let snap = speedtest_state()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    serde_json::to_value(snap).unwrap_or_else(|_| json!({}))
}

pub fn cancel_speedtest_job() -> Value {
    if let Ok(guard) = speedtest_cancel_slot().lock()
        && let Some(flag) = guard.as_ref()
    {
        flag.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    if let Ok(mut st) = speedtest_state().lock()
        && st.running
    {
        st.cancelled = true;
    }
    json!({ "ok": true })
}

pub fn speedtest_mirror_url(mirror: &str, bytes: u64) -> String {
    match mirror.trim().to_ascii_lowercase().as_str() {
        "hetzner" => "https://fsn1-speed.hetzner.com/100MB.bin".to_string(),
        "cachefly" => "https://cachefly.cachefly.net/100mb.test".to_string(),
        "cloudflare" => format!("https://speed.cloudflare.com/__down?bytes={bytes}"),
        _ => "https://speedtest.selectel.ru/100MB".to_string(),
    }
}

fn format_speedtest_curl_error(code: i32, mirror: &str, stderr_tail: &str) -> String {
    let base = match code {
        6 => format!("Ошибка DNS при подключении к зеркалу {mirror} (curl 6)"),
        7 => format!("Отказ соединения при подключении к зеркалу {mirror} (curl 7)"),
        28 => format!(
            "Таймаут подключения или потока от зеркала {mirror} (curl 28) — попробуйте Selectel, CacheFly или другой канал"
        ),
        35 | 56 | 52 | 18 => {
            format!("Соединение прервано на маршруте к зеркалу {mirror} (curl {code})")
        }
        _ => format!("Зеркало {mirror} вернуло ошибку (curl {code})"),
    };
    let clean_tail = stderr_tail.trim();
    if clean_tail.is_empty() {
        base
    } else {
        format!("{base}: {clean_tail}")
    }
}

pub async fn start_speedtest_job(
    state: &Arc<AppState>,
    size_mb: u64,
    section: &str,
    mirror: &str,
) -> Value {
    let clamped_mb = match size_mb {
        0..=15 => 10,
        16..=35 => 25,
        36..=75 => 50,
        _ => 100,
    };
    let total_bytes = clamped_mb * 1024 * 1024;
    let sec_trimmed = section.trim().to_string();
    let is_direct = sec_trimmed.is_empty() || sec_trimmed.eq_ignore_ascii_case("direct");
    let is_core = sec_trimmed.eq_ignore_ascii_case("core");
    let mirror_name = if mirror.trim().is_empty() {
        if is_direct { "selectel" } else { "cachefly" }
    } else {
        mirror.trim()
    }
    .to_ascii_lowercase();

    let (proxy_port, mode_label) = if is_direct {
        (None, "direct".to_string())
    } else {
        let d = state.data.read().await;
        let sec_port = if !is_core {
            d.sections
                .iter()
                .find(|s| s.id == sec_trimmed || s.label.eq_ignore_ascii_case(&sec_trimmed))
                .filter(|s| s.enabled && s.mixed_proxy_enabled && s.mixed_proxy_port > 0)
                .map(|s| s.mixed_proxy_port)
        } else {
            None
        };
        let fallback_port = read_fakeip_probe_proxy_port(&d.settings.core_config_path);
        (
            Some(sec_port.unwrap_or(fallback_port)),
            if is_core {
                "core".to_string()
            } else {
                "proxy".to_string()
            },
        )
    };

    // Cancel any previous running job
    let _ = cancel_speedtest_job();

    let cancel_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
    if let Ok(mut slot) = speedtest_cancel_slot().lock() {
        *slot = Some(Arc::clone(&cancel_flag));
    }
    if let Ok(mut st) = speedtest_state().lock() {
        *st = SpeedtestStatusSnapshot {
            running: true,
            done: false,
            cancelled: false,
            size_mb: clamped_mb,
            total_bytes,
            downloaded_bytes: 0,
            elapsed_ms: 0,
            mbps: 0.0,
            mode: mode_label.clone(),
            section: sec_trimmed.clone(),
            mirror: mirror_name.clone(),
            error: String::new(),
        };
    }

    let url = speedtest_mirror_url(&mirror_name, total_bytes);
    let is_cloudflare = mirror_name == "cloudflare";
    tokio::spawn(async move {
        use tokio::io::AsyncReadExt as _;

        let started = Instant::now();
        let mut cmd = Command::new(resolve_curl_bin().await);
        cmd.args([
            "-fsSL",
            "--http1.1",
            "--connect-timeout",
            "8",
            "--max-time",
            "120",
            "--speed-time",
            "12",
            "--speed-limit",
            "1024",
        ]);
        if !is_cloudflare && total_bytes < 100 * 1024 * 1024 {
            cmd.args(["--range", &format!("0-{}", total_bytes.saturating_sub(1))]);
        }
        if let Some(p) = proxy_port {
            cmd.args(["-x", &format!("http://127.0.0.1:{p}")]);
        } else {
            cmd.args(["--noproxy", "*"]);
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt as _;
                cmd.as_std_mut().gid(net_stack::DIRECT_PROBE_SKGID);
            }
        }
        cmd.arg(&url);
        cmd.stdout(std::process::Stdio::piped());
        cmd.stderr(std::process::Stdio::piped());
        cmd.kill_on_drop(true);

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                if !cancel_flag.load(std::sync::atomic::Ordering::SeqCst)
                    && let Ok(mut st) = speedtest_state().lock()
                {
                    st.running = false;
                    st.done = true;
                    st.error = format!("Ошибка запуска curl: {e}");
                }
                return;
            }
        };

        let mut stdout = child.stdout.take();
        let mut stderr = child.stderr.take();
        let mut buf = vec![0u8; 32 * 1024];
        let mut downloaded = 0u64;
        let mut err_msg = String::new();

        if let Some(ref mut reader) = stdout {
            loop {
                if cancel_flag.load(std::sync::atomic::Ordering::SeqCst) {
                    let _ = child.kill().await;
                    break;
                }
                match tokio::time::timeout(Duration::from_secs(15), reader.read(&mut buf)).await {
                    Ok(Ok(0)) => break,
                    Ok(Ok(n)) => {
                        downloaded = downloaded.saturating_add(n as u64).min(total_bytes);
                        let elapsed_ms = started.elapsed().as_millis().max(1) as u64;
                        let mbps = (downloaded as f64 * 8.0) / (elapsed_ms as f64 * 1000.0);
                        if !cancel_flag.load(std::sync::atomic::Ordering::SeqCst)
                            && let Ok(mut st) = speedtest_state().lock()
                        {
                            st.downloaded_bytes = downloaded;
                            st.elapsed_ms = elapsed_ms;
                            st.mbps = (mbps * 100.0).round() / 100.0;
                        }
                        if downloaded >= total_bytes {
                            let _ = child.kill().await;
                            break;
                        }
                    }
                    Ok(Err(e)) => {
                        err_msg = format!("Ошибка чтения потока: {e}");
                        break;
                    }
                    Err(_) => {
                        err_msg = format!(
                            "Таймаут чтения потока от зеркала {mirror_name} — попробуйте другое зеркало или другой канал"
                        );
                        let _ = child.kill().await;
                        break;
                    }
                }
            }
        }

        let mut stderr_tail = String::new();
        if let Some(ref mut err_reader) = stderr {
            let mut ebuf = vec![0u8; 512];
            if let Ok(Ok(n)) =
                tokio::time::timeout(Duration::from_millis(120), err_reader.read(&mut ebuf)).await
            {
                stderr_tail = String::from_utf8_lossy(&ebuf[..n])
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("")
                    .trim()
                    .to_string();
            }
        }

        let cancelled = cancel_flag.load(std::sync::atomic::Ordering::SeqCst);
        let status = tokio::time::timeout(Duration::from_secs(2), child.wait())
            .await
            .ok()
            .and_then(|r| r.ok());
        if !cancelled && err_msg.is_empty() && downloaded == 0 {
            err_msg = match status.and_then(|s| s.code()) {
                Some(code) if code != 0 => {
                    format_speedtest_curl_error(code, &mirror_name, &stderr_tail)
                }
                _ => "Не удалось получить данные от зеркала".to_string(),
            };
        }
        let elapsed_ms = started.elapsed().as_millis().max(1) as u64;
        let mbps = (downloaded as f64 * 8.0) / (elapsed_ms as f64 * 1000.0);
        if let Ok(mut st) = speedtest_state().lock() {
            // Only overwrite if this job is still the active speedtest job
            let is_still_ours = speedtest_cancel_slot()
                .lock()
                .ok()
                .and_then(|g| g.as_ref().map(|arc| Arc::ptr_eq(arc, &cancel_flag)))
                .unwrap_or(true);
            if is_still_ours || !cancelled {
                st.running = false;
                st.done = true;
                st.cancelled = cancelled;
                st.downloaded_bytes = downloaded;
                st.elapsed_ms = elapsed_ms;
                st.mbps = (mbps * 100.0).round() / 100.0;
                st.error = if cancelled { String::new() } else { err_msg };
            }
        }
    });

    get_speedtest_status()
}

pub const MTU_SCAN_SIZES: &[u16] = &[1460, 1452, 1440, 1420, 1400, 1380, 1360, 1320, 1280];

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
fn icmp_checksum(data: &[u8]) -> u16 {
    let mut sum: u32 = 0;
    let mut i = 0;
    while i + 1 < data.len() {
        sum += u32::from(u16::from_be_bytes([data[i], data[i + 1]]));
        i += 2;
    }
    if i < data.len() {
        sum += u32::from(data[i]) << 8;
    }
    while (sum >> 16) != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
fn build_icmp_echo_packet(ident: u16, seq: u16, payload_bytes: u16) -> Vec<u8> {
    let pay_len = usize::from(payload_bytes).clamp(8, 1500);
    let mut pkt = vec![0u8; 8 + pay_len];
    pkt[0] = 8; // Echo Request
    pkt[1] = 0; // Code 0
    pkt[4..6].copy_from_slice(&ident.to_be_bytes());
    pkt[6..8].copy_from_slice(&seq.to_be_bytes());
    for (idx, b) in pkt[8..].iter_mut().enumerate() {
        *b = (idx & 0xff) as u8;
    }
    let csum = icmp_checksum(&pkt);
    pkt[2..4].copy_from_slice(&csum.to_be_bytes());
    pkt
}

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IcmpProbeReply {
    EchoReply,
    FragNeeded,
    Other,
}

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
fn parse_icmp_echo_reply(
    buf: &[u8],
    has_ip_hdr: bool,
    expected_id: Option<u16>,
    expected_seq: u16,
) -> IcmpProbeReply {
    let icmp = if has_ip_hdr {
        if buf.len() < 20 {
            return IcmpProbeReply::Other;
        }
        let ihl = usize::from(buf[0] & 0x0f) * 4;
        if ihl < 20 || buf.len() < ihl + 8 {
            return IcmpProbeReply::Other;
        }
        &buf[ihl..]
    } else {
        if buf.len() < 8 {
            return IcmpProbeReply::Other;
        }
        buf
    };
    let icmp_type = icmp[0];
    let icmp_code = icmp[1];
    if icmp_type == 3 && icmp_code == 4 {
        return IcmpProbeReply::FragNeeded;
    }
    if icmp_type == 0 && icmp_code == 0 {
        let rx_id = u16::from_be_bytes([icmp[4], icmp[5]]);
        let rx_seq = u16::from_be_bytes([icmp[6], icmp[7]]);
        if rx_seq == expected_seq && expected_id.is_none_or(|eid| eid == rx_id) {
            return IcmpProbeReply::EchoReply;
        }
    }
    IcmpProbeReply::Other
}

#[cfg(target_os = "linux")]
fn probe_icmp_mtu_linux(
    target_ip: std::net::Ipv4Addr,
    payload_bytes: u16,
    seq: u16,
    timeout_ms: u64,
) -> std::io::Result<Option<u32>> {
    const AF_INET: i32 = 2;
    const SOCK_RAW: i32 = 3;
    const SOCK_DGRAM: i32 = 2;
    const IPPROTO_IP: i32 = 0;
    const IPPROTO_ICMP: i32 = 1;
    const IP_MTU_DISCOVER: i32 = 10;
    const IP_PMTUDISC_DO: i32 = 2;
    const POLLIN: i16 = 1;
    #[cfg(any(
        target_arch = "mips",
        target_arch = "mips32r6",
        target_arch = "mips64",
        target_arch = "mips64r6"
    ))]
    const EMSGSIZE_VAL: i32 = 97;
    #[cfg(not(any(
        target_arch = "mips",
        target_arch = "mips32r6",
        target_arch = "mips64",
        target_arch = "mips64r6"
    )))]
    const EMSGSIZE_VAL: i32 = 90;

    #[repr(C)]
    struct SockAddrIn {
        sin_family: u16,
        sin_port: u16,
        sin_addr: u32,
        sin_zero: [u8; 8],
    }

    #[repr(C)]
    struct PollFd {
        fd: i32,
        events: i16,
        revents: i16,
    }

    unsafe extern "C" {
        fn socket(domain: i32, ty: i32, protocol: i32) -> i32;
        fn setsockopt(
            sockfd: i32,
            level: i32,
            optname: i32,
            optval: *const core::ffi::c_void,
            optlen: u32,
        ) -> i32;
        fn sendto(
            sockfd: i32,
            buf: *const core::ffi::c_void,
            len: usize,
            flags: i32,
            dest_addr: *const SockAddrIn,
            addrlen: u32,
        ) -> isize;
        fn recvfrom(
            sockfd: i32,
            buf: *mut core::ffi::c_void,
            len: usize,
            flags: i32,
            src_addr: *mut SockAddrIn,
            addrlen: *mut u32,
        ) -> isize;
        fn poll(fds: *mut PollFd, nfds: usize, timeout: i32) -> i32;
        fn close(fd: i32) -> i32;
    }

    struct RawFdGuard(i32);
    impl std::os::fd::AsRawFd for RawFdGuard {
        fn as_raw_fd(&self) -> std::os::fd::RawFd {
            self.0
        }
    }
    impl Drop for RawFdGuard {
        fn drop(&mut self) {
            if self.0 >= 0 {
                unsafe {
                    let _ = close(self.0);
                }
            }
        }
    }

    let (fd, has_ip_hdr) = {
        let raw_fd = unsafe { socket(AF_INET, SOCK_RAW, IPPROTO_ICMP) };
        if raw_fd >= 0 {
            (raw_fd, true)
        } else {
            let dgram_fd = unsafe { socket(AF_INET, SOCK_DGRAM, IPPROTO_ICMP) };
            if dgram_fd < 0 {
                return Err(std::io::Error::last_os_error());
            }
            (dgram_fd, false)
        }
    };
    let guard = RawFdGuard(fd);
    let _ = net_stack::set_bypass_fwmark(&guard);

    let pmtud = IP_PMTUDISC_DO;
    let rc = unsafe {
        setsockopt(
            fd,
            IPPROTO_IP,
            IP_MTU_DISCOVER,
            (&raw const pmtud).cast::<core::ffi::c_void>(),
            core::mem::size_of::<i32>() as u32,
        )
    };
    if rc < 0 {
        return Err(std::io::Error::last_os_error());
    }

    let ident = ((std::process::id() & 0xffff) as u16) ^ 0x5a3c;
    let pkt = build_icmp_echo_packet(ident, seq, payload_bytes);
    let dst = SockAddrIn {
        sin_family: AF_INET as u16,
        sin_port: 0,
        sin_addr: u32::from_ne_bytes(target_ip.octets()),
        sin_zero: [0; 8],
    };

    let started = Instant::now();
    let sent = unsafe {
        sendto(
            fd,
            pkt.as_ptr().cast::<core::ffi::c_void>(),
            pkt.len(),
            0,
            &raw const dst,
            core::mem::size_of::<SockAddrIn>() as u32,
        )
    };
    if sent < 0 {
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(EMSGSIZE_VAL) {
            return Ok(None);
        }
        return Err(err);
    }

    let deadline = Instant::now() + Duration::from_millis(timeout_ms.clamp(200, 3000));
    let mut rx_buf = [0u8; 2048];
    let expected_id = if has_ip_hdr { Some(ident) } else { None };
    loop {
        let rem_ms = deadline
            .saturating_duration_since(Instant::now())
            .as_millis();
        if rem_ms == 0 {
            return Ok(None);
        }
        let mut pfd = PollFd {
            fd,
            events: POLLIN,
            revents: 0,
        };
        let prc = unsafe { poll(&raw mut pfd, 1, rem_ms.min(1000) as i32) };
        if prc <= 0 {
            if prc == 0 {
                return Ok(None);
            }
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        let mut src_len = core::mem::size_of::<SockAddrIn>() as u32;
        let mut src = SockAddrIn {
            sin_family: 0,
            sin_port: 0,
            sin_addr: 0,
            sin_zero: [0; 8],
        };
        let rcv = unsafe {
            recvfrom(
                fd,
                rx_buf.as_mut_ptr().cast::<core::ffi::c_void>(),
                rx_buf.len(),
                0,
                &raw mut src,
                &raw mut src_len,
            )
        };
        if rcv <= 0 {
            continue;
        }
        if src.sin_addr != dst.sin_addr {
            continue;
        }
        match parse_icmp_echo_reply(&rx_buf[..rcv as usize], has_ip_hdr, expected_id, seq) {
            IcmpProbeReply::EchoReply => {
                return Ok(Some(started.elapsed().as_millis().max(1) as u32));
            }
            IcmpProbeReply::FragNeeded => return Ok(None),
            IcmpProbeReply::Other => continue,
        }
    }
}

pub async fn run_mtu_auto_scan(target_host: Option<&str>) -> Value {
    let raw_target = target_host
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("1.1.1.1");
    let target: String = raw_target
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
        .collect();
    let target = if target.is_empty() {
        "1.1.1.1".to_string()
    } else {
        target
    };

    let resolved_v4: Option<std::net::Ipv4Addr> =
        if let Ok(ip4) = target.parse::<std::net::Ipv4Addr>() {
            Some(ip4)
        } else if let Ok(Ok(addrs)) = tokio::time::timeout(
            Duration::from_secs(2),
            tokio::net::lookup_host((target.as_str(), 0)),
        )
        .await
        {
            addrs
                .into_iter()
                .find_map(|sa| match sa.ip().to_canonical() {
                    std::net::IpAddr::V4(v4) => Some(v4),
                    _ => None,
                })
        } else {
            None
        };

    let mut results: Vec<Value> = Vec::with_capacity(MTU_SCAN_SIZES.len());
    let mut best_mtu: Option<u16> = None;
    #[allow(unused_mut)]
    let mut probe_method = "ping";

    for (idx, &mtu) in MTU_SCAN_SIZES.iter().enumerate() {
        let payload = mtu.saturating_sub(28);
        let started = Instant::now();
        let mut ok = false;
        let mut rtt_ms = 0u32;
        #[allow(unused_mut)]
        let mut need_ping_fallback = true;

        #[cfg(target_os = "linux")]
        if let Some(ip4) = resolved_v4 {
            let seq = (idx as u16) + 1;
            let native_res =
                tokio::task::spawn_blocking(move || probe_icmp_mtu_linux(ip4, payload, seq, 1000))
                    .await;
            if let Ok(Ok(opt_rtt)) = native_res {
                need_ping_fallback = false;
                probe_method = "icmp_df_raw";
                if let Some(ms) = opt_rtt {
                    ok = true;
                    rtt_ms = ms;
                }
            }
        }

        if need_ping_fallback {
            let _ = resolved_v4;
            let _ = idx;
            let mut cmd = Command::new("ping");
            #[cfg(target_os = "windows")]
            cmd.args([
                "-n",
                "1",
                "-w",
                "1000",
                "-f",
                "-l",
                &payload.to_string(),
                &target,
            ]);
            #[cfg(not(target_os = "windows"))]
            cmd.args([
                "-c",
                "1",
                "-W",
                "1",
                "-M",
                "do",
                "-s",
                &payload.to_string(),
                &target,
            ]);
            cmd.kill_on_drop(true);
            let output = tokio::time::timeout(Duration::from_secs(2), cmd.output())
                .await
                .ok()
                .and_then(|r| r.ok());
            let elapsed_ms = started.elapsed().as_millis().min(2000) as u32;
            let stderr_unsupported = output.as_ref().is_some_and(|o| {
                let err = String::from_utf8_lossy(&o.stderr).to_ascii_lowercase();
                err.contains("unrecognized") || err.contains("invalid") || err.contains("busybox")
            });
            if !stderr_unsupported {
                ok = output.as_ref().is_some_and(|o| o.status.success());
                rtt_ms = output
                    .as_ref()
                    .and_then(|o| extract_ping_rtt_ms(&String::from_utf8_lossy(&o.stdout)))
                    .unwrap_or(if ok { elapsed_ms } else { 0 });
            }
        }

        if ok && best_mtu.is_none() {
            best_mtu = Some(mtu);
        }
        results.push(json!({
            "mtu": mtu,
            "payload_bytes": payload,
            "ok": ok,
            "latency_ms": rtt_ms,
        }));
    }

    let all_failed = best_mtu.is_none();
    let recommended_mtu = best_mtu.unwrap_or(1280);
    let recommended_wg_mtu = recommended_mtu.saturating_sub(60).max(1280);
    json!({
        "ok": true,
        "all_failed": all_failed,
        "probe_method": probe_method,
        "target": target,
        "recommended_mtu": recommended_mtu,
        "recommended_wg_mtu": recommended_wg_mtu,
        "results": results,
    })
}

fn extract_ping_rtt_ms(stdout: &str) -> Option<u32> {
    for tok in stdout.split_whitespace() {
        if let Some(val) = tok
            .strip_prefix("time=")
            .or_else(|| tok.strip_prefix("time<"))
        {
            let num = val.trim_end_matches("ms");
            if let Ok(f) = num.parse::<f64>() {
                return Some(f.round().max(1.0) as u32);
            }
        }
    }
    None
}

pub async fn build_desync_scoreboard(core: &Arc<CoreManager>) -> Value {
    let (domains_res, addrs_res, health_res) = tokio::join!(
        Box::pin(core.clash_request("GET", "/tachyon/desync/domains", None)),
        Box::pin(core.clash_request("GET", "/tachyon/addresses", None)),
        Box::pin(core.clash_request("GET", "/tachyon/health", None)),
    );
    #[cfg(feature = "fuzzer")]
    let fuzzer = crate::fuzzer::get_status();
    #[cfg(not(feature = "fuzzer"))]
    let fuzzer = json!({
        "running": false,
        "available": false,
        "edition_blocked": true,
    });

    let mut rows: Vec<Value> = Vec::new();
    if let Ok(dom_val) = &domains_res
        && let Some(items) = dom_val
            .get("domains")
            .or_else(|| dom_val.get("items"))
            .and_then(Value::as_array)
            .or_else(|| dom_val.as_array())
    {
        for item in items {
            let host = item
                .get("domain")
                .or_else(|| item.get("host"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if host.is_empty() {
                continue;
            }
            let recipe = item
                .get("strategy")
                .or_else(|| item.get("recipe"))
                .or_else(|| item.get("preset"))
                .and_then(Value::as_str)
                .unwrap_or("auto")
                .to_string();
            let wins = item
                .get("wins")
                .or_else(|| item.get("successes"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let fails = item
                .get("fails")
                .or_else(|| item.get("failures"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let rtt_ms = item
                .get("rtt_ms")
                .or_else(|| item.get("latency_ms"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let pinned = item.get("pinned").and_then(Value::as_bool).unwrap_or(false);
            rows.push(json!({
                "source": "adaptive",
                "target": host,
                "recipe": recipe,
                "wins": wins,
                "fails": fails,
                "latency_ms": rtt_ms,
                "pinned": pinned,
                "healthy": fails == 0 || wins >= fails,
            }));
        }
    }

    if let Ok(addr_val) = &addrs_res
        && let Some(items) = addr_val
            .get("addresses")
            .or_else(|| addr_val.get("items"))
            .and_then(Value::as_array)
            .or_else(|| addr_val.as_array())
    {
        for item in items {
            let addr = item
                .get("addr")
                .or_else(|| item.get("address"))
                .or_else(|| item.get("ip"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if addr.is_empty() {
                continue;
            }
            let fails = item
                .get("failures")
                .or_else(|| item.get("fail_count"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let quarantined = item
                .get("quarantined")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            rows.push(json!({
                "source": "address_health",
                "target": addr,
                "recipe": if quarantined { "quarantine" } else { "healthy" },
                "wins": item.get("successes").and_then(Value::as_u64).unwrap_or(0),
                "fails": fails,
                "latency_ms": item.get("rtt_ms").and_then(Value::as_u64).unwrap_or(0),
                "pinned": false,
                "healthy": !quarantined,
            }));
        }
    }

    if let Some(f_rows) = fuzzer.get("results").and_then(Value::as_array) {
        for r in f_rows.iter().take(24) {
            let name = r
                .get("name")
                .or_else(|| r.get("preset"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if name.is_empty() {
                continue;
            }
            let ok = r.get("success").and_then(Value::as_bool).unwrap_or(false);
            rows.push(json!({
                "source": "fuzzer",
                "target": fuzzer.get("target").and_then(Value::as_str).unwrap_or("probe"),
                "recipe": name,
                "wins": u64::from(ok),
                "fails": u64::from(!ok),
                "latency_ms": r.get("avg_ttfb_ms").or_else(|| r.get("latency_ms")).and_then(Value::as_u64).unwrap_or(0),
                "pinned": false,
                "healthy": ok,
            }));
        }
    }

    let route_dna = domains_res
        .as_ref()
        .ok()
        .and_then(|v| v.get("route_dna"))
        .cloned()
        .unwrap_or_else(|| json!([]));

    json!({
        "ok": true,
        "rows": rows,
        "route_dna": route_dna,
        "adaptive_domains": domains_res.ok().unwrap_or_else(|| json!({})),
        "address_health": addrs_res.ok().unwrap_or_else(|| json!({})),
        "core_health": health_res.ok().unwrap_or_else(|| json!({})),
        "fuzzer_summary": {
            "running": fuzzer.get("running").and_then(Value::as_bool).unwrap_or(false),
            "best_strategy": fuzzer.get("best_strategy").cloned().unwrap_or(Value::Null),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{RoutingSection, TrafficCondition};

    #[test]
    fn doctor_store_snapshot_preserves_report_semantics_without_heavy_config_data() {
        let mut store = RouterStoreData::empty_base();
        store.settings.lang = "en".to_string();
        store.settings.core_config_path = "/tmp/core-config.json".to_string();
        store.settings.core_bin_path = "/usr/bin/tachyon-core".to_string();
        store.settings.proxy_mode = "tproxy".to_string();
        store.settings.selective_tproxy = true;
        store.settings.smart_detect = false;
        store.settings.routing_strategy = "rule".to_string();
        store.settings.fakeip_enabled = true;
        store.settings.fakeip_inet4_range = "198.18.0.0/15".to_string();
        store.settings.fakeip_inet6_range = "fc00::/18".to_string();
        store.settings.dns_strategy = "prefer_ipv4".to_string();
        store.settings.bootstrap_dns_servers = vec!["1.1.1.1".to_string()];
        store.settings.ai_doctor_api_key = "must-not-be-copied".to_string();
        store.sections = vec![
            crate::store::RoutingSection {
                id: "media".to_string(),
                enabled: true,
                match_all: false,
                label: "Media".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                disable_fakeip: true,
                condition_refs: vec!["cond-used".to_string()],
                domains: vec!["domain:example.com".to_string()],
                community_lists: vec!["youtube".to_string()],
                rule_set_urls: vec!["https://example.com/rules".to_string()],
                active_selected_tag: "node-A".to_string(),
                ..Default::default()
            },
            crate::store::RoutingSection {
                id: "direct".to_string(),
                enabled: true,
                match_all: true,
                label: "Direct".to_string(),
                action: "direct".to_string(),
                connection_type: "direct".to_string(),
                disable_fakeip: false,
                domains: vec!["must-not-be-copied".to_string()],
                active_selected_tag: "node-B".to_string(),
                ..Default::default()
            },
        ];
        store.conditions = vec![
            crate::store::TrafficCondition {
                id: "cond-used".to_string(),
                enabled: true,
                domains: vec!["domain:example.net".to_string()],
                remote_domain_lists: vec!["https://example.net/list".to_string()],
                ..Default::default()
            },
            crate::store::TrafficCondition {
                id: "cond-unused".to_string(),
                enabled: true,
                domains: vec!["must-not-be-copied".to_string()],
                ..Default::default()
            },
        ];
        store.outbound_sources = vec![
            crate::store::OutboundSource {
                id: "empty-sub".to_string(),
                enabled: true,
                name: "Empty subscription".to_string(),
                source_type: "subscription".to_string(),
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "cached-sub".to_string(),
                enabled: true,
                name: "Cached subscription".to_string(),
                source_type: "subscription".to_string(),
                cached_nodes: vec![Default::default()],
                proxy_links: vec!["vless://secret".to_string()],
                ..Default::default()
            },
        ];
        store.balancers.push(
            serde_json::from_value(json!({ "id": "bal-1", "enabled": true }))
                .expect("balancer fixture"),
        );

        let original_server_counts = store.preserved_servers_counts();
        let (snapshot, balancers_count) = build_doctor_store_snapshot(&store);
        assert_eq!(balancers_count, 1);
        assert_eq!(snapshot.preserved_servers_counts(), original_server_counts);
        assert_eq!(snapshot.sections.len(), 2);
        assert_eq!(snapshot.sections[0].active_selected_tag, "node-A");
        assert_eq!(snapshot.sections[1].active_selected_tag, "node-B");
        assert_eq!(snapshot.sections[0].domains, vec![String::new()]);
        assert!(snapshot.sections[1].domains.is_empty());
        assert_eq!(snapshot.conditions.len(), 1);
        assert_eq!(snapshot.conditions[0].id, "cond-used");
        assert_eq!(snapshot.conditions[0].domains, vec![String::new()]);
        assert_eq!(
            snapshot.conditions[0].remote_domain_lists,
            vec![String::new()]
        );
        assert_eq!(snapshot.outbound_sources.len(), 2);
        assert!(snapshot.outbound_sources[0].cached_nodes.is_empty());
        assert!(snapshot.outbound_sources[0].proxy_links.is_empty());
        assert_eq!(snapshot.outbound_sources[1].cached_nodes.len(), 1);
        assert!(snapshot.outbound_sources[1].cached_nodes[0].tag.is_empty());
        assert_eq!(
            snapshot.outbound_sources[1].proxy_links,
            vec![String::new()]
        );
        assert_eq!(snapshot.settings.lang, "en");
        assert_eq!(snapshot.settings.core_config_path, "/tmp/core-config.json");
        assert_eq!(snapshot.settings.bootstrap_dns_servers, vec![String::new()]);
        assert!(snapshot.settings.ai_doctor_api_key.is_empty());
        assert!(crate::net_stack::selective_tproxy_active(&snapshot));
        assert_eq!(
            crate::net_stack::selective_tproxy_active(&snapshot),
            crate::net_stack::selective_tproxy_active(&store)
        );

        store.settings.smart_detect = true;
        let (sd_snapshot, _) = build_doctor_store_snapshot(&store);
        assert!(crate::net_stack::selective_tproxy_active(&sd_snapshot));
        store.settings.smart_detect_mode = "plus".to_string();
        let (sd_plus_snapshot, _) = build_doctor_store_snapshot(&store);
        assert!(crate::net_stack::selective_tproxy_active(&sd_plus_snapshot));

        store.settings.smart_detect = false;
        store.settings.smart_detect_mode = "default".to_string();
        store.sections[1].action = "proxy".to_string();
        store.sections[1].connection_type = "proxy".to_string();
        let (catchall_proxy_snapshot, _) = build_doctor_store_snapshot(&store);
        assert!(!crate::net_stack::selective_tproxy_active(
            &catchall_proxy_snapshot
        ));
    }

    #[test]
    fn doctor_live_snapshot_copies_only_report_inputs_and_preserves_counts() {
        let mut live = crate::store::LiveTelemetry {
            core_running: true,
            core_pid: Some(4321),
            core_edition: "full".to_string(),
            core_binary_ok: true,
            config_drift: true,
            desired_config_digest: "desired".to_string(),
            applied_config_digest: "applied".to_string(),
            ..Default::default()
        };
        live.recent_logs.push("large unrelated log".to_string());
        live.throughput_history.push((1, 2, 3));
        live.blackboxes
            .push(crate::store::BlackboxSummary::default());
        live.incidents.push(crate::store::IncidentRecord::default());
        live.honeypot_hits.push(crate::store::HoneypotHit {
            timestamp: 1,
            ip: "192.0.2.1".to_string(),
            path: "/test".to_string(),
            reason: "test".to_string(),
            banned: false,
        });

        let snapshot = DoctorLiveSnapshot::from(&live);
        assert!(snapshot.core_running);
        assert_eq!(snapshot.core_pid, Some(4321));
        assert_eq!(snapshot.core_edition, "full");
        assert!(snapshot.core_binary_ok);
        assert!(snapshot.config_drift);
        assert_eq!(snapshot.desired_config_digest, "desired");
        assert_eq!(snapshot.applied_config_digest, "applied");
        assert_eq!(snapshot.blackboxes_count, 1);
        assert_eq!(snapshot.incidents_count, 1);
        assert_eq!(snapshot.honeypot_hits_count, 1);
    }

    #[test]
    fn fakeip_probe_snapshot_preserves_probe_and_selective_tproxy_semantics() {
        let mut store = RouterStoreData::empty_base();
        store.settings.core_config_path = "/tmp/core-config.json".to_string();
        store.settings.entware_dns_mode = "override".to_string();
        store.settings.entware_dns_port = 1053;
        store.settings.fakeip_enabled = true;
        store.settings.fakeip_inet4_range = "198.18.0.0/15".to_string();
        store.settings.fakeip_inet6_range = "fc00::/18".to_string();
        store.settings.ipv6_mode = "auto".to_string();
        store.settings.ipv6_leak_guard = true;
        store.settings.enable_ipv6 = true;
        store.settings.selective_tproxy = true;
        store.settings.smart_detect = false;
        store.settings.proxy_mode = "tproxy".to_string();
        store.settings.routing_strategy = "rule".to_string();
        store.settings.ai_doctor_api_key = "must-not-be-copied".to_string();
        store.sections.clear();
        store.sections.push(crate::store::RoutingSection {
            id: "catch-all".to_string(),
            enabled: true,
            match_all: true,
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            domains: vec!["large-unused-domain-list".to_string()],
            ..Default::default()
        });

        let snapshot = build_fakeip_probe_store_snapshot(&store);
        assert_eq!(snapshot.settings.core_config_path, "/tmp/core-config.json");
        assert_eq!(snapshot.settings.entware_dns_mode, "override");
        assert_eq!(snapshot.settings.entware_dns_port, 1053);
        assert_eq!(snapshot.settings.fakeip_inet4_range, "198.18.0.0/15");
        assert_eq!(snapshot.settings.fakeip_inet6_range, "fc00::/18");
        assert!(snapshot.settings.ai_doctor_api_key.is_empty());
        assert_eq!(snapshot.sections.len(), 1);
        assert_eq!(snapshot.sections[0].action, "proxy");
        assert_eq!(snapshot.sections[0].connection_type, "proxy");
        assert!(snapshot.sections[0].domains.is_empty());
        assert!(snapshot.outbound_sources.is_empty());
        assert_eq!(
            crate::net_stack::selective_tproxy_active(&snapshot),
            crate::net_stack::selective_tproxy_active(&store)
        );

        store.sections[0].action = "direct".to_string();
        store.sections[0].connection_type = "direct".to_string();
        let direct_snapshot = build_fakeip_probe_store_snapshot(&store);
        assert_eq!(
            crate::net_stack::selective_tproxy_active(&direct_snapshot),
            crate::net_stack::selective_tproxy_active(&store)
        );
        assert!(crate::net_stack::selective_tproxy_active(&direct_snapshot));

        store.settings.smart_detect = true;
        let smart_detect_snapshot = build_fakeip_probe_store_snapshot(&store);
        assert_eq!(
            crate::net_stack::selective_tproxy_active(&smart_detect_snapshot),
            crate::net_stack::selective_tproxy_active(&store)
        );
        assert!(crate::net_stack::selective_tproxy_active(
            &smart_detect_snapshot
        ));

        store.settings.smart_detect_mode = "plus".to_string();
        let smart_detect_plus_snapshot = build_fakeip_probe_store_snapshot(&store);
        assert_eq!(
            crate::net_stack::selective_tproxy_active(&smart_detect_plus_snapshot),
            crate::net_stack::selective_tproxy_active(&store)
        );
        assert!(crate::net_stack::selective_tproxy_active(
            &smart_detect_plus_snapshot
        ));
    }

    #[cfg(feature = "ai-doctor")]
    #[tokio::test]
    async fn ai_doctor_snapshot_copies_only_report_inputs() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon-ai-doctor-snapshot-{}_{}",
            std::process::id(),
            crate::crypto_gen::generate_hex(4)
        ));
        let state = crate::store::AppState::load_or_create(dir.join("store.json"))
            .expect("load AI Doctor test state");
        {
            let mut store = state.data.write().await;
            store.settings.proxy_mode = "tproxy".to_string();
            store.settings.ai_doctor_provider = "openai".to_string();
            store.settings.ai_doctor_model = "test-model".to_string();
            store.sections = vec![
                crate::store::RoutingSection {
                    id: "media".to_string(),
                    enabled: true,
                    label: "Media".to_string(),
                    connection_type: "proxy".to_string(),
                    ..Default::default()
                },
                crate::store::RoutingSection {
                    id: "disabled".to_string(),
                    enabled: false,
                    label: "Disabled".to_string(),
                    connection_type: "direct".to_string(),
                    ..Default::default()
                },
            ];
        }
        {
            let mut live = state.live.write().await;
            live.core_rss_bytes = 12 * 1024 * 1024;
            live.nft_table_active = true;
            live.core_running = true;
            live.core_pid = Some(4321);
            live.core_uptime_secs = 60;
            live.active_connections = 7;
            live.total_up_bytes = 8;
            live.total_down_bytes = 9;
            live.recent_logs.push("unrelated log".to_string());
            live.throughput_history.push((1, 2, 3));
        }

        let snapshot = build_ai_doctor_snapshot(&state).await;
        assert_eq!(snapshot.proxy_mode, "tproxy");
        assert_eq!(snapshot.ai_doctor_provider, "openai");
        assert_eq!(snapshot.ai_doctor_model, "test-model");
        assert_eq!(snapshot.active_sections, vec!["Media (proxy)"]);
        assert_eq!(snapshot.core_rss_bytes, 12 * 1024 * 1024);
        assert!(snapshot.nft_table_active);
        assert!(snapshot.core_running);
        assert_eq!(snapshot.core_pid, Some(4321));
        assert_eq!(snapshot.core_uptime_secs, 60);
        assert_eq!(snapshot.active_connections, 7);
        assert_eq!(snapshot.total_up_bytes, 8);
        assert_eq!(snapshot.total_down_bytes, 9);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn leak_check_store_snapshot_preserves_probe_inputs_and_ipv6_source_selection() {
        let mut store = RouterStoreData::empty_base();
        store.settings.lang = "en".to_string();
        store.settings.entware_dns_mode = "override".to_string();
        store.settings.entware_dns_port = 1053;
        store.settings.fakeip_enabled = true;
        store.settings.fakeip_inet4_range = "198.18.0.0/15".to_string();
        store.settings.fakeip_inet6_range = "fc00::/18".to_string();
        store.settings.dns_type = "doh".to_string();
        store.settings.dns_strategy = "prefer_ipv4".to_string();
        store.settings.dns_servers = vec!["https://1.1.1.1/dns-query".to_string()];
        store.settings.bootstrap_dns_servers = vec!["1.1.1.1".to_string()];
        store.settings.webrtc_leak_protect = true;
        store.settings.block_doh = true;
        store.settings.ipv6_mode = "auto".to_string();
        store.settings.ipv6_leak_guard = true;
        store.settings.enable_ipv6 = true;
        store.settings.ai_doctor_api_key = "must-not-be-copied".to_string();
        store.outbound_sources = vec![
            crate::store::OutboundSource {
                id: "first".to_string(),
                enabled: true,
                server: String::new(),
                cached_nodes: vec![
                    crate::store::ParsedProxyNode {
                        server: "2001:db8::10".to_string(),
                        tag: "first-ipv6".to_string(),
                        ..Default::default()
                    },
                    crate::store::ParsedProxyNode {
                        server: "2001:db8::11".to_string(),
                        tag: "unused-node".to_string(),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "second".to_string(),
                enabled: true,
                server: "2001:db8::20".to_string(),
                ..Default::default()
            },
        ];
        #[cfg(feature = "tg-bot")]
        {
            store.telegram.enabled = true;
            store.telegram.language = "en".to_string();
            store.telegram.notify_dns_leak = false;
            store.telegram.quiet_hours_enabled = true;
            store.telegram.quiet_hours_start = "22:00".to_string();
            store.telegram.quiet_hours_end = "07:00".to_string();
        }

        let (snapshot, proxy_ipv6) = build_leak_check_store_snapshot(&store);
        assert_eq!(proxy_ipv6, "2001:db8::10");
        assert_eq!(snapshot.settings.lang, "en");
        assert_eq!(snapshot.settings.entware_dns_mode, "override");
        assert_eq!(snapshot.settings.entware_dns_port, 1053);
        assert_eq!(snapshot.settings.dns_type, "doh");
        assert_eq!(snapshot.settings.dns_strategy, "prefer_ipv4");
        assert_eq!(
            snapshot.settings.dns_servers,
            vec!["https://1.1.1.1/dns-query"]
        );
        assert_eq!(snapshot.settings.bootstrap_dns_servers, vec!["1.1.1.1"]);
        assert!(snapshot.settings.webrtc_leak_protect);
        assert!(snapshot.settings.block_doh);
        assert!(snapshot.settings.ai_doctor_api_key.is_empty());
        assert!(snapshot.outbound_sources.is_empty());
        #[cfg(feature = "tg-bot")]
        {
            assert!(snapshot.telegram.enabled);
            assert_eq!(snapshot.telegram.language, "en");
            assert!(!snapshot.telegram.notify_dns_leak);
            assert!(snapshot.telegram.quiet_hours_enabled);
            assert_eq!(snapshot.telegram.quiet_hours_start, "22:00");
            assert_eq!(snapshot.telegram.quiet_hours_end, "07:00");
        }
    }

    #[test]
    fn inbound_only_wireguard_endpoint_is_not_classified_as_outbound() {
        let tag = "srv-srv_AmneziaWG_2";
        let config = json!({
            "endpoints": [{
                "type": "wireguard",
                "tag": tag,
                "address": ["10.253.0.1/32"],
                "listen_port": 51821,
                "peers": [{
                    "allowed_ips": ["10.253.0.2/32"],
                    "persistent_keepalive_interval": 25
                }]
            }],
            "outbounds": [{"type": "direct", "tag": "direct"}],
            "route": {
                "rules": [
                    {"inbound": [tag], "action": "hijack-dns"},
                    {"inbound": [tag], "action": "route", "outbound": "direct"}
                ],
                "final": "direct"
            }
        });

        assert_eq!(
            inbound_only_wireguard_endpoint_tags(&config),
            vec![tag.to_string()]
        );
    }

    #[test]
    fn wireguard_endpoint_in_selector_group_is_not_suppressed() {
        let tag = "srv-srv_AmneziaWG_2";
        let config = json!({
            "endpoints": [{"type": "wireguard", "tag": tag}],
            "outbounds": [{
                "type": "selector",
                "tag": "sel-vpn",
                "outbounds": [tag, "direct"]
            }],
            "route": {
                "rules": [{"inbound": [tag], "outbound": "sel-vpn"}],
                "final": "sel-vpn"
            }
        });

        assert!(inbound_only_wireguard_endpoint_tags(&config).is_empty());
    }

    #[test]
    fn wireguard_endpoint_used_as_direct_route_outbound_is_not_suppressed() {
        let tag = "srv-srv_AmneziaWG_2";
        let config = json!({
            "endpoints": [{"type": "wireguard", "tag": tag}],
            "outbounds": [{"type": "direct", "tag": "direct"}],
            "route": {
                "rules": [{"inbound": [tag], "outbound": tag}],
                "final": "direct"
            }
        });

        assert!(inbound_only_wireguard_endpoint_tags(&config).is_empty());
    }

    #[test]
    fn wireguard_endpoint_without_inbound_reference_is_not_suppressed() {
        let tag = "srv-srv_AmneziaWG_2";
        let config = json!({
            "endpoints": [{"type": "wireguard", "tag": tag}],
            "outbounds": [{"type": "direct", "tag": "direct"}],
            "route": {"rules": [], "final": "direct"}
        });

        assert!(inbound_only_wireguard_endpoint_tags(&config).is_empty());
    }

    #[test]
    fn wireguard_endpoint_referenced_by_supported_detour_is_not_suppressed() {
        let tag = "srv-srv_AmneziaWG_2";
        let base = json!({
            "endpoints": [{
                "type": "wireguard",
                "tag": tag,
                "address": ["10.253.0.1/32"],
                "listen_port": 51821
            }],
            "outbounds": [{"type": "direct", "tag": "direct"}],
            "route": {
                "rules": [
                    {"inbound": [tag], "action": "route", "outbound": "direct"}
                ],
                "final": "direct"
            }
        });
        let cases = vec![
            (
                "outbounds",
                json!({
                    "outbounds": [
                        {"type": "direct", "tag": "direct"},
                        {"type": "vless", "tag": "proxy", "detour": tag}
                    ]
                }),
            ),
            (
                "endpoints",
                json!({
                    "endpoints": [{"type": "tailscale", "tag": "ts", "detour": tag}]
                }),
            ),
            (
                "dns.servers",
                json!({
                    "dns": {"servers": [{"type": "udp", "tag": "dns", "detour": tag}]}
                }),
            ),
            ("ntp", json!({"ntp": {"detour": tag}})),
            ("http_clients", json!({"http_clients": [{"detour": tag}]})),
            (
                "inbounds",
                json!({"inbounds": [{"type": "mixed", "tag": "in", "detour": tag}]}),
            ),
        ];

        for (name, extra) in cases {
            let mut config = base.clone();
            for (key, value) in extra.as_object().expect("case object") {
                if key == "endpoints" {
                    let mut merged = config["endpoints"].as_array().unwrap().clone();
                    merged.extend(value.as_array().unwrap().iter().cloned());
                    config["endpoints"] = Value::Array(merged);
                } else {
                    config[key] = value.clone();
                }
            }
            assert!(
                inbound_only_wireguard_endpoint_tags(&config).is_empty(),
                "endpoint must not be suppressed when referenced by {name} detour"
            );
        }
    }

    #[test]
    fn wireguard_endpoint_nested_logical_route_references_are_detected() {
        let tag = "srv-srv_AmneziaWG_2";
        let outbound_config = json!({
            "endpoints": [{"type": "wireguard", "tag": tag}],
            "outbounds": [{"type": "direct", "tag": "direct"}],
            "route": {
                "rules": [{
                    "type": "logical",
                    "mode": "and",
                    "rules": [{"inbound": [tag], "outbound": tag}]
                }],
                "final": "direct"
            }
        });
        assert!(inbound_only_wireguard_endpoint_tags(&outbound_config).is_empty());

        let inbound_only_config = json!({
            "endpoints": [{"type": "wireguard", "tag": tag}],
            "outbounds": [{"type": "direct", "tag": "direct"}],
            "route": {
                "rules": [{
                    "type": "logical",
                    "mode": "and",
                    "rules": [{"inbound": [tag]}]
                }],
                "final": "direct"
            }
        });
        assert_eq!(
            inbound_only_wireguard_endpoint_tags(&inbound_only_config),
            vec![tag.to_string()]
        );
    }

    #[test]
    fn dns_upstream_errors_ignore_stale_cumulative_counters() {
        let now = 1_000_000;
        let servers = json!([
            {
                "errors_total": 9,
                "last_error_unix": now - 2_964,
                "last_seen_unix": now - 2_964
            },
            {
                "errors_total": 2,
                "last_error_unix": now - 110_664,
                "last_seen_unix": now - 27
            },
            {
                "errors_total": 0,
                "last_error_unix": 0,
                "last_seen_unix": now - 27
            }
        ]);

        assert_eq!(
            dns_upstream_error_total(servers.as_array().unwrap(), now),
            0
        );
    }

    #[test]
    fn dns_upstream_errors_count_recent_failure_without_later_activity() {
        let now = 1_000_000;
        let servers = json!([{
            "errors_total": 9,
            "last_error_unix": now - 120,
            "last_seen_unix": now - 120
        }]);

        assert_eq!(
            dns_upstream_error_total(servers.as_array().unwrap(), now),
            9
        );
    }

    #[test]
    fn dns_upstream_errors_keep_recent_failure_with_later_activity() {
        let now = 1_000_000;
        let last_error = now - 120;
        // Core v0.6.6 advances last_seen_unix on both REFUSED and NOERROR,
        // leaving last_error_unix and errors_total unchanged.
        for (queries_total, last_seen) in [(6, last_error + 1), (7, last_error + 2)] {
            let servers = [json!({
                "queries_total": queries_total,
                "errors_total": 5,
                "servfail_total": 5,
                "last_error_unix": last_error,
                "last_seen_unix": last_seen,
            })];
            assert_eq!(dns_upstream_error_total(&servers, now), 5);
        }
    }

    #[test]
    fn dns_upstream_errors_respect_window_boundaries_across_servers() {
        let now = 1_000_000;
        let servers = [
            json!({"errors_total": 2, "last_error_unix": now}),
            json!({"errors_total": 3, "last_error_unix": now - 600}),
            json!({"errors_total": 9, "last_error_unix": now - 601}),
            json!({"errors_total": 9, "last_error_unix": now + 1}),
        ];
        assert_eq!(dns_upstream_error_total(&servers, now), 5);
    }

    #[test]
    fn dns_upstream_errors_sum_cumulative_counters_without_overflow() {
        let now = 1_000_000;
        for total in [1, 2, 5] {
            let servers = [json!({"errors_total": total, "last_error_unix": now})];
            assert_eq!(dns_upstream_error_total(&servers, now), total);
        }
        let servers = [
            json!({"errors_total": u64::MAX, "last_error_unix": now}),
            json!({"errors_total": 1, "last_error_unix": now}),
        ];
        assert_eq!(dns_upstream_error_total(&servers, now), u64::MAX);
    }

    #[test]
    fn dns_upstream_errors_keep_legacy_fallback_without_timestamps() {
        let servers = [
            json!({"errors_total": 2}),
            json!({"errors_total": 1, "last_error_unix": 0}),
            json!({"errors_total": 1, "last_error_unix": -1}),
            json!({"errors_total": 1, "last_error_unix": null}),
        ];
        assert_eq!(dns_upstream_error_total(&servers, 1_000_000), 5);
    }

    #[test]
    fn dns_upstream_errors_preserve_the_doctor_warning_threshold() {
        let now = unix_now_secs();
        let dir = std::env::temp_dir().join(format!("tachyon_diag_dns_{}", std::process::id()));
        let state = AppState::load_or_create(dir.join("store.json")).unwrap();
        let store = RouterStoreData::default();
        let live = crate::store::LiveTelemetry {
            core_running: true,
            dns_healthy: true,
            wan_healthy: true,
            dns_upstream_errors: 9,
            ..Default::default()
        };
        let report = |health| {
            assemble_doctor_report(
                &state, &store, &live, None, health, None, None, None, false, "", true,
            )
        };
        for (total, expected_count) in [(4, None), (5, Some(5))] {
            let result = report(Some(json!({"dns": {"servers": [
                {"errors_total": total, "last_error_unix": now - 30, "last_seen_unix": now},
                {"errors_total": 9, "last_error_unix": now - 601}
            ]}})));
            let count = result
                .findings
                .iter()
                .find(|f| f.id == "dns_upstream_errors")
                .and_then(|f| f.evidence["dns_upstream_errors"].as_u64());
            assert_eq!(count, expected_count);
        }
        assert!(
            report(None).findings.iter().any(|f| {
                f.id == "dns_upstream_errors" && f.evidence["dns_upstream_errors"] == 9
            })
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn dns_upstream_errors_do_not_drop_score_while_resolving_works() {
        let now = unix_now_secs();
        let dir = std::env::temp_dir().join(format!("tachyon_diag_dns_ok_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let state = AppState::load_or_create(dir.join("store.json")).unwrap();
        let store = RouterStoreData::default();
        let health = Some(json!({"dns": {"servers": [
            {"errors_total": 60, "last_error_unix": now - 30, "last_seen_unix": now}
        ]}}));
        let report = |live: &crate::store::LiveTelemetry| {
            assemble_doctor_report(
                &state,
                &store,
                live,
                None,
                health.clone(),
                None,
                None,
                None,
                false,
                "",
                true,
            )
        };

        // FakeIP/cache still answers probes: upstream counters stay visible but
        // are suppressed, so the health score does not drop.
        let resolving = crate::store::LiveTelemetry {
            core_running: true,
            dns_healthy: true,
            wan_healthy: true,
            ..Default::default()
        };
        let ok = report(&resolving);
        let finding = ok
            .findings
            .iter()
            .find(|f| f.id == "dns_upstream_errors")
            .expect("upstream finding kept for visibility");
        assert_eq!(finding.suppressed_by.as_deref(), Some("dns_resolving_ok"));
        assert!(
            !ok.findings
                .iter()
                .any(|f| f.id == "dns_upstream_errors" && f.suppressed_by.is_none()),
            "upstream errors must not be active while resolving answers"
        );

        // Resolver itself is failing: counters become an active finding again.
        let broken = crate::store::LiveTelemetry {
            core_running: true,
            dns_healthy: false,
            dns_fail_streak: 3,
            wan_healthy: true,
            ..Default::default()
        };
        let bad = report(&broken);
        assert!(
            bad.findings
                .iter()
                .any(|f| f.id == "dns_upstream_errors" && f.suppressed_by.is_none()),
            "upstream errors must stay active when the resolver fails"
        );
        assert!(
            bad.checks_passed < ok.checks_passed,
            "broken resolving must score lower: {} vs {}",
            bad.checks_passed,
            ok.checks_passed
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unselected_dead_pool_nodes_aggregate_into_single_finding() {
        let dir = std::env::temp_dir().join(format!("tachyon_diag_pool_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let state = AppState::load_or_create(dir.join("store.json")).unwrap();
        let mut store = RouterStoreData::default();

        // Compiled config: one selector group with one good and three dead members.
        let cfg_path = dir.join("config.json");
        std::fs::write(
            &cfg_path,
            serde_json::to_string_pretty(&json!({
                "outbounds": [
                    {"type": "selector", "tag": "sel-Main", "outbounds": ["Good", "Dead1", "Dead2", "Dead3"]},
                    {"type": "direct", "tag": "direct"}
                ]
            }))
            .unwrap(),
        )
        .unwrap();
        store.settings.core_config_path = cfg_path.to_string_lossy().into_owned();

        let live = crate::store::LiveTelemetry {
            core_running: true,
            dns_healthy: true,
            wan_healthy: true,
            ..Default::default()
        };
        let health = json!({"outbounds": [
            {"tag": "sel-Main", "type": "Selector", "selected": "Good", "dial_ok": 40, "dial_fail": 0},
            {"tag": "Good", "dial_ok": 40, "dial_fail": 0},
            {"tag": "Dead1", "dial_ok": 0, "dial_fail": 12, "last_err_class": "tls_handshake_fail"},
            {"tag": "Dead2", "dial_ok": 1, "dial_fail": 9, "last_err_class": "connect_timeout"},
            {"tag": "Dead3", "dial_ok": 0, "dial_fail": 5, "last_err_class": "tls_handshake_fail"},
            {"tag": "Solo", "dial_ok": 0, "dial_fail": 7, "last_err_class": "tcp_reset"}
        ]});
        let report = assemble_doctor_report(
            &state,
            &store,
            &live,
            None,
            Some(health),
            None,
            None,
            None,
            false,
            "",
            true,
        );

        // Unselected pool members must not produce per-node warnings...
        for dead in ["Dead1", "Dead2", "Dead3"] {
            assert!(
                !report
                    .findings
                    .iter()
                    .any(|f| f.id.starts_with("outbound_err_") && f.id.contains(dead)),
                "unselected pool member {dead} must be aggregated: {:?}",
                report.findings.iter().map(|f| &f.id).collect::<Vec<_>>()
            );
        }
        // ...but they are still reported as one aggregated line per group.
        let agg = report
            .findings
            .iter()
            .find(|f| f.id == "outbound_pool_unselected_sel-Main")
            .expect("aggregated pool finding");
        assert_eq!(agg.evidence["count"], 3);

        // A failing outbound outside any pool keeps its per-node warning.
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.id.starts_with("outbound_err_") && f.id.contains("Solo")),
            "standalone failing outbound must keep a per-node finding"
        );
        assert!(
            !report.findings.iter().any(|f| f.id.contains("Good")),
            "healthy selected node must not be reported"
        );

        // If the *selected* node fails, it keeps its per-node warning.
        let health2 = json!({"outbounds": [
            {"tag": "sel-Main", "type": "Selector", "selected": "Good", "dial_ok": 0, "dial_fail": 0},
            {"tag": "Good", "dial_ok": 0, "dial_fail": 11, "last_err_class": "tls_handshake_fail"},
            {"tag": "Dead2", "dial_ok": 1, "dial_fail": 9, "last_err_class": "connect_timeout"}
        ]});
        let report2 = assemble_doctor_report(
            &state,
            &store,
            &live,
            None,
            Some(health2),
            None,
            None,
            None,
            false,
            "",
            true,
        );
        assert!(
            report2
                .findings
                .iter()
                .any(|f| f.id.starts_with("outbound_err_") && f.id.contains("Good")),
            "failing selected node must keep a per-node finding"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn route_trace_json_matches_main_telegram_and_reflects_nft_state() {
        let mut store = RouterStoreData::default();
        store.settings.fakeip_enabled = true;
        store.sections = vec![
            RoutingSection {
                id: "ByPass".to_string(),
                label: "ByPass".to_string(),
                enabled: true,
                action: "bypass".to_string(),
                connection_type: "direct".to_string(),
                condition_refs: vec!["cond_ByPass".to_string()],
                community_lists: vec!["russia_outside".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "Main".to_string(),
                label: "Main".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                connection_type: "vless".to_string(),
                condition_refs: vec!["cond_Main".to_string()],
                outbound_source_refs: vec!["sub_1".to_string()],
                ..Default::default()
            },
        ];
        store.conditions = vec![
            TrafficCondition {
                id: "cond_ByPass".to_string(),
                enabled: true,
                name: "cond_ByPass".to_string(),
                condition_type: "atomic".to_string(),
                community_lists: vec!["russia_outside".to_string()],
                ..Default::default()
            },
            TrafficCondition {
                id: "cond_Main".to_string(),
                enabled: true,
                name: "cond_Main".to_string(),
                condition_type: "atomic".to_string(),
                community_lists: vec!["telegram".to_string()],
                ..Default::default()
            },
        ];

        let active = build_route_trace_json(&store, "192.168.1.100", "t.me", "", 443, "tcp", true);
        assert_eq!(active["verdict"], "proxied");
        assert_eq!(active["action"], "proxy");
        assert_eq!(active["matched_section"], "Main");
        assert_eq!(
            active["stages"]["5_nftables_interception"]["intercepted"],
            true
        );
        assert_eq!(
            active["stages"]["5_nftables_interception"]["action"],
            "tproxy"
        );

        let inactive =
            build_route_trace_json(&store, "192.168.1.100", "t.me", "", 443, "tcp", false);
        assert_eq!(inactive["verdict"], "proxied");
        assert_eq!(
            inactive["stages"]["5_nftables_interception"]["intercepted"],
            false
        );
        assert_eq!(
            inactive["stages"]["5_nftables_interception"]["action"],
            "nft_inactive"
        );
    }

    #[test]
    fn test_parse_firewall_flow_offloading() {
        let sw_only = r#"
config defaults
	option syn_flood '1'
	option flow_offloading '1'
	option flow_offloading_hw '0'

config zone
	option name 'wan'
"#;
        assert_eq!(parse_firewall_flow_offloading(sw_only), (true, false));

        let both_hw = r#"
config defaults
	option flow_offloading '1'
	option flow_offloading_hw '1'
"#;
        assert_eq!(parse_firewall_flow_offloading(both_hw), (true, true));

        let zone_decoy_only = r#"
config defaults
	option flow_offloading '0'

config zone
	option name 'lan'
	option flow_offloading '1'
	option flow_offloading_hw '1'
"#;
        assert_eq!(
            parse_firewall_flow_offloading(zone_decoy_only),
            (false, false)
        );
    }

    #[test]
    fn test_parse_dns_a_response_valid_normal_and_truncated() {
        // FakeIP 198.18.0.25 with compressed answer name (0xC0 0x0C) for `probe.example.com`
        let fakeip_pkt: &[u8] = &[
            0x54, 0x43, 0x81, 0x80, // Header: ID, QR=1, RD=1, RA=1
            0x00, 0x01, 0x00, 0x01, // QDCOUNT=1, ANCOUNT=1
            0x00, 0x00, 0x00, 0x00, // NSCOUNT=0, ARCOUNT=0
            5, b'p', b'r', b'o', b'b', b'e', 7, b'e', b'x', b'a', b'm', b'p', b'l', b'e', 3, b'c',
            b'o', b'm', 0, // QNAME
            0x00, 0x01, 0x00, 0x01, // QTYPE=A, QCLASS=IN
            0xC0, 0x0C, // Answer NAME pointer to offset 12
            0x00, 0x01, 0x00, 0x01, // TYPE=A, CLASS=IN
            0x00, 0x00, 0x00, 0x3C, // TTL=60
            0x00, 0x04, // RDLENGTH=4
            198, 18, 0, 25, // RDATA=198.18.0.25
        ];
        assert_eq!(
            parse_dns_a_response(fakeip_pkt),
            (true, "198.18.0.25".to_string())
        );

        // Normal public IP 93.184.216.34
        let mut normal_pkt = fakeip_pkt.to_vec();
        let n = normal_pkt.len();
        normal_pkt[n - 4..n].copy_from_slice(&[93, 184, 216, 34]);
        assert_eq!(
            parse_dns_a_response(&normal_pkt),
            (false, "93.184.216.34".to_string())
        );

        // Truncated packets must return safely without panics
        assert_eq!(
            parse_dns_a_response(&fakeip_pkt[..8]),
            (false, String::new())
        );
        assert_eq!(
            parse_dns_a_response(&fakeip_pkt[..fakeip_pkt.len() - 2]),
            (false, String::new())
        );
    }

    #[test]
    fn test_parse_dns_fakeip_response_aaaa_and_noerror_suppression() {
        // FakeIPv6 fc00::19 (AAAA rtype=28)
        let aaaa_fakeip: &[u8] = &[
            0x54, 0x43, 0x81, 0x80, // QR=1, RCODE=0
            0x00, 0x01, 0x00, 0x01, // QD=1, AN=1
            0x00, 0x00, 0x00, 0x00, //
            5, b'p', b'r', b'o', b'b', b'e', 7, b'e', b'x', b'a', b'm', b'p', b'l', b'e', 3, b'c',
            b'o', b'm', 0, //
            0x00, 0x1c, 0x00, 0x01, // QTYPE=AAAA
            0xC0, 0x0C, // ptr
            0x00, 0x1c, 0x00, 0x01, // TYPE=AAAA
            0x00, 0x00, 0x00, 0x3C, // TTL
            0x00, 0x10, // RDLENGTH=16
            0xfc, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x19, // fc00::19
        ];
        assert_eq!(
            parse_dns_fakeip_response(aaaa_fakeip, "198.18.0.0/15", "fc00::/18"),
            (true, "fc00::19".to_string(), 0)
        );

        // Public AAAA 2001:4860:4860::8888 is not FakeIP
        let mut aaaa_pub = aaaa_fakeip.to_vec();
        let n = aaaa_pub.len();
        aaaa_pub[n - 16..n].copy_from_slice(&[
            0x20, 0x01, 0x48, 0x60, 0x48, 0x60, 0, 0, 0, 0, 0, 0, 0, 0, 0x88, 0x88,
        ]);
        assert_eq!(
            parse_dns_fakeip_response(&aaaa_pub, "198.18.0.0/15", "fc00::/18"),
            (false, "2001:4860:4860::8888".to_string(), 0)
        );

        // Suppressed AAAA: predefined NOERROR (rcode=0, ancount=0)
        let aaaa_noerror: &[u8] = &[
            0x54, 0x43, 0x81, 0x80, // QR=1, RCODE=0
            0x00, 0x01, 0x00, 0x00, // QD=1, AN=0
            0x00, 0x00, 0x00, 0x00, //
            5, b'p', b'r', b'o', b'b', b'e', 7, b'e', b'x', b'a', b'm', b'p', b'l', b'e', 3, b'c',
            b'o', b'm', 0, //
            0x00, 0x1c, 0x00, 0x01, //
        ];
        assert_eq!(
            parse_dns_fakeip_response(aaaa_noerror, "198.18.0.0/15", "fc00::/18"),
            (false, String::new(), 0)
        );
    }

    #[test]
    fn test_evaluate_odhcpd_ipv6_dns() {
        assert!(evaluate_odhcpd_ipv6_dns("", false).0);

        let no_dns = r#"
config dhcp 'lan'
	option interface 'lan'
	option dhcpv6 'server'
	option ra 'server'
	option ra_dns '0'
"#;
        assert!(!evaluate_odhcpd_ipv6_dns(no_dns, true).0);

        let with_ra_dns = r#"
config dhcp 'lan'
	option dhcpv6 'server'
	option ra_dns '1'
"#;
        assert!(evaluate_odhcpd_ipv6_dns(with_ra_dns, true).0);

        let with_dns_list = r#"
config dhcp 'lan'
	option dhcpv6 'server'
	list dns 'fd00::1'
"#;
        assert!(evaluate_odhcpd_ipv6_dns(with_dns_list, true).0);
    }

    #[test]
    fn test_source_macs_resolution_and_route_trace_fields() {
        let arp = "\
IP address       HW type     Flags       HW address            Mask     Device
192.168.1.50     0x1         0x2         AA:BB:CC:DD:EE:FF     *        br-lan
";
        let leases = "1700000000 11:22:33:44:55:66 192.168.1.77 laptop *";
        let table = parse_mac_ip_table(arp, leases);

        let mut store = RouterStoreData::default();
        store.settings.ipv6_mode = "auto".to_string();
        store.sections = vec![RoutingSection {
            id: "MacSec".to_string(),
            label: "MacSec".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "vless".to_string(),
            condition_refs: vec!["cond_mac".to_string()],
            outbound_source_refs: vec!["sub_1".to_string()],
            ..Default::default()
        }];
        store.conditions = vec![TrafficCondition {
            id: "cond_mac".to_string(),
            enabled: true,
            name: "MAC Target".to_string(),
            condition_type: "atomic".to_string(),
            source_macs: vec!["aa-bb-cc-dd-ee-ff".to_string()],
            user_domains: vec!["example.org".to_string()],
            ..Default::default()
        }];

        let trace = build_route_trace_json_with_mac_table(&RouteTraceInput {
            d: &store,
            client_ip: "192.168.1.50",
            domain: "example.org",
            target_or_ip: "",
            port: 443,
            protocol: "tcp",
            nft_active: true,
            wan6_available: false,
            mac_table: &table,
        });
        assert_eq!(trace["matched_section_id"], "MacSec");
        assert_eq!(trace["query"]["client_mac"], "aa:bb:cc:dd:ee:ff");
        assert_eq!(trace["ipv6_effective_state"], "leak_guard");
        assert_eq!(trace["runtime_dns_strategy"], "ipv4_only");
        assert_eq!(
            trace["stages"]["4_dns_decision"]["ipv6_effective_state"],
            "leak_guard"
        );
        assert_eq!(
            trace["stages"]["4_dns_decision"]["runtime_dns_strategy"],
            "ipv4_only"
        );

        let miss = build_route_trace_json_with_mac_table(&RouteTraceInput {
            d: &store,
            client_ip: "192.168.1.77",
            domain: "example.org",
            target_or_ip: "",
            port: 443,
            protocol: "tcp",
            nft_active: true,
            wan6_available: false,
            mac_table: &table,
        });
        assert_eq!(miss["matched_section_id"], "final");
        assert_eq!(miss["action"], "direct");
        assert_eq!(miss["query"]["client_mac"], "11:22:33:44:55:66");
    }

    #[test]
    fn test_source_policy_macs_in_route_trace() {
        let arp = "\
IP address       HW type     Flags       HW address            Mask     Device
192.168.1.50     0x1         0x2         AA:BB:CC:DD:EE:FF     *        br-lan
";
        let leases = "1700000000 11:22:33:44:55:66 192.168.1.77 laptop *";
        let table = parse_mac_ip_table(arp, leases);

        let mut store = RouterStoreData::default();
        store.settings.ipv6_mode = "auto".to_string();
        store.sections = vec![RoutingSection {
            id: "PolicySec".to_string(),
            label: "PolicySec".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "vless".to_string(),
            condition_refs: vec!["cond_policy".to_string()],
            outbound_source_refs: vec!["sub_1".to_string()],
            ..Default::default()
        }];
        store.conditions = vec![TrafficCondition {
            id: "cond_policy".to_string(),
            enabled: true,
            name: "Policy Target".to_string(),
            condition_type: "atomic".to_string(),
            source_policies: vec!["Policy1".to_string()],
            resolved_policy_macs: vec!["aa-bb-cc-dd-ee-ff".to_string()],
            user_domains: vec!["example.org".to_string()],
            ..Default::default()
        }];

        let trace = build_route_trace_json_with_mac_table(&RouteTraceInput {
            d: &store,
            client_ip: "192.168.1.50",
            domain: "example.org",
            target_or_ip: "",
            port: 443,
            protocol: "tcp",
            nft_active: true,
            wan6_available: false,
            mac_table: &table,
        });
        assert_eq!(trace["matched_section_id"], "PolicySec");
        assert_eq!(trace["query"]["client_mac"], "aa:bb:cc:dd:ee:ff");

        let miss = build_route_trace_json_with_mac_table(&RouteTraceInput {
            d: &store,
            client_ip: "192.168.1.77",
            domain: "example.org",
            target_or_ip: "",
            port: 443,
            protocol: "tcp",
            nft_active: true,
            wan6_available: false,
            mac_table: &table,
        });
        assert_eq!(miss["matched_section_id"], "final");
        assert_eq!(miss["action"], "direct");
        assert_eq!(miss["query"]["client_mac"], "11:22:33:44:55:66");
    }

    #[test]
    fn test_ipv6_leak_summary_and_fakeip_probe_fields() {
        let mut store = RouterStoreData::default();
        store.settings.fakeip_inet4_range = "198.18.0.0/16".to_string();
        store.settings.fakeip_inet6_range = "fd12::/64".to_string();
        store.settings.ipv6_leak_guard = true;

        let leak = build_ipv6_leak_summary(
            &store,
            crate::store::EffectiveIpv6State::LeakGuard,
            "2001:4860::1",
            "",
            false,
        );
        assert_eq!(leak["direct_ipv6"], "2001:4860::1");
        assert_eq!(leak["ipv6_leaked"], true);
        assert_eq!(leak["ipv6_leak_guard"], true);
        assert_eq!(leak["ipv6_effective_state"], "leak_guard");
        assert_eq!(leak["wan6_available"], true);
        assert_eq!(leak["nft_leak_guard_present"], false);

        let probe_proxy = format_fakeip_probe_payload(FakeIpProbePayloadInput {
            d: &store,
            ipv6_state: crate::store::EffectiveIpv6State::Full,
            via_proxy: true,
            v4_ok: true,
            v4_ip: "203.0.113.5",
            v6_ok: true,
            v6_ip: "fd12::5",
            aaaa_suppressed: false,
        });
        assert_eq!(probe_proxy["IPv4"], "203.0.113.5");
        assert_eq!(probe_proxy["fakeip_inet4_range"], "198.18.0.0/16");
        assert_eq!(probe_proxy["fakeip_inet6_range"], "fd12::/64");
    }

    #[test]
    fn test_effective_rulesets_dir_and_tls13_and_cidr_explain() {
        let mut settings = crate::store::GlobalSettings {
            lite_mode: false,
            ..Default::default()
        };
        assert_eq!(
            effective_rulesets_dir(&settings),
            std::path::PathBuf::from("/etc/tachyon/rulesets")
        );
        settings.lite_mode = true;
        assert_eq!(
            effective_rulesets_dir(&settings),
            crate::store::runtime_state_dir().join("rulesets")
        );

        let hello = build_tls_client_hello("example.com");
        assert!(hello.len() > 100);
        assert_eq!(hello[0], 0x16);
        assert_eq!(hello[5], 0x01);
        // ClientHello advertises both TLS 1.3 (0x0304) and TLS 1.2 (0x0303)
        assert!(hello.windows(4).any(|w| w == [0x03, 0x04, 0x03, 0x03]));
        assert!(hello.windows(2).any(|w| w == [0xc0, 0x2f]));

        // Synthetic TLS 1.3 ServerHello with supported_versions (0x002b) = 0x0304
        let mut sh = vec![
            0x16, 0x03, 0x03, 0x00, 0x30, 0x02, 0x00, 0x00, 0x2c, 0x03, 0x03,
        ];
        sh.extend_from_slice(&[0u8; 32]); // random
        sh.push(0); // sid len
        sh.extend_from_slice(&[0x13, 0x01, 0x00]); // cipher + comp
        sh.extend_from_slice(&[0x00, 0x06, 0x00, 0x2b, 0x00, 0x02, 0x03, 0x04]);
        let payload_len = (sh.len() - 5) as u16;
        sh[3..5].copy_from_slice(&payload_len.to_be_bytes());
        let hs_len = (sh.len() - 9) as u32;
        sh[6] = ((hs_len >> 16) & 0xff) as u8;
        sh[7] = ((hs_len >> 8) & 0xff) as u8;
        sh[8] = (hs_len & 0xff) as u8;
        assert_eq!(inspect_tls_server_hello(&sh), (true, true));

        // Synthetic TLS 1.2 ServerHello without supported_versions 0x0304
        let mut sh12 = vec![
            0x16, 0x03, 0x03, 0x00, 0x2c, 0x02, 0x00, 0x00, 0x28, 0x03, 0x03,
        ];
        sh12.extend_from_slice(&[0u8; 32]);
        sh12.extend_from_slice(&[0x00, 0xc0, 0x2f, 0x00, 0x00, 0x00]);
        assert_eq!(inspect_tls_server_hello(&sh12), (true, false));

        // TLS Alert is not treated as ServerHello
        assert_eq!(
            inspect_tls_server_hello(&[0x15, 0x03, 0x03, 0x00, 0x02, 0x02, 70]),
            (false, false)
        );

        let mut store = RouterStoreData::default();
        store.sections[0].enabled = true;
        store.sections[0].action = "proxy".to_string();
        store.sections[0].exclude_subnets = vec!["10.20.0.0/16".to_string()];
        let excl_res = explain_route(&store, "192.168.1.50", "10.20.30.40", 443, "tcp");
        assert_eq!(excl_res.matched_section, "Прямой маршрут (Direct)");
    }

    #[test]
    fn test_excluded_domain_prefixes_and_proxy_probe_helpers() {
        let store = RouterStoreData {
            sections: vec![RoutingSection {
                id: "sec_blk".to_string(),
                enabled: true,
                label: "Block".to_string(),
                action: "block".to_string(),
                connection_type: "block".to_string(),
                user_domains: vec!["example.com".to_string()],
                exclude_domains: vec![
                    "full:good.example.com".to_string(),
                    "keyword:safe".to_string(),
                ],
                ..Default::default()
            }],
            ..Default::default()
        };
        let res_good = explain_route(&store, "192.168.1.50", "good.example.com", 443, "tcp");
        assert_ne!(res_good.selected_outbound, "block");
        let res_bad = explain_route(&store, "192.168.1.50", "bad.example.com", 443, "tcp");
        assert_eq!(res_bad.selected_outbound, "block");

        assert_eq!(
            mask_proxy_probe_ip("203.0.113.42\n").as_deref(),
            Some("X.X.X.42")
        );
        assert!(is_retryable_proxy_probe_error("HTTP 429 Too Many Requests"));
        assert!(!is_retryable_proxy_probe_error("203.0.113.42"));

        let cfg_with_diag = json!({
            "inbounds": [
                { "tag": "service-mixed-in", "listen_port": 4534 },
                { "tag": "tg-bot-in", "listen_port": 4535 },
                { "tag": "diag-proxy-in", "listen_port": 4536 }
            ],
            "route": {
                "rules": [
                    { "inbound": ["tg-bot-in"], "outbound": "direct" },
                    { "inbound": ["diag-proxy-in"], "outbound": "sel-Main" }
                ]
            }
        })
        .to_string();
        assert_eq!(read_fakeip_probe_proxy_port_from_str(&cfg_with_diag), 4536);

        let cfg_fallback = json!({
            "inbounds": [
                { "tag": "service-mixed-in", "listen_port": 4534 },
                { "tag": "tg-bot-in", "listen_port": 4535 }
            ],
            "route": {
                "rules": [
                    { "inbound": ["tg-bot-in"], "outbound": "direct" }
                ]
            }
        })
        .to_string();
        assert_eq!(read_fakeip_probe_proxy_port_from_str(&cfg_fallback), 4534);
    }

    #[test]
    fn test_community_subnet_ip_match_refilter_and_aliases() {
        let uniq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("tachyon_diag_sub_{}_{uniq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("community-subnets-refilter.lst"),
            "203.0.113.0/24\n2001:db8:4::/48\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("community-subnets-antifilter.lst"),
            "198.51.100.10\n",
        )
        .unwrap();

        let dirs = vec![dir.clone()];
        assert!(check_community_ip_match_in_dirs(
            "203.0.113.42",
            "refilter",
            &dirs
        ));
        assert!(check_community_ip_match_in_dirs(
            "2001:db8:4::99",
            "refilter",
            &dirs
        ));
        assert!(check_community_ip_match_in_dirs(
            "198.51.100.10",
            "antifilter_community",
            &dirs
        ));
        assert!(!check_community_ip_match_in_dirs(
            "198.51.100.11",
            "antifilter_community",
            &dirs
        ));

        let cond_on = crate::store::TrafficCondition {
            id: "c1".to_string(),
            enabled: true,
            name: "Refilter".to_string(),
            community_lists: vec!["refilter".to_string(), "antifilter_community".to_string()],
            community_subnets: true,
            ..Default::default()
        };
        assert!(match_condition_community_lists_in_dirs(&cond_on, "203.0.113.42", &dirs).is_some());

        let cond_off = crate::store::TrafficCondition {
            community_subnets: false,
            ..cond_on
        };
        assert!(
            match_condition_community_lists_in_dirs(&cond_off, "203.0.113.42", &dirs).is_none()
        );

        let cond_explicit = crate::store::TrafficCondition {
            id: "c2".to_string(),
            enabled: true,
            name: "RefilterSub".to_string(),
            community_subnets: false,
            rule_set_with_subnets: vec!["refilter".to_string()],
            ..Default::default()
        };
        assert!(
            match_condition_community_lists_in_dirs(&cond_explicit, "203.0.113.42", &dirs)
                .is_some()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_rule_set_content_match_reads_list_files() {
        let uniq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("tachyon_diag_trs_{}_{uniq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("rutracker_lampa.lst"),
            "# comment\nrutracker.org\nother-tracker.example\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("json_only-ruleset.json"),
            r#"{"rules":[{"domain_suffix":["json-tracker.example"]}]}"#,
        )
        .unwrap();

        let cond = crate::store::TrafficCondition {
            id: "c_content".to_string(),
            enabled: true,
            name: "ContentCheck".to_string(),
            condition_type: "atomic".to_string(),
            rule_set: vec![
                "trs-rutracker_lampa".to_string(),
                "trs-json_only".to_string(),
            ],
            ..Default::default()
        };
        let dirs = [dir.clone()];

        // домен из содержимого .lst матчится как суффикс домена
        let hit = match_condition_community_lists_in_dirs(&cond, "rutracker.org", &dirs);
        assert!(
            hit.as_deref()
                .is_some_and(|r| r.contains("rutracker_lampa")),
            "{hit:?}"
        );
        assert!(
            match_condition_community_lists_in_dirs(&cond, "new.rutracker.org", &dirs).is_some()
        );
        // содержимое *-ruleset.json тоже проверяется
        assert!(
            match_condition_community_lists_in_dirs(&cond, "cdn.json-tracker.example", &dirs)
                .is_some()
        );
        // прочитанные списки без совпадений — явное несовпадение, а не неопределённость
        assert!(match_condition_community_lists_in_dirs(&cond, "example.org", &dirs).is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_route_explain_marks_missing_ruleset_content_undetermined() {
        let store = RouterStoreData {
            sections: vec![RoutingSection {
                id: "sec_proxy_573".to_string(),
                enabled: true,
                label: "Proxy 573".to_string(),
                action: "proxy".to_string(),
                connection_type: "vless".to_string(),
                condition_refs: vec!["cond_missing_content".to_string()],
                ..Default::default()
            }],
            conditions: vec![TrafficCondition {
                id: "cond_missing_content".to_string(),
                enabled: true,
                name: "Missing content".to_string(),
                condition_type: "atomic".to_string(),
                rule_set: vec!["trs_missing_content_573".to_string()],
                ..Default::default()
            }],
            ..Default::default()
        };

        let res = explain_route(&store, "192.168.1.50", "rutracker.org", 443, "tcp");
        // содержимое списка прочитать нельзя — исход неопределённый, а не определённый Direct
        assert_eq!(res.matched_condition_id, "unknown");
        assert_eq!(res.matched_section_id, "unknown");
        assert!(
            res.matched_reason.contains("trs_missing_content_573"),
            "{}",
            res.matched_reason
        );
        assert!(
            res.matched_reason.contains("неопределённый"),
            "{}",
            res.matched_reason
        );
        assert!(res.trace_steps.iter().any(|s| s.contains("неопределённый")));
    }

    #[tokio::test]
    async fn test_diagnostics_english_mode_contains_no_cyrillic() {
        let uniq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("tachyon_diag_en_{}_{uniq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let state = crate::store::AppState::load_or_create(dir.join("store.json")).unwrap();
        {
            let mut d = state.data.write().await;
            d.settings.lang = "en".to_string();
            d.sections[0].enabled = true;
        }
        let d_snapshot = state.data.read().await.clone();

        let has_cyrillic = |s: &str| s.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c));

        let doc = run_local_doctor(&state).await;
        assert!(
            !has_cyrillic(&doc.summary),
            "doctor summary must be English: {}",
            doc.summary
        );
        for sub in &doc.subsystems {
            let txt = sub.to_string();
            assert!(!has_cyrillic(&txt), "doctor subsystem has Cyrillic: {txt}");
        }
        for finding in &doc.findings {
            assert!(
                !has_cyrillic(&finding.title)
                    && !has_cyrillic(&finding.detail)
                    && !has_cyrillic(&finding.quick_fix_label),
                "doctor finding has Cyrillic: {finding:?}"
            );
        }

        let leak = run_leak_check(&state, None).await;
        let verdict = leak.get("verdict").and_then(Value::as_str).unwrap_or("");
        assert!(
            !has_cyrillic(verdict),
            "leak verdict has Cyrillic: {verdict}"
        );

        let table = MacIpTable::default();
        let mut trace = build_route_trace_json_with_mac_table(&RouteTraceInput {
            d: &d_snapshot,
            client_ip: "192.168.1.50",
            domain: "example.org",
            target_or_ip: "",
            port: 443,
            protocol: "tcp",
            nft_active: true,
            wan6_available: false,
            mac_table: &table,
        });
        assert!(!has_cyrillic(
            trace["explanation"]["en"].as_str().unwrap_or("")
        ));
        // Strip compatibility Russian field before scanning the whole trace JSON for Cyrillic
        if let Some(exp) = trace.get_mut("explanation").and_then(Value::as_object_mut) {
            exp.remove("ru");
        }
        let trace_str = trace.to_string();
        assert!(
            !has_cyrillic(&trace_str),
            "route trace in EN mode contains Cyrillic: {trace_str}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_causal_suppression_wan_clock_and_core_stopped() {
        let mut wan_findings = vec![
            DoctorFinding {
                id: "wan_down".into(),
                severity: "critical".into(),
                subsystem: "wan".into(),
                title: "WAN down".into(),
                quick_fix_id: "fix_wan_interface".into(),
                ..Default::default()
            },
            DoctorFinding {
                id: "dns_unhealthy".into(),
                severity: "critical".into(),
                subsystem: "dns".into(),
                title: "DNS fail".into(),
                quick_fix_id: "flush_core_dns".into(),
                ..Default::default()
            },
            DoctorFinding {
                id: "outbound_err_tcp_reset_p1".into(),
                severity: "warning".into(),
                subsystem: "outbounds".into(),
                title: "Outbound fail".into(),
                quick_fix_id: "reset_outbound_pool:p1".into(),
                ..Default::default()
            },
        ];
        let roots = apply_causal_suppression(&mut wan_findings, false);
        assert_eq!(roots, vec!["WAN down".to_string()]);
        assert!(wan_findings[0].root_cause);
        assert_eq!(wan_findings[1].suppressed_by.as_deref(), Some("wan_down"));
        assert_eq!(wan_findings[2].suppressed_by.as_deref(), Some("wan_down"));

        let mut clock_findings = vec![
            DoctorFinding {
                id: "clock_skew".into(),
                severity: "critical".into(),
                subsystem: "time".into(),
                title: "Clock skew".into(),
                quick_fix_id: "fix_system_time".into(),
                ..Default::default()
            },
            DoctorFinding {
                id: "outbound_err_reality_auth_fail_v1".into(),
                severity: "warning".into(),
                subsystem: "outbounds".into(),
                title: "Reality fail".into(),
                quick_fix_id: "reset_outbound_pool:v1".into(),
                ..Default::default()
            },
        ];
        apply_causal_suppression(&mut clock_findings, false);
        assert_eq!(
            clock_findings[1].suppressed_by.as_deref(),
            Some("clock_skew")
        );

        let mut core_findings = vec![
            DoctorFinding {
                id: "core_stopped".into(),
                severity: "critical".into(),
                subsystem: "core".into(),
                title: "Core stopped".into(),
                quick_fix_id: "restart_core".into(),
                ..Default::default()
            },
            DoctorFinding {
                id: "config_drift".into(),
                severity: "warning".into(),
                subsystem: "config_sync".into(),
                title: "Config drift".into(),
                quick_fix_id: "hot_reload_core".into(),
                ..Default::default()
            },
        ];
        apply_causal_suppression(&mut core_findings, false);
        assert_eq!(
            core_findings[1].suppressed_by.as_deref(),
            Some("core_stopped")
        );
    }

    #[test]
    fn test_risk_tiers_rag_and_incident_memory_cap() {
        assert_eq!(quick_fix_risk_tier("trim_core_memory"), "safe");
        assert_eq!(
            quick_fix_risk_tier("reset_outbound_pool:node1"),
            "disruptive"
        );
        assert_eq!(quick_fix_risk_tier("switch_to_doh"), "config_change");

        #[cfg(feature = "ai-doctor")]
        {
            let hits = search_knowledge_docs("FakeIP eviction dns");
            assert!(!hits.is_empty());
            assert_eq!(hits[0]["id"], "08_DNS_AND_FAKEIP");
        }

        let inc_path = std::env::temp_dir().join(format!(
            "tachyon-incidents-test-{}.json",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&inc_path);
        for i in 0..35 {
            append_incident_in(
                &inc_path,
                IncidentRecord {
                    id: format!("inc-{i}"),
                    timestamp: 1_700_000_000 + i,
                    subsystem: "dns".into(),
                    root_cause: "dns fail".into(),
                    fix_id: "flush_core_dns".into(),
                    before_ok: false,
                    after_ok: true,
                    rolled_back: false,
                    outcome: "verified_ok".into(),
                    detail: "Bearer secret_val_xyz".into(),
                    trigger: "manual".into(),
                    before_findings: 1,
                    after_findings: 0,
                    duration_ms: 42,
                },
            );
        }
        let loaded = load_incidents_from(&inc_path);
        assert_eq!(loaded.len(), MAX_INCIDENTS);
        assert_eq!(loaded[0].id, "inc-5");
        assert!(!loaded[0].detail.contains("secret_val_xyz"));
        let _ = std::fs::remove_file(&inc_path);
    }

    #[tokio::test]
    async fn test_apply_quick_fix_verified_dry_run_and_cooldown() {
        let dir = std::env::temp_dir().join(format!("tachyon-qfix-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
        let core = CoreManager::new(Arc::clone(&state));

        let dry = Box::pin(apply_quick_fix_verified(
            &state,
            &core,
            "trim_core_memory",
            true,
            false,
        ))
        .await
        .unwrap();
        assert!(dry.ok);
        assert!(dry.dry_run);
        assert_eq!(dry.risk_tier, "safe");

        let first = Box::pin(apply_quick_fix_verified(
            &state,
            &core,
            "trim_core_memory",
            false,
            false,
        ))
        .await
        .unwrap();
        assert!(first.ok);
        assert!(!first.cooldown_blocked);

        let second = Box::pin(apply_quick_fix_verified(
            &state,
            &core,
            "trim_core_memory",
            false,
            false,
        ))
        .await
        .unwrap();
        assert!(!second.ok);
        assert!(second.cooldown_blocked);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_has_true_failover_backup_ignores_healthy_least_test() {
        let healthy_least_test = json!({
            "any_on_backup": true,
            "groups": [{
                "tag": "bal-main",
                "type": "URLTest",
                "mode": "least_test",
                "primary": "de-1",
                "current": "uk-1",
                "on_backup": true,
                "primary_healthy": true,
                "primary_failures": 0,
                "primary_quarantine_rem_s": 0
            }]
        });
        assert!(!has_true_failover_backup(Some(&healthy_least_test)));

        let true_failover = json!({
            "any_on_backup": true,
            "groups": [{
                "tag": "fo-main",
                "type": "URLTest",
                "mode": "failover",
                "primary": "de-1",
                "current": "uk-1",
                "on_backup": true,
                "primary_healthy": true,
                "primary_failures": 0,
                "primary_quarantine_rem_s": 0
            }]
        });
        assert!(has_true_failover_backup(Some(&true_failover)));

        let unhealthy_least_test = json!({
            "any_on_backup": true,
            "groups": [{
                "tag": "bal-main",
                "type": "URLTest",
                "mode": "least_test",
                "primary": "de-1",
                "current": "uk-1",
                "on_backup": true,
                "primary_healthy": false,
                "primary_failures": 2,
                "primary_quarantine_rem_s": 0
            }]
        });
        assert!(!has_true_failover_backup(Some(&unhealthy_least_test)));

        let manual_selector = json!({
            "any_on_backup": true,
            "groups": [{
                "tag": "sel-main",
                "type": "Selector",
                "mode": "selector",
                "primary": "de-1",
                "current": "uk-1",
                "on_backup": true,
                "primary_healthy": false,
                "primary_failures": 3,
                "primary_quarantine_rem_s": 10
            }]
        });
        assert!(!has_true_failover_backup(Some(&manual_selector)));

        let priority_failover = json!({
            "any_on_backup": true,
            "groups": [{
                "tag": "bal-prio",
                "type": "URLTest",
                "mode": "priority",
                "primary": "de-1",
                "current": "uk-1",
                "on_backup": true,
                "primary_healthy": false,
                "primary_failures": 1,
                "primary_quarantine_rem_s": 0
            }]
        });
        assert!(has_true_failover_backup(Some(&priority_failover)));
    }

    #[test]
    fn test_local_doctor_ignores_builtin_block_outbound_and_blocked_by_outbound() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt");
        let tmp =
            std::env::temp_dir().join(format!("tachyon_doctor_block_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).expect("mkdir");
        let state = AppState::load_or_create(tmp.join("tachyon.json")).expect("state");
        let health = json!({
            "outbounds": [
                {
                    "tag": "block",
                    "dial_ok": 0,
                    "dial_fail": 1455,
                    "last_err_class": "io_other",
                    "last_err_detail": "blocked by outbound"
                },
                {
                    "tag": "vless-de",
                    "dial_ok": 120,
                    "dial_fail": 0,
                    "last_err_class": ""
                }
            ]
        });
        let report = rt.block_on(build_doctor_report(
            &state,
            None,
            Some(health),
            None,
            None,
            None,
        ));
        assert!(
            !report
                .findings
                .iter()
                .any(|f| f.id.contains("block") || f.quick_fix_id.contains("block")),
            "builtin block outbound must not trigger failure findings: {:?}",
            report.findings
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_explain_route_section_excluded_ips_allows_later_section() {
        let mut store = RouterStoreData::default();
        store.outbound_sources.clear();
        store.sections.clear();
        store.conditions.clear();
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "s1".to_string(),
            enabled: true,
            source_type: "socks".to_string(),
            server: "198.51.100.1".to_string(),
            server_port: 1080,
            ..Default::default()
        });
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "s2".to_string(),
            enabled: true,
            source_type: "socks".to_string(),
            server: "198.51.100.2".to_string(),
            server_port: 1081,
            ..Default::default()
        });
        store.sections.push(crate::store::RoutingSection {
            id: "sec1".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["s1".to_string()],
            excluded_ips: vec!["192.168.1.50".to_string()],
            user_domains: vec!["example.com".to_string()],
            ..Default::default()
        });
        store.sections.push(crate::store::RoutingSection {
            id: "sec2".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["s2".to_string()],
            user_domains: vec!["example.com".to_string()],
            ..Default::default()
        });

        let excluded_res = explain_route(&store, "192.168.1.50", "example.com", 443, "tcp");
        assert_eq!(excluded_res.matched_section_id, "sec2");
        assert_eq!(excluded_res.resolved_outbound, "s2");

        let other_res = explain_route(&store, "192.168.1.51", "example.com", 443, "tcp");
        assert_eq!(other_res.matched_section_id, "sec1");
        assert_eq!(other_res.resolved_outbound, "s1");
    }

    #[test]
    fn test_flow_offload_guard_quick_fix_and_file_check() {
        assert!(is_known_quick_fix("sync_flow_offload_guard"));
        assert_eq!(quick_fix_risk_tier("sync_flow_offload_guard"), "safe");

        let store = RouterStoreData::default();
        let dir = std::env::temp_dir().join(format!("tachyon_diag_offload_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let inc_file = dir.join("ruleset-post").join("10-tachyon-offload.nft");
        let legacy_file = dir
            .join("chain-pre")
            .join("forward")
            .join("10-tachyon-offload.nft");
        unsafe {
            std::env::set_var("TACHYON_FW4_INCLUDE_ROOT", &dir);
        }
        assert!(!flow_offload_guard_installed(&store, false));
        std::fs::create_dir_all(inc_file.parent().unwrap()).unwrap();
        std::fs::write(
            &inc_file,
            "insert rule inet fw4 forward meta mark & 0x20000000 != 0 ct state established,related accept\n",
        )
        .unwrap();
        assert!(!flow_offload_guard_installed(&store, false));
        std::fs::write(
            &inc_file,
            crate::net_stack::compile_fw4_flow_offload_guard(&store, false),
        )
        .unwrap();
        assert!(flow_offload_guard_installed(&store, false));
        std::fs::create_dir_all(legacy_file.parent().unwrap()).unwrap();
        std::fs::write(
            &legacy_file,
            "meta mark & 0x20000000 != 0 ct state established,related accept\n",
        )
        .unwrap();
        assert!(!flow_offload_guard_installed(&store, false));
        unsafe {
            std::env::remove_var("TACHYON_FW4_INCLUDE_ROOT");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_doctor_fix_and_disruptive_quick_fix_risk_tiers() {
        assert!(is_known_quick_fix("doctor_fix"));
        assert_eq!(quick_fix_risk_tier("restore_native_internet"), "disruptive");
        assert_eq!(quick_fix_risk_tier("enable_safe_bypass"), "disruptive");
        assert_eq!(quick_fix_risk_tier("flush_nftables"), "disruptive");
        assert_eq!(quick_fix_risk_tier("fix_resolv_symlink"), "disruptive");
    }

    #[test]
    fn test_assemble_doctor_report_no_false_config_drift_on_mismatched_hash_format() {
        let dir = std::env::temp_dir().join(format!("tachyon_diag_drift_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let state = AppState::load_or_create(dir.join("store.json")).unwrap();
        let store = RouterStoreData::default();

        let mut live = crate::store::LiveTelemetry {
            core_running: true,
            nft_table_active: true,
            wan_healthy: true,
            dns_healthy: true,
            desired_config_digest: "abc123desired".to_string(),
            applied_config_digest: "xyz789core".to_string(),
            config_drift: false,
            ..Default::default()
        };
        let health = json!({ "config_state": { "digest": "xyz789core" } });
        let report_clean = assemble_doctor_report(
            &state,
            &store,
            &live,
            None,
            Some(health.clone()),
            None,
            None,
            None,
            false,
            "",
            true,
        );
        assert!(
            !report_clean.findings.iter().any(|f| f.id == "config_drift"),
            "mismatched digest string formats must not raise false config_drift when watchdog reports false"
        );

        live.config_drift = true;
        let report_drift = assemble_doctor_report(
            &state,
            &store,
            &live,
            None,
            Some(health),
            None,
            None,
            None,
            false,
            "",
            true,
        );
        assert!(
            report_drift.findings.iter().any(|f| f.id == "config_drift"),
            "real watchdog config_drift must still produce finding"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_entware_diagnostics_no_false_openwrt_alerts_and_reports_entware_issues() {
        use crate::platform::{FirewallKind, PlatformKind, StorageInfo, StorageKind};

        let dir = std::env::temp_dir().join(format!("tachyon_diag_entware_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let state = AppState::load_or_create(dir.join("store.json")).unwrap();
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tproxy".to_string();
        store.settings.smart_queue = true;

        let live_ok = crate::store::LiveTelemetry {
            core_running: true,
            nft_table_active: true,
            wan_healthy: true,
            dns_healthy: true,
            ..Default::default()
        };
        let pctx_healthy = PlatformDoctorContext {
            platform: PlatformKind::KeeneticEntware,
            firewall_kind: FirewallKind::Iptables,
            storage: StorageInfo {
                kind: StorageKind::UsbExternal,
                fs_type: "ext4".to_string(),
                mount_point: "/opt".to_string(),
                device: "/dev/sda1".to_string(),
                is_posix: true,
            },
            runtime_dir: PathBuf::from("/var/run/tachyon"),
            runtime_tmpfs_ok: true,
            has_iptables: true,
            has_ipset: true,
            has_dev_tun: true,
        };
        let report_ok = assemble_doctor_report_with_platform(
            &state,
            &store,
            &live_ok,
            None,
            None,
            None,
            None,
            None,
            true,
            "",
            false,
            false,
            &pctx_healthy,
        );
        for forbidden in [
            "flow_offloading_conflict",
            "flow_offloading_guard_missing",
            "odhcpd_ipv6_dns_missing",
            "dnsmasq_cascade_broken",
            "resolv_conf_invalid",
            "entware_non_posix_storage",
            "entware_runtime_not_tmpfs",
            "keenetic_tproxy_ppe_hint",
        ] {
            assert!(
                !report_ok.findings.iter().any(|f| f.id == forbidden),
                "unexpected finding '{forbidden}' on healthy Keenetic Entware: {:?}",
                report_ok.findings
            );
        }

        let mut live_with_noise = live_ok.clone();
        live_with_noise.recent_flight_failures = 7;
        live_with_noise.anomalies_count = 4;
        let report_noise = assemble_doctor_report_with_platform(
            &state,
            &store,
            &live_with_noise,
            None,
            None,
            None,
            None,
            None,
            true,
            "",
            false,
            false,
            &pctx_healthy,
        );
        assert!(
            !report_noise
                .findings
                .iter()
                .any(|f| f.id == "keenetic_tproxy_ppe_hint"),
            "keenetic_tproxy_ppe_hint must not trigger solely on flight failures/anomalies when TProxy hooks are active"
        );

        // Now simulate broken Entware environment: FAT32 USB, /opt/tmp runtime, missing ipset, inactive iptables chains
        let live_bad = crate::store::LiveTelemetry {
            core_running: true,
            nft_table_active: false,
            wan_healthy: true,
            dns_healthy: true,
            ..Default::default()
        };
        let pctx_bad = PlatformDoctorContext {
            platform: PlatformKind::KeeneticEntware,
            firewall_kind: FirewallKind::Iptables,
            storage: StorageInfo {
                kind: StorageKind::UsbExternal,
                fs_type: "vfat".to_string(),
                mount_point: "/opt".to_string(),
                device: "/dev/sda1".to_string(),
                is_posix: false,
            },
            runtime_dir: PathBuf::from("/opt/tmp/tachyon"),
            runtime_tmpfs_ok: false,
            has_iptables: false,
            has_ipset: false,
            has_dev_tun: false,
        };
        let report_bad = assemble_doctor_report_with_platform(
            &state, &store, &live_bad, None, None, None, None, None, true, "", false, false,
            &pctx_bad,
        );
        for expected in [
            "entware_iptables_missing",
            "entware_ipset_missing",
            "entware_runtime_not_tmpfs",
            "entware_non_posix_storage",
            "keenetic_tproxy_ppe_hint",
        ] {
            assert!(
                report_bad.findings.iter().any(|f| f.id == expected),
                "missing expected Entware finding '{expected}': {:?}",
                report_bad
                    .findings
                    .iter()
                    .map(|f| &f.id)
                    .collect::<Vec<_>>()
            );
        }
        assert!(is_known_quick_fix("reconcile_firewall"));
        assert_eq!(quick_fix_risk_tier("reconcile_firewall"), "disruptive");

        let fw_node = report_ok
            .pipeline_nodes
            .iter()
            .find(|n| n.get("id").and_then(Value::as_str) == Some("nftables"))
            .expect("firewall pipeline node");
        assert_eq!(
            fw_node.get("label").and_then(Value::as_str),
            Some("iptables")
        );

        let subs_json = serde_json::to_string(&report_ok.subsystems).unwrap();
        let sub_dns = report_ok
            .subsystems
            .iter()
            .find(|s| {
                s.get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|n| n.starts_with("3."))
            })
            .expect("subsystem 3");
        let sub_dns_detail = sub_dns.get("detail").and_then(Value::as_str).unwrap_or("");
        assert!(
            sub_dns_detail.contains("127.0.0.1:1053"),
            "expected 127.0.0.1:1053 in {sub_dns_detail}"
        );
        assert!(
            !sub_dns_detail.contains("127.0.0.42:53"),
            "unexpected 127.0.0.42:53 in {sub_dns_detail}"
        );

        let sub_13 = report_ok
            .subsystems
            .iter()
            .find(|s| {
                s.get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|n| n.starts_with("13."))
            })
            .expect("subsystem 13");
        let sub_13_str = serde_json::to_string(sub_13).unwrap();
        assert!(
            sub_13_str.contains("TACHYON_DNS_NAT"),
            "expected TACHYON_DNS_NAT in {sub_13_str}"
        );
        assert!(
            sub_13_str.contains("127.0.0.1:1053"),
            "expected 127.0.0.1:1053 in {sub_13_str}"
        );
        assert!(
            !sub_13_str.to_lowercase().contains("dnsmasq"),
            "unexpected dnsmasq in {sub_13_str}"
        );
        assert_eq!(
            sub_13.get("fix_id").and_then(Value::as_str),
            Some("reconcile_firewall")
        );

        let sub_15 = report_ok
            .subsystems
            .iter()
            .find(|s| {
                s.get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|n| n.starts_with("15."))
            })
            .expect("subsystem 15");
        let sub_15_str = serde_json::to_string(sub_15).unwrap();
        assert!(
            !sub_15_str.contains("Flow Offloading"),
            "unexpected Flow Offloading in {sub_15_str}"
        );
        assert_eq!(
            sub_15.get("fix_id").and_then(Value::as_str),
            Some("reconcile_firewall")
        );
        assert!(
            !subs_json.contains("127.0.0.42:53"),
            "unexpected 127.0.0.42:53 in {subs_json}"
        );

        let live_dns_bad = crate::store::LiveTelemetry {
            core_running: true,
            nft_table_active: true,
            wan_healthy: true,
            dns_healthy: false,
            dns_fail_streak: 2,
            ..Default::default()
        };
        let report_dns_bad = assemble_doctor_report_with_platform(
            &state,
            &store,
            &live_dns_bad,
            None,
            None,
            None,
            None,
            None,
            true,
            "",
            false,
            false,
            &pctx_healthy,
        );
        let dns_finding = report_dns_bad
            .findings
            .iter()
            .find(|f| f.id == "dns_unhealthy")
            .expect("dns_unhealthy finding");
        assert!(
            dns_finding.title.contains("127.0.0.1:1053"),
            "unexpected dns_unhealthy title: {}",
            dns_finding.title
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_normalize_route_target_urls_ports_and_ipv6() {
        assert_eq!(
            normalize_route_target("https://Example.COM:8443/path?a=1", 443),
            ("Example.COM".to_string(), 8443)
        );
        assert_eq!(
            normalize_route_target("http://example.org/hello", 443),
            ("example.org".to_string(), 443)
        );
        assert_eq!(
            normalize_route_target("[2001:4860:4860::8888]:853", 443),
            ("2001:4860:4860::8888".to_string(), 853)
        );
        assert_eq!(
            normalize_route_target("2001:4860:4860::8888", 443),
            ("2001:4860:4860::8888".to_string(), 443)
        );
        assert_eq!(
            normalize_route_target("1.1.1.1:8080", 443),
            ("1.1.1.1".to_string(), 8080)
        );
    }

    #[test]
    fn test_explain_route_global_excluded_ips_private_ip_full_tunnel_and_bypass_before_match_all() {
        let mut store = RouterStoreData::default();
        store.settings.excluded_ips = vec!["192.168.1.250".to_string()];
        store.settings.routing_strategy = "full_tunnel".to_string();
        store.settings.default_tunnel_section = "sec_proxy".to_string();
        store.sections = vec![
            RoutingSection {
                id: "sec_bypass".to_string(),
                enabled: true,
                label: "Bypass RU".to_string(),
                action: "bypass".to_string(),
                connection_type: "bypass".to_string(),
                user_domains: vec!["example.ru".to_string()],
                outbound_source_refs: vec!["stale-proxy".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "sec_proxy".to_string(),
                enabled: true,
                label: "Main Proxy".to_string(),
                action: "connection".to_string(),
                connection_type: "proxy".to_string(),
                user_domains: vec!["proxy-only.example".to_string()],
                outbound_source_refs: vec!["vless-nl".to_string()],
                match_all: true,
                ..Default::default()
            },
        ];

        // 1. Global excluded client always gets direct.
        let excl = explain_route(&store, "192.168.1.250", "youtube.com", 443, "tcp");
        assert_eq!(excl.matched_section_id, "excluded_client");
        assert_eq!(excl.selected_outbound, "direct");
        let excl_json =
            build_route_trace_json(&store, "192.168.1.250", "youtube.com", "", 443, "tcp", true);
        assert_eq!(
            excl_json["stages"]["1_client_classification"]["is_excluded"],
            true
        );
        assert_eq!(
            excl_json["stages"]["7_engine_outbound"]["server_address"],
            ""
        );

        // 2. Private/LAN destination never gets hijacked by match_all.
        let lan = explain_route(&store, "192.168.1.50", "192.168.1.1", 80, "tcp");
        assert_eq!(lan.matched_section_id, "local_lan");
        assert_eq!(lan.selected_outbound, "direct");
        let lan_json =
            build_route_trace_json(&store, "192.168.1.50", "192.168.1.1", "", 80, "tcp", true);
        assert_eq!(lan_json["verdict"], "local");
        assert_eq!(
            lan_json["stages"]["2_target_classification"]["is_private_ip"],
            true
        );
        assert_eq!(
            lan_json["stages"]["5_nftables_interception"]["intercepted"],
            false
        );

        // 3. Bypass section before match_all resolves to direct even with stale outbound_source_refs.
        let byp = explain_route(
            &store,
            "192.168.1.50",
            "https://sub.example.ru/test",
            443,
            "tcp",
        );
        assert_eq!(byp.matched_section_id, "sec_bypass");
        assert_eq!(byp.selected_outbound, "direct");
        let byp_json = build_route_trace_json(
            &store,
            "192.168.1.50",
            "https://sub.example.ru/test",
            "",
            443,
            "tcp",
            true,
        );
        assert_eq!(byp_json["verdict"], "direct");
        assert_eq!(byp_json["stages"]["4_dns_decision"]["mode"], "realip");
        assert_eq!(
            byp_json["stages"]["7_engine_outbound"]["server_address"],
            ""
        );

        // 4. Non-bypass traffic hits match_all proxy.
        let prx = explain_route(&store, "192.168.1.50", "example.com", 443, "tcp");
        assert_eq!(prx.matched_section_id, "sec_proxy");
        assert_eq!(prx.selected_outbound, "vless-nl");

        // 5. Full tunnel fallback when match_all is off.
        store.sections[1].match_all = false;
        let ft = explain_route(&store, "192.168.1.50", "unknown.example.org", 443, "tcp");
        assert_eq!(ft.matched_section_id, "sec_proxy");
        assert_eq!(ft.matched_condition_id, "full_tunnel");
        assert_eq!(ft.selected_outbound, "vless-nl");
    }

    #[test]
    fn test_build_route_trace_json_desync_and_tun_mode() {
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tun".to_string();
        store.settings.tun_interface = "tun7".to_string();
        store.sections = vec![RoutingSection {
            id: "sec_desync".to_string(),
            enabled: true,
            label: "Desync".to_string(),
            action: "connection".to_string(),
            connection_type: "desync".to_string(),
            user_domains: vec!["video.example.com".to_string()],
            ..Default::default()
        }];

        let trace = build_route_trace_json(
            &store,
            "192.168.1.100",
            "video.example.com",
            "",
            443,
            "tcp",
            true,
        );
        assert_eq!(trace["verdict"], "desync");
        assert_eq!(trace["stages"]["5_nftables_interception"]["action"], "tun");
        assert_eq!(trace["stages"]["6_policy_routing"]["table"], "tun (tun7)");
        assert_eq!(
            trace["stages"]["7_engine_outbound"]["inbound_tag"],
            "tun-in"
        );
    }

    #[test]
    fn test_trace_rules_two_mode_exact_presence_and_unmatched_leaves() {
        let store = RouterStoreData {
            conditions: vec![
                TrafficCondition {
                    id: "c_dom".to_string(),
                    enabled: true,
                    name: "Example Domain".to_string(),
                    condition_type: "atomic".to_string(),
                    user_domains: vec!["example.com".to_string()],
                    ..Default::default()
                },
                TrafficCondition {
                    id: "c_port".to_string(),
                    enabled: true,
                    name: "HTTPS Port".to_string(),
                    condition_type: "atomic".to_string(),
                    ports: vec!["443".to_string()],
                    ..Default::default()
                },
                TrafficCondition {
                    id: "c_and".to_string(),
                    enabled: true,
                    name: "Domain AND Port".to_string(),
                    condition_type: "all".to_string(),
                    children: vec!["c_dom".to_string(), "c_port".to_string()],
                    ..Default::default()
                },
            ],
            sections: vec![
                RoutingSection {
                    id: "sec_bypass".to_string(),
                    enabled: true,
                    label: "Bypass".to_string(),
                    action: "bypass".to_string(),
                    connection_type: "bypass".to_string(),
                    condition_refs: vec!["c_and".to_string()],
                    ..Default::default()
                },
                RoutingSection {
                    id: "sec_all".to_string(),
                    enabled: true,
                    label: "Catch All".to_string(),
                    action: "connection".to_string(),
                    connection_type: "proxy".to_string(),
                    match_all: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        // Partial input (no port): c_and fails exact_match with unmatched_leaves=["port(443)"],
        // but matches in presence_conditions; winning_section falls through to sec_all.
        let partial = trace_rules_two_mode(
            &store,
            &json!({
                "mode": "presence",
                "search": "sub.example.com",
                "source_ip": "192.168.1.50"
            }),
        );
        assert_eq!(partial["ok"], true);
        assert_eq!(partial["mode"], "presence");
        let pres_conds = partial["presence_conditions"].as_array().unwrap();
        let and_pres = pres_conds.iter().find(|c| c["id"] == "c_and").unwrap();
        assert_eq!(and_pres["exact_match"], false);
        assert_eq!(and_pres["presence_match"], true);
        assert!(!and_pres["unmatched_leaves"].as_array().unwrap().is_empty());

        // Exact input with port=443: sec_bypass wins ahead of sec_all.
        let exact = trace_rules_two_mode(
            &store,
            &json!({
                "mode": "exact",
                "search": "sub.example.com",
                "source_ip": "192.168.1.50",
                "port": "443"
            }),
        );
        assert_eq!(exact["winning_section"]["id"], "sec_bypass");
        let exact_secs = exact["exact_sections"].as_array().unwrap();
        assert_eq!(exact_secs[0]["id"], "sec_bypass");
        assert_eq!(exact_secs[1]["id"], "sec_all");
    }

    #[test]
    fn fix_dnsmasq_dropin_writes_static_hosts_and_removes_on_adguard_mode() {
        let dir = std::env::temp_dir().join(format!("tachyon_diag_dnsmasq_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut store = RouterStoreData::default();
        store.settings.static_hosts = vec!["192.168.1.1 router.lan".to_string()];

        apply_fix_dnsmasq_dropins(&store, std::slice::from_ref(&dir), false);
        let written = std::fs::read_to_string(dir.join("tachyon.conf")).unwrap();
        assert!(written.contains("server=127.0.0.42#53"));
        assert!(written.contains("address=/router.lan/192.168.1.1"));

        apply_fix_dnsmasq_dropins(&store, std::slice::from_ref(&dir), true);
        assert!(
            !dir.join("tachyon.conf").exists(),
            "AdGuard Home mode must remove tachyon.conf"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_dns_selftest_and_redacted_diag_report() {
        let sock = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let addr = sock.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let mut buf = [0u8; 512];
            for _ in 0..2 {
                let (n, peer) = sock.recv_from(&mut buf).await.unwrap();
                let mut resp = buf[..n].to_vec();
                resp[2] = 0x81;
                resp[3] = 0x80; // NOERROR
                resp[6] = 0x00;
                resp[7] = 0x01;
                resp.extend_from_slice(&[
                    0xc0, 0x0c, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00, 0x3c, 0x00, 0x04, 93,
                    184, 216, 34,
                ]);
                let _ = sock.send_to(&resp, peer).await;
            }
        });

        let selftest =
            run_dns_selftest_against(addr, 2, "example.com", std::time::Duration::from_millis(5))
                .await;
        server.await.unwrap();
        assert_eq!(selftest["total"], 2);
        assert_eq!(selftest["ok"], 2);
        assert_eq!(selftest["errors"], 0);

        let dir = std::env::temp_dir().join(format!(
            "tachyon_diag_redacted_{}_{}",
            std::process::id(),
            crate::crypto_gen::generate_hex(4)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let state = AppState::load_or_create(dir.join("store.json")).unwrap();
        #[cfg(feature = "tg-bot")]
        {
            let mut w = state.data.write().await;
            w.telegram.bot_token = "123456:SECRET_TELEGRAM_TOKEN".to_string();
        }
        let core = crate::core_mgr::CoreManager::new(Arc::clone(&state));
        let diag = build_diag_report(&state, &core, true).await;
        #[cfg(feature = "tg-bot")]
        {
            let rendered = serde_json::to_string(&diag).unwrap();
            assert!(!rendered.contains("SECRET_TELEGRAM_TOKEN"));
        }
        assert!(diag.get("config_plan").is_some());
        assert!(diag.get("doctor").is_some());
        assert!(diag.get("nodes_status").is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_normalize_route_target_multibyte_utf8_no_panic() {
        assert_eq!(
            normalize_route_target("0.рф", 443),
            ("0.рф".to_string(), 443)
        );
        assert_eq!(normalize_route_target("яюэ", 443), ("яюэ".to_string(), 443));
        assert_eq!(
            normalize_route_target("https://0.рф/путь", 443),
            ("0.рф".to_string(), 443)
        );
    }

    #[test]
    fn test_speedtest_and_mtu_helpers() {
        assert_eq!(
            speedtest_mirror_url("selectel", 1024),
            "https://speedtest.selectel.ru/100MB"
        );
        assert_eq!(
            speedtest_mirror_url("cachefly", 1024),
            "https://cachefly.cachefly.net/100mb.test"
        );
        assert_eq!(
            speedtest_mirror_url("cloudflare", 1024),
            "https://speed.cloudflare.com/__down?bytes=1024"
        );
        assert_eq!(
            speedtest_mirror_url("hetzner", 1024),
            "https://fsn1-speed.hetzner.com/100MB.bin"
        );
        assert_eq!(
            speedtest_mirror_url("", 1024),
            "https://speedtest.selectel.ru/100MB"
        );
        assert!(format_speedtest_curl_error(28, "selectel", "").contains("curl 28"));

        let pkt = build_icmp_echo_packet(0x1234, 7, 1400);
        assert_eq!(pkt.len(), 1408);
        assert_eq!(pkt[0], 8);
        assert_eq!(icmp_checksum(&pkt), 0);

        let mut reply_icmp = pkt.clone();
        reply_icmp[0] = 0; // Echo Reply
        assert_eq!(
            parse_icmp_echo_reply(&reply_icmp, false, None, 7),
            IcmpProbeReply::EchoReply
        );
        let mut ip_wrapped = vec![0x45u8; 20];
        ip_wrapped.extend_from_slice(&reply_icmp);
        assert_eq!(
            parse_icmp_echo_reply(&ip_wrapped, true, Some(0x1234), 7),
            IcmpProbeReply::EchoReply
        );
        let frag_needed = [3u8, 4, 0, 0, 0, 0, 5, 160];
        assert_eq!(
            parse_icmp_echo_reply(&frag_needed, false, None, 7),
            IcmpProbeReply::FragNeeded
        );

        assert_eq!(
            extract_ping_rtt_ms("64 bytes from 1.1.1.1: icmp_seq=1 ttl=57 time=14.6 ms"),
            Some(15)
        );
        assert_eq!(
            extract_ping_rtt_ms("Reply from 1.1.1.1: bytes=1400 time<1ms TTL=57"),
            Some(1)
        );
        assert_eq!(MTU_SCAN_SIZES.first().copied(), Some(1460));
        assert_eq!(MTU_SCAN_SIZES.last().copied(), Some(1280));
        let st = get_speedtest_status();
        assert!(st.get("running").is_some());
    }

    #[test]
    fn test_match_list_tag_against_domain_excludes_russia_inside_from_ru_direct() {
        assert!(!match_list_tag_against_domain("russia_inside", "ya.ru"));
        assert!(!match_list_tag_against_domain(
            "russia_inside",
            "gosuslugi.ru"
        ));
        assert!(!match_list_tag_against_domain(
            "russia_inside",
            "example.su"
        ));

        for ru_tag in [
            "ru",
            "category-gov-ru",
            "ru_whitelist",
            "ru_only_inside",
            "ru_domains",
        ] {
            assert!(
                match_list_tag_against_domain(ru_tag, "ya.ru"),
                "tag {ru_tag} must match ya.ru"
            );
            assert!(
                match_list_tag_against_domain(ru_tag, "gosuslugi.ru"),
                "tag {ru_tag} must match gosuslugi.ru"
            );
        }

        assert!(match_list_tag_against_domain("twitch_ads", "twitch.tv"));
        assert!(match_list_tag_against_domain("twitch_ads", "www.twitch.tv"));
        assert!(match_list_tag_against_domain("twitch_ads", "gql.twitch.tv"));
        assert!(match_list_tag_against_domain(
            "twitch_ads",
            "usher.ttvnw.net"
        ));
        assert!(match_list_tag_against_domain(
            "twitch_ads",
            "edge.ads.twitch.tv"
        ));
        assert!(!match_list_tag_against_domain(
            "twitch_ads",
            "video-weaver.fra02.hls.ttvnw.net"
        ));
        assert!(!match_list_tag_against_domain(
            "twitch_ads",
            "irc-ws.chat.twitch.tv"
        ));
    }

    #[test]
    fn test_reconcile_route_trace_with_engine_check_corrects_static_mismatch() {
        let mut store = RouterStoreData::default();
        store.settings.lang = "en".to_string();
        store.settings.fakeip_enabled = true;
        store.outbound_sources = vec![crate::store::OutboundSource {
            id: "vless_1".to_string(),
            enabled: true,
            source_type: "vless".to_string(),
            server: "198.51.100.10".to_string(),
            server_port: 443,
            ..Default::default()
        }];
        store.sections = vec![
            RoutingSection {
                id: "dynamic_vpn".to_string(),
                enabled: true,
                label: "Dynamic VPN".to_string(),
                action: "connection".to_string(),
                connection_type: "vless".to_string(),
                community_lists: vec!["russia_inside".to_string()],
                outbound_source_refs: vec!["vless_1".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "sec_bal".to_string(),
                enabled: true,
                label: "Balanced Group".to_string(),
                action: "connection".to_string(),
                connection_type: "proxy".to_string(),
                user_domains: vec!["balanced.example".to_string()],
                balancer_refs: vec!["auto_best".to_string()],
                outbound_source_refs: vec!["vless_1".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "sec_desync".to_string(),
                enabled: true,
                label: "Packet Tune".to_string(),
                action: "connection".to_string(),
                connection_type: "desync".to_string(),
                user_domains: vec!["desync.example".to_string()],
                ..Default::default()
            },
        ];

        // 1. Static falls back to Direct, core routes instagram.com through sel-dynamic_vpn.
        let mut ig_trace = build_route_trace_json(
            &store,
            "192.168.1.50",
            "instagram.com",
            "",
            443,
            "tcp",
            true,
        );
        assert_eq!(ig_trace["selected_outbound"], "direct");
        let engine_proxy = json!({
            "outbound": "sel-dynamic_vpn",
            "matched_rule": "rule_set=trs-russia_inside",
            "rule_evidence": "domain_suffix:instagram.com"
        });
        reconcile_route_trace_with_engine_check(&mut ig_trace, &store, &engine_proxy, true);
        assert_eq!(ig_trace["engine_reconciled"], true);
        assert_eq!(ig_trace["matched_section_id"], "dynamic_vpn");
        assert_eq!(ig_trace["matched_section"], "Dynamic VPN");
        assert_eq!(ig_trace["selected_outbound"], "sel-dynamic_vpn");
        assert_eq!(ig_trace["verdict"], "proxied");
        assert_eq!(
            ig_trace["stages"]["7_engine_outbound"]["outbound_tag"],
            "sel-dynamic_vpn"
        );
        assert_eq!(
            ig_trace["stages"]["7_engine_outbound"]["server_address"],
            "198.51.100.10"
        );
        assert!(
            ig_trace["matched_reason"]
                .as_str()
                .unwrap_or("")
                .contains("trs-russia_inside")
        );
        assert!(
            ig_trace["stages"]["3_section_matching"]["details"]
                .as_str()
                .unwrap_or("")
                .contains("domain_suffix:instagram.com")
        );
        assert!(
            ig_trace["explanation"]["en"]
                .as_str()
                .unwrap_or("")
                .contains("Dynamic VPN")
        );

        // 2. Static mistakenly routes ya.ru via proxy, core sends it direct.
        store.sections[0].match_all = true;
        let mut ya_trace =
            build_route_trace_json(&store, "192.168.1.50", "ya.ru", "", 443, "tcp", true);
        assert_eq!(ya_trace["selected_outbound"], "vless_1");
        let engine_direct = json!({
            "outbound": "direct",
            "matched_rule": "rule_set=trs-ru_whitelist"
        });
        reconcile_route_trace_with_engine_check(&mut ya_trace, &store, &engine_direct, true);
        assert_eq!(ya_trace["engine_reconciled"], true);
        assert_eq!(ya_trace["matched_section"], "Direct Route (Direct)");
        assert_eq!(ya_trace["selected_outbound"], "direct");
        assert_eq!(ya_trace["verdict"], "direct");
        assert_eq!(
            ya_trace["stages"]["7_engine_outbound"]["outbound_tag"],
            "direct"
        );
        assert!(
            ya_trace["matched_reason"]
                .as_str()
                .unwrap_or("")
                .contains("trs-ru_whitelist")
        );

        // 3. RU locale direct label + bal-/desync-/block tags + no-op when already direct.
        let mut ru_trace =
            build_route_trace_json(&store, "192.168.1.50", "ya.ru", "", 443, "tcp", true);
        reconcile_route_trace_with_engine_check(&mut ru_trace, &store, &engine_direct, false);
        assert_eq!(ru_trace["matched_section"], "Прямой маршрут (Direct)");
        assert_eq!(ru_trace["selected_outbound"], "direct");

        // Reconciling already-direct trace with direct keeps engine_reconciled = false.
        reconcile_route_trace_with_engine_check(&mut ru_trace, &store, &engine_direct, false);
        assert_eq!(ru_trace["engine_reconciled"], false);

        let engine_bal = json!({ "outbound": "bal-sec_bal-auto_best" });
        reconcile_route_trace_with_engine_check(&mut ru_trace, &store, &engine_bal, true);
        assert_eq!(ru_trace["engine_reconciled"], true);
        assert_eq!(ru_trace["matched_section"], "Balanced Group");
        assert_eq!(ru_trace["selected_outbound"], "bal-sec_bal-auto_best");

        let engine_desync = json!({ "outbound": "desync-sec-sec_desync" });
        reconcile_route_trace_with_engine_check(&mut ru_trace, &store, &engine_desync, true);
        assert_eq!(ru_trace["engine_reconciled"], true);
        assert_eq!(ru_trace["matched_section"], "Packet Tune");
        assert_eq!(ru_trace["selected_outbound"], "desync-sec-sec_desync");
        assert_eq!(ru_trace["verdict"], "desync");

        let engine_block = json!({ "outbound": "block" });
        reconcile_route_trace_with_engine_check(&mut ru_trace, &store, &engine_block, true);
        assert_eq!(ru_trace["engine_reconciled"], true);
        assert_eq!(ru_trace["selected_outbound"], "block");
        assert_eq!(ru_trace["verdict"], "block");
    }

    #[test]
    fn test_reconcile_route_trace_with_engine_check_binary_trs_block_overrides_static_direct() {
        let store = RouterStoreData::default();
        let mut trace =
            build_route_trace_json(&store, "192.168.1.50", "adsrvr.org", "", 443, "tcp", true);
        assert_eq!(trace["selected_outbound"], "direct");
        let engine_block = json!({
            "outbound": "block",
            "matched_rule": "rule_set=trs-oisd_big"
        });
        reconcile_route_trace_with_engine_check(&mut trace, &store, &engine_block, true);
        assert_eq!(trace["engine_reconciled"], true);
        assert_eq!(trace["action"], "block");
        assert_eq!(trace["verdict"], "block");
        assert_eq!(trace["selected_outbound"], "block");
        assert!(
            trace["matched_reason"]
                .as_str()
                .unwrap_or("")
                .contains("trs-oisd_big")
        );
    }

    #[test]
    fn test_route_trace_and_reconcile_expose_dns_upstream_fakeip_and_simulation_markers() {
        let mut store = RouterStoreData::default();
        store.settings.lang = "en".to_string();
        store.settings.fakeip_enabled = true;
        store.settings.dns_type = "doh".to_string();
        store.settings.dns_servers = vec!["https://1.1.1.1/dns-query".to_string()];
        store.sections = vec![RoutingSection {
            id: "dynamic_vpn".to_string(),
            enabled: true,
            label: "Dynamic VPN".to_string(),
            action: "connection".to_string(),
            connection_type: "vless".to_string(),
            user_domains: vec!["blocked.example".to_string()],
            outbound_source_refs: vec!["vless_1".to_string()],
            ..Default::default()
        }];
        store.outbound_sources = vec![crate::store::OutboundSource {
            id: "vless_1".to_string(),
            enabled: true,
            source_type: "vless".to_string(),
            server: "198.51.100.10".to_string(),
            server_port: 443,
            ..Default::default()
        }];

        let mut trace = build_route_trace_json(
            &store,
            "192.168.1.50",
            "blocked.example",
            "",
            443,
            "tcp",
            true,
        );
        assert_eq!(trace["trace_kind"], "simulation");
        assert_eq!(trace["dns_upstream"], "doh (https://1.1.1.1/dns-query)");
        assert_eq!(trace["dns_resolution"], "remote_proxy");
        assert!(trace["live_only_fields"].is_array());
        assert_eq!(
            trace["stages"]["4_dns_decision"]["dns_upstream"],
            "doh (https://1.1.1.1/dns-query)"
        );

        let expected_outbound = trace["runtime_outbound_tag"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                trace["selected_outbound"]
                    .as_str()
                    .unwrap_or("dynamic_vpn-out")
            })
            .to_string();
        let engine_same = json!({
            "outbound": expected_outbound,
            "matched_rule": "domain=blocked.example",
            "fake_ip": "198.18.0.42",
            "dns_upstream": "dns-routed",
            "dns_resolution": "remote_proxy",
            "destination_addresses": ["198.18.0.42", "93.184.216.34"],
            "trace_kind": "simulation",
            "live_only_fields": ["fake_ip", "resolved_ip"]
        });
        reconcile_route_trace_with_engine_check(&mut trace, &store, &engine_same, true);
        assert_eq!(trace["engine_reconciled"], false);
        assert_eq!(trace["fake_ip"], "198.18.0.42");
        assert_eq!(trace["resolved_ip"], "93.184.216.34");
        assert_eq!(trace["dns_upstream"], "dns-routed");
        assert_eq!(trace["dns_resolution"], "remote_proxy");
        assert_eq!(trace["stages"]["4_dns_decision"]["fake_ip"], "198.18.0.42");
        assert_eq!(
            trace["stages"]["4_dns_decision"]["resolved_ip"],
            "93.184.216.34"
        );
        assert_eq!(trace["stages"]["4_dns_decision"]["resolver"], "dns-routed");
    }

    #[test]
    fn anomalies_detail_and_info_severity_not_promoted_to_root_cause() {
        let hosts = vec![
            json!({
                "host": "androidtvwatsonfe-pa.googleapis.com",
                "last_outbound": "direct-out",
                "last_err_class": "timeout",
                "fail_count": 5,
                "fail_rate_pct": 100
            }),
            json!({
                "host": "play.googleapis.com",
                "last_outbound": "direct-out",
                "last_err_class": "reset",
                "fail_count": 3,
                "fail_rate_pct": 75
            }),
        ];
        let detail = format_anomalies_detail(&hosts);
        assert!(detail.contains("androidtvwatsonfe-pa.googleapis.com"));
        assert!(detail.contains("outbound: direct-out"));
        assert!(detail.contains("ошибка: timeout"));
        assert!(detail.contains("отказов: 5 (100%)"));
        assert!(detail.contains("проверьте правила маршрутизации"));

        let mut findings = vec![
            DoctorFinding {
                id: "dns_upstream_errors".to_string(),
                severity: "warning".to_string(),
                subsystem: "dns".to_string(),
                title: "DNS errors".to_string(),
                ..Default::default()
            },
            DoctorFinding {
                id: "anomalies_hosts".to_string(),
                severity: "info".to_string(),
                subsystem: "outbounds".to_string(),
                title: "Anomalies".to_string(),
                ..Default::default()
            },
        ];
        let root_causes = apply_causal_suppression(&mut findings, true);
        assert!(
            root_causes.is_empty(),
            "info findings must not be promoted to root cause: {root_causes:?}"
        );
        assert!(!findings[1].root_cause);
    }

    #[test]
    fn test_doctor_detects_dnsmasq_cascade_refused_timeout_and_stale() {
        let mut store = RouterStoreData::default();
        store.settings.dont_touch_dhcp = false;
        let tmp = std::env::temp_dir().join(format!(
            "tachyon-test-dnsmasq-cascade-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::create_dir_all(&tmp);
        let state = AppState::load_or_create(tmp.join("tachyon.json")).unwrap();
        let live = DoctorLiveSnapshot {
            core_running: true,
            nft_table_active: true,
            wan_healthy: true,
            dns_healthy: true,
            ..Default::default()
        };
        let pctx = PlatformDoctorContext {
            platform: crate::platform::PlatformKind::OpenWrt,
            firewall_kind: crate::platform::FirewallKind::Nftables,
            storage: crate::platform::StorageInfo {
                kind: crate::platform::StorageKind::InternalFlash,
                fs_type: "overlay".to_string(),
                mount_point: "/etc/tachyon".to_string(),
                device: "/dev/root".to_string(),
                is_posix: true,
            },
            runtime_dir: PathBuf::from("/tmp/tachyon-rs"),
            runtime_tmpfs_ok: true,
            has_iptables: false,
            has_ipset: false,
            has_dev_tun: true,
        };

        let refused = net_stack::DnsmasqCascadeStatus {
            dropin_present: true,
            dnsmasq_running: true,
            stale_process: false,
            probe_executed: true,
            probe_rcode: Some(net_stack::DNS_RCODE_REFUSED),
        };
        let report_refused = assemble_doctor_report_with_platform_snapshot(
            &state,
            &store,
            0,
            &live,
            None,
            None,
            None,
            None,
            None,
            false,
            "",
            true,
            false,
            &pctx,
            Some(&refused),
            None,
        );
        let f_refused = report_refused
            .findings
            .iter()
            .find(|f| f.id == "dnsmasq_cascade_broken")
            .expect("REFUSED must trigger dnsmasq_cascade_broken finding");
        assert_eq!(f_refused.severity, "critical");
        assert_eq!(f_refused.quick_fix_id, "fix_dnsmasq");
        assert!(f_refused.detail.contains("REFUSED"));
        let sub13_refused = report_refused
            .subsystems
            .iter()
            .find(|s| s["fix_id"] == "fix_dnsmasq")
            .expect("subsystem 13 present");
        assert_eq!(sub13_refused["status"], "err");

        let stale = net_stack::DnsmasqCascadeStatus {
            dropin_present: true,
            dnsmasq_running: true,
            stale_process: true,
            probe_executed: true,
            probe_rcode: Some(0),
        };
        let report_stale = assemble_doctor_report_with_platform_snapshot(
            &state,
            &store,
            0,
            &live,
            None,
            None,
            None,
            None,
            None,
            false,
            "",
            true,
            false,
            &pctx,
            Some(&stale),
            None,
        );
        let f_stale = report_stale
            .findings
            .iter()
            .find(|f| f.id == "dnsmasq_cascade_broken")
            .expect("stale dnsmasq must trigger dnsmasq_cascade_broken finding");
        assert_eq!(f_stale.severity, "warning");
        assert_eq!(f_stale.quick_fix_id, "fix_dnsmasq");
        let sub13_stale = report_stale
            .subsystems
            .iter()
            .find(|s| s["fix_id"] == "fix_dnsmasq")
            .expect("subsystem 13 present");
        assert_eq!(sub13_stale["status"], "warn");

        let healthy = net_stack::DnsmasqCascadeStatus {
            dropin_present: true,
            dnsmasq_running: true,
            stale_process: false,
            probe_executed: true,
            probe_rcode: Some(0),
        };
        let report_ok = assemble_doctor_report_with_platform_snapshot(
            &state,
            &store,
            0,
            &live,
            None,
            None,
            None,
            None,
            None,
            false,
            "",
            true,
            false,
            &pctx,
            Some(&healthy),
            None,
        );
        assert!(
            !report_ok
                .findings
                .iter()
                .any(|f| f.id == "dnsmasq_cascade_broken"),
            "healthy cascade must not trigger finding"
        );
        let sub13_ok = report_ok
            .subsystems
            .iter()
            .find(|s| s["fix_id"] == "fix_dnsmasq")
            .expect("subsystem 13 present");
        assert_eq!(sub13_ok["status"], "ok");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn yaml_runtime_readers_parse_groups_and_wg_inbound_tags() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon-diag-yaml-readers-{}-{}",
            std::process::id(),
            crate::store::unix_now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let yaml_path = dir.join("tachyon.yaml");
        std::fs::write(
            &yaml_path,
            "schema: tachyon/v1\nupstreams:\n  - id: sel-Main\n    type: select\n    members: [node-a, node-b]\n  - id: wg-srv\n    type: wireguard\n    peers:\n      - public_key: aaa\n        allowed_ips: [10.0.0.2/32]\nrouting:\n  final: direct\n  rules:\n    - inbound:wg-srv -> direct\n",
        )
        .unwrap();
        let p = yaml_path.to_string_lossy().to_string();
        let groups = read_selector_group_membership(&p);
        assert_eq!(
            groups.get("sel-Main"),
            Some(&vec!["node-a".to_string(), "node-b".to_string()])
        );
        let wg_tags = read_inbound_only_wireguard_endpoint_tags(&p);
        assert_eq!(wg_tags, vec!["wg-srv".to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_entware_iptables_doctor_detail_and_evidence_on_active_and_missing_chains() {
        use crate::net_stack_iptables::IptablesActiveCheck;
        use crate::platform::{FirewallKind, PlatformKind, StorageInfo, StorageKind};

        let tmp = std::env::temp_dir().join(format!(
            "tachyon-test-ipt-doctor-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::create_dir_all(&tmp);
        let state = AppState::load_or_create(tmp.join("tachyon.json")).unwrap();
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tproxy".to_string();

        let pctx = PlatformDoctorContext {
            platform: PlatformKind::KeeneticEntware,
            firewall_kind: FirewallKind::Iptables,
            storage: StorageInfo {
                kind: StorageKind::UsbExternal,
                fs_type: "ext4".to_string(),
                mount_point: "/opt".to_string(),
                device: "/dev/sda1".to_string(),
                is_posix: true,
            },
            runtime_dir: PathBuf::from("/var/run/tachyon"),
            runtime_tmpfs_ok: true,
            has_iptables: true,
            has_ipset: true,
            has_dev_tun: true,
        };

        // Even if stale live.nft_table_active was false, fresh active IptablesActiveCheck clears nft_missing.
        let stale_live = crate::store::LiveTelemetry {
            core_running: true,
            nft_table_active: false,
            wan_healthy: true,
            dns_healthy: true,
            ..Default::default()
        };
        let live_snap = DoctorLiveSnapshot::from(&stale_live);
        let check_ok = IptablesActiveCheck {
            active: true,
            ipv4_ok: true,
            ipv6_ok: true,
            ipv6_checked: true,
            iptables_bin: Some("/opt/sbin/iptables".to_string()),
            ip6tables_bin: Some("/opt/sbin/ip6tables".to_string()),
            missing: Vec::new(),
            errors: Vec::new(),
        };
        let report_ok = assemble_doctor_report_with_platform_snapshot(
            &state,
            &store,
            0,
            &live_snap,
            None,
            None,
            None,
            None,
            None,
            false,
            "",
            true,
            false,
            &pctx,
            None,
            Some(&check_ok),
        );
        assert!(
            !report_ok.findings.iter().any(|f| f.id == "nft_missing"),
            "active iptables/ip6tables check must not raise nft_missing"
        );
        let sub15_ok = report_ok
            .subsystems
            .iter()
            .find(|s| s["fix_id"] == "reconcile_firewall")
            .expect("subsystem 15 present");
        assert_eq!(sub15_ok["status"], "ok");

        // Real failure must surface missing table/family/jump and command errors in detail and evidence.
        let check_bad = IptablesActiveCheck {
            active: false,
            ipv4_ok: false,
            ipv6_ok: false,
            ipv6_checked: true,
            iptables_bin: Some("/opt/sbin/iptables".to_string()),
            ip6tables_bin: Some("/opt/sbin/ip6tables".to_string()),
            missing: vec![
                "IPv4 mangle: PREROUTING -> TACHYON_PREROUTING".to_string(),
                "IPv6 filter: FORWARD -> TACHYON_FORWARD".to_string(),
            ],
            errors: vec!["IPv6 nat: /opt/sbin/ip6tables -t nat -S: exit code 1".to_string()],
        };
        let report_bad = assemble_doctor_report_with_platform_snapshot(
            &state,
            &store,
            0,
            &live_snap,
            None,
            None,
            None,
            None,
            None,
            false,
            "",
            true,
            false,
            &pctx,
            None,
            Some(&check_bad),
        );
        let finding = report_bad
            .findings
            .iter()
            .find(|f| f.id == "nft_missing")
            .expect("missing iptables chains must raise nft_missing");
        assert!(
            finding
                .detail
                .contains("IPv4 mangle: PREROUTING -> TACHYON_PREROUTING")
        );
        assert!(
            finding
                .detail
                .contains("IPv6 filter: FORWARD -> TACHYON_FORWARD")
        );
        assert!(
            finding
                .detail
                .contains("/opt/sbin/ip6tables -t nat -S: exit code 1")
        );
        assert_eq!(finding.evidence["ipv4_ok"], false);
        assert_eq!(finding.evidence["ipv6_ok"], false);
        assert_eq!(finding.evidence["iptables_bin"], "/opt/sbin/iptables");
        assert_eq!(
            finding.evidence["missing"][0],
            "IPv4 mangle: PREROUTING -> TACHYON_PREROUTING"
        );
        assert_eq!(
            finding.evidence["errors"][0],
            "IPv6 nat: /opt/sbin/ip6tables -t nat -S: exit code 1"
        );
        let sub15_bad = report_bad
            .subsystems
            .iter()
            .find(|s| s["name"] == "15. Проверка правил Firewall")
            .expect("subsystem 15 present");
        assert_eq!(sub15_bad["status"], "warn");
        assert!(
            sub15_bad["detail"]
                .as_str()
                .unwrap_or("")
                .contains("IPv4 mangle: PREROUTING -> TACHYON_PREROUTING")
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn outbound_delta_burst_triggers_doctor_even_when_cumulative_dial_ok_dominates() {
        let now = unix_now_secs();
        let dir = std::env::temp_dir().join(format!(
            "tachyon_diag_delta_burst_{}_{}",
            std::process::id(),
            now
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let state = AppState::load_or_create(dir.join("store.json")).unwrap();
        let mut store = RouterStoreData::default();
        store.settings.lang = "en".to_string();
        store.settings.proxy_mode = "tun".to_string();
        store.settings.tun_mtu = 1480;

        // 1. Fresh quic_timeout burst (+4 fail, +0 ok) with high cumulative dial_ok = 5000.
        let mut live = crate::store::LiveTelemetry {
            core_running: true,
            core_pid: Some(9001),
            core_uptime_secs: 300,
            wan_healthy: true,
            dns_healthy: true,
            nft_table_active: true,
            outbound_health: vec![crate::store::OutboundHealthEntry {
                tag: "hy2-main".to_string(),
                kind: "hysteria2".to_string(),
                dial_ok: 5000,
                dial_fail: 4,
                last_err_class: "quic_timeout".to_string(),
                last_err_detail: "handshake timeout".to_string(),
                ..Default::default()
            }],
            ..Default::default()
        };
        live.outbound_deltas.insert(
            "hy2-main".to_string(),
            crate::store::OutboundDialDelta {
                prev_ok: 5000,
                prev_fail: 4,
                dial_ok_delta: 0,
                dial_fail_delta: 4,
                updated_at: now - 10,
            },
        );
        let health = json!({
            "outbounds": [{
                "tag": "hy2-main",
                "type": "hysteria2",
                "dial_ok": 5000,
                "dial_fail": 4,
                "last_err_class": "quic_timeout",
                "last_err_detail": "handshake timeout"
            }]
        });
        let report_with_core = assemble_doctor_report(
            &state,
            &store,
            &live,
            None,
            Some(health),
            None,
            None,
            None,
            false,
            "",
            true,
        );
        let err_finding = report_with_core
            .findings
            .iter()
            .find(|f| f.id == "outbound_err_quic_timeout_hy2-main")
            .expect("fresh delta burst must trigger even when cumulative dial_ok=5000");
        assert_eq!(err_finding.evidence["dial_ok"], 5000);
        assert_eq!(err_finding.evidence["dial_fail"], 4);
        assert_eq!(err_finding.evidence["dial_ok_delta"], 0);
        assert_eq!(err_finding.evidence["dial_fail_delta"], 4);
        assert_eq!(err_finding.evidence["protocol"], "hysteria2");
        assert_eq!(err_finding.evidence["hint"], "udp_mtu_or_brutal_cc");
        assert!(err_finding.detail.contains("MTU"));
        assert!(err_finding.detail.contains("up_mbps/down_mbps"));
        assert!(err_finding.detail.contains("tun_mtu=1480"));
        #[cfg(feature = "monitoring-full")]
        {
            let snap = DoctorLiveSnapshot::from(&live);
            assert!(snap.proxy_fault_present);
        }

        // 2. Standalone DoctorReport (health_val = None) must also surface delta bursts.
        let report_standalone = assemble_doctor_report(
            &state, &store, &live, None, None, None, None, None, false, "", true,
        );
        assert!(
            report_standalone
                .findings
                .iter()
                .any(|f| f.id == "outbound_err_quic_timeout_hy2-main"),
            "standalone DoctorReport must catch fresh delta bursts without health_val"
        );

        // 3. After counter reset on restart (delta = 0/0, low fail=2 < 3) or recovery -> no false positive.
        live.outbound_health[0].dial_ok = 1;
        live.outbound_health[0].dial_fail = 2;
        live.outbound_deltas.insert(
            "hy2-main".to_string(),
            crate::store::OutboundDialDelta {
                prev_ok: 1,
                prev_fail: 2,
                dial_ok_delta: 0,
                dial_fail_delta: 0,
                updated_at: now - 5,
            },
        );
        let report_reset = assemble_doctor_report(
            &state, &store, &live, None, None, None, None, None, false, "", true,
        );
        assert!(
            !report_reset
                .findings
                .iter()
                .any(|f| f.id.starts_with("outbound_err_")),
            "post-restart reset must not raise false positive"
        );
        #[cfg(feature = "monitoring-full")]
        {
            let snap_reset = DoctorLiveSnapshot::from(&live);
            assert!(!snap_reset.proxy_fault_present);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "monitoring-full")]
    #[test]
    fn proxy_fault_present_ignores_non_proxy_outbounds_and_intentional_blocks() {
        let now = unix_now_secs();
        let make_entry = |tag: &str, kind: &str, dial_ok: u64, dial_fail: u64, detail: &str| {
            crate::store::OutboundHealthEntry {
                tag: tag.to_string(),
                kind: kind.to_string(),
                dial_ok,
                dial_fail,
                last_err_class: "io_other".to_string(),
                last_err_detail: detail.to_string(),
                ..Default::default()
            }
        };
        let make_delta = |fail_delta: u64| crate::store::OutboundDialDelta {
            prev_ok: 0,
            prev_fail: fail_delta,
            dial_ok_delta: 0,
            dial_fail_delta: fail_delta,
            updated_at: now - 5,
        };

        let mut live = crate::store::LiveTelemetry {
            core_running: true,
            wan_healthy: true,
            dns_healthy: true,
            outbound_health: vec![
                make_entry("block", "block", 0, 1392, "blocked by outbound"),
                make_entry("block-out", "block", 0, 42, ""),
                make_entry("reject", "block", 0, 15, ""),
                make_entry("dns", "dns", 0, 12, ""),
                make_entry("dns-out", "dns", 0, 9, ""),
                make_entry("direct", "direct", 0, 20, ""),
                make_entry("direct-out", "direct", 0, 18, ""),
                make_entry("custom-rule-out", "vless", 0, 25, "blocked by outbound"),
            ],
            ..Default::default()
        };
        for tag in [
            "block",
            "block-out",
            "reject",
            "dns",
            "dns-out",
            "direct",
            "direct-out",
            "custom-rule-out",
        ] {
            live.outbound_deltas.insert(tag.to_string(), make_delta(10));
        }

        let snap = DoctorLiveSnapshot::from(&live);
        assert!(
            !snap.proxy_fault_present,
            "service/direct outbounds and intentional blocks must not trigger proxy_fault_present"
        );

        live.outbound_health.push(make_entry(
            "vless-main",
            "vless",
            0,
            5,
            "connection refused",
        ));
        let snap_with_proxy_fault = DoctorLiveSnapshot::from(&live);
        assert!(
            snap_with_proxy_fault.proxy_fault_present,
            "real proxy outbound failure must still trigger proxy_fault_present"
        );
    }

    #[test]
    fn outbound_group_flapping_triggers_only_above_threshold_within_10m() {
        let now = unix_now_secs();
        let dir = std::env::temp_dir().join(format!(
            "tachyon_diag_flapping_{}_{}",
            std::process::id(),
            now
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let state = AppState::load_or_create(dir.join("store.json")).unwrap();
        let mut store = RouterStoreData::default();
        store.settings.lang = "en".to_string();
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "sub_quic".to_string(),
            enabled: true,
            name: "QUIC Sub".to_string(),
            source_type: "subscription".to_string(),
            cached_nodes: vec![crate::store::ParsedProxyNode {
                tag: "hy2-node-1".to_string(),
                protocol: "hysteria2".to_string(),
                outbound_json: json!({"type": "hysteria2", "tag": "hy2-node-1"}),
                ..Default::default()
            }],
            ..Default::default()
        });

        let mut live = crate::store::LiveTelemetry {
            core_running: true,
            wan_healthy: true,
            dns_healthy: true,
            nft_table_active: true,
            ..Default::default()
        };

        // 4 transitions within last 10m -> triggers with has_quic_member = true.
        live.group_selection_history.insert(
            "bal-Main-auto".to_string(),
            crate::store::GroupSelectionHistory {
                last_selected: "hy2-node-1".to_string(),
                switch_timestamps: vec![now - 400, now - 300, now - 150, now - 30],
                recent_targets: vec![
                    "hy2-node-1".to_string(),
                    "vless-node-2".to_string(),
                    "hy2-node-1".to_string(),
                    "vless-node-2".to_string(),
                    "hy2-node-1".to_string(),
                ],
                last_seen_ts: now - 30,
            },
        );
        let report_flap = assemble_doctor_report(
            &state, &store, &live, None, None, None, None, None, false, "", true,
        );
        let flap = report_flap
            .findings
            .iter()
            .find(|f| f.id == "outbound_group_flapping_bal-Main-auto")
            .expect("4 transitions within 10m must raise flapping finding");
        assert_eq!(flap.subsystem, "outbounds");
        assert_eq!(flap.evidence["group"], "bal-Main-auto");
        assert_eq!(flap.evidence["switches_10m"], 4);
        assert_eq!(flap.evidence["has_quic_member"], true);
        assert!(flap.detail.contains("QUIC"));

        // Bilingual RU check
        store.settings.lang = "ru".to_string();
        let report_ru = assemble_doctor_report(
            &state, &store, &live, None, None, None, None, None, false, "", true,
        );
        let flap_ru = report_ru
            .findings
            .iter()
            .find(|f| f.id == "outbound_group_flapping_bal-Main-auto")
            .unwrap();
        assert!(flap_ru.title.contains("нестабильна"));
        assert!(flap_ru.detail.contains("QUIC-узлы"));

        // 2 recent switches + 2 expired (> 600s) switches -> must NOT trigger.
        live.group_selection_history.insert(
            "bal-Main-auto".to_string(),
            crate::store::GroupSelectionHistory {
                last_selected: "hy2-node-1".to_string(),
                switch_timestamps: vec![now - 900, now - 700, now - 100, now - 20],
                recent_targets: vec!["hy2-node-1".to_string(), "vless-node-2".to_string()],
                last_seen_ts: now - 20,
            },
        );
        let report_quiet = assemble_doctor_report(
            &state, &store, &live, None, None, None, None, None, false, "", true,
        );
        assert!(
            !report_quiet
                .findings
                .iter()
                .any(|f| f.id.starts_with("outbound_group_flapping_")),
            "expired or < 4 transitions must not trigger flapping"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn quic_config_audit_detects_real_issues_and_avoids_false_positives() {
        let dir =
            std::env::temp_dir().join(format!("tachyon_diag_quic_audit_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let state = AppState::load_or_create(dir.join("store.json")).unwrap();
        let live = crate::store::LiveTelemetry {
            core_running: true,
            wan_healthy: true,
            dns_healthy: true,
            nft_table_active: true,
            ..Default::default()
        };

        // Positive case: enabled Hy2 > 1000 Mbps, MASQUE MTU 1500, aggressive urltest on QUIC group.
        let mut store_bad = RouterStoreData::default();
        store_bad.settings.lang = "en".to_string();
        store_bad.outbound_sources = vec![
            crate::store::OutboundSource {
                id: "src_hy2".to_string(),
                enabled: true,
                name: "HY2 Sub".to_string(),
                source_type: "subscription".to_string(),
                cached_nodes: vec![crate::store::ParsedProxyNode {
                    tag: "hy2-fast".to_string(),
                    protocol: "hysteria2".to_string(),
                    outbound_json: json!({
                        "type": "hysteria2",
                        "tag": "hy2-fast",
                        "up_mbps": 2500,
                        "down_mbps": 500
                    }),
                    ..Default::default()
                }],
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "src_masque".to_string(),
                enabled: true,
                name: "MASQUE".to_string(),
                source_type: "masque".to_string(),
                server: "162.159.198.2".to_string(),
                masque_mtu: 1500,
                ..Default::default()
            },
        ];
        store_bad.balancers.push(crate::store::BalancerConfig {
            id: "bal_quic".to_string(),
            enabled: true,
            name: "QUIC Auto".to_string(),
            balancer_type: "urltest".to_string(),
            mode: "least_test".to_string(),
            check_interval: 15,
            tolerance: 10,
            ..Default::default()
        });
        store_bad.sections.push(crate::store::RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            label: "Main".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_hy2".to_string()],
            balancer_refs: vec!["bal_quic".to_string()],
            ..Default::default()
        });

        let report_bad = assemble_doctor_report(
            &state, &store_bad, &live, None, None, None, None, None, false, "", true,
        );
        assert!(
            report_bad
                .findings
                .iter()
                .any(|f| f.id == "quic_hysteria2_brutal_rate"),
            "expected quic_hysteria2_brutal_rate, got: {:?}",
            report_bad
                .findings
                .iter()
                .map(|f| &f.id)
                .collect::<Vec<_>>()
        );
        assert!(
            report_bad
                .findings
                .iter()
                .any(|f| f.id == "quic_masque_mtu")
        );
        assert!(
            report_bad
                .findings
                .iter()
                .any(|f| f.id == "quic_urltest_aggressive_bal_quic")
        );

        // Negative case: disabled excessive sources, safe bounds (1000 Mbps, 1380 MTU),
        // aggressive urltest on VLESS-only section, and priority balancer on QUIC section.
        let mut store_ok = RouterStoreData::factory_defaults();
        store_ok
            .outbound_sources
            .push(crate::store::OutboundSource {
                id: "src_disabled".to_string(),
                enabled: false,
                name: "Disabled HY2".to_string(),
                source_type: "subscription".to_string(),
                cached_nodes: vec![crate::store::ParsedProxyNode {
                    tag: "hy2-disabled".to_string(),
                    protocol: "hysteria2".to_string(),
                    outbound_json: json!({
                        "type": "hysteria2",
                        "tag": "hy2-disabled",
                        "up_mbps": 5000
                    }),
                    ..Default::default()
                }],
                ..Default::default()
            });
        store_ok
            .outbound_sources
            .push(crate::store::OutboundSource {
                id: "src_hy2_ok".to_string(),
                enabled: true,
                name: "HY2 Safe".to_string(),
                source_type: "subscription".to_string(),
                cached_nodes: vec![crate::store::ParsedProxyNode {
                    tag: "hy2-ok".to_string(),
                    protocol: "hysteria2".to_string(),
                    outbound_json: json!({
                        "type": "hysteria2",
                        "tag": "hy2-ok",
                        "up_mbps": 1000,
                        "down_mbps": 1000
                    }),
                    ..Default::default()
                }],
                ..Default::default()
            });
        store_ok
            .outbound_sources
            .push(crate::store::OutboundSource {
                id: "src_vless".to_string(),
                enabled: true,
                name: "VLESS Only".to_string(),
                source_type: "subscription".to_string(),
                cached_nodes: vec![crate::store::ParsedProxyNode {
                    tag: "vless-1".to_string(),
                    protocol: "vless".to_string(),
                    outbound_json: json!({"type": "vless", "tag": "vless-1"}),
                    ..Default::default()
                }],
                ..Default::default()
            });
        store_ok
            .outbound_sources
            .push(crate::store::OutboundSource {
                id: "src_masque_ok".to_string(),
                enabled: true,
                name: "MASQUE OK".to_string(),
                source_type: "masque".to_string(),
                server: "162.159.198.2".to_string(),
                masque_mtu: 1380,
                ..Default::default()
            });
        store_ok.balancers.push(crate::store::BalancerConfig {
            id: "bal_vless_fast".to_string(),
            enabled: true,
            name: "VLESS Auto".to_string(),
            balancer_type: "urltest".to_string(),
            mode: "least_test".to_string(),
            check_interval: 15,
            tolerance: 10,
            ..Default::default()
        });
        store_ok.balancers.push(crate::store::BalancerConfig {
            id: "bal_quic_safe".to_string(),
            enabled: true,
            name: "QUIC Safe".to_string(),
            balancer_type: "urltest".to_string(),
            mode: "least_test".to_string(),
            check_interval: 60,
            tolerance: 150,
            ..Default::default()
        });
        store_ok.balancers.push(crate::store::BalancerConfig {
            id: "bal_quic_prio".to_string(),
            enabled: true,
            name: "QUIC Priority".to_string(),
            balancer_type: "priority".to_string(),
            mode: "priority".to_string(),
            check_interval: 15,
            tolerance: 10,
            ..Default::default()
        });
        store_ok.sections.push(crate::store::RoutingSection {
            id: "SecVless".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_vless".to_string()],
            balancer_refs: vec!["bal_vless_fast".to_string()],
            ..Default::default()
        });
        store_ok.sections.push(crate::store::RoutingSection {
            id: "SecQuicOk".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_hy2_ok".to_string()],
            balancer_refs: vec!["bal_quic_safe".to_string(), "bal_quic_prio".to_string()],
            ..Default::default()
        });

        let report_ok = assemble_doctor_report(
            &state, &store_ok, &live, None, None, None, None, None, false, "", true,
        );
        assert!(
            !report_ok.findings.iter().any(|f| f.id.starts_with("quic_")),
            "safe/non-QUIC/disabled configs must not emit quic_* findings: {:?}",
            report_ok.findings.iter().map(|f| &f.id).collect::<Vec<_>>()
        );

        // Compiled config fallback path: urltest + hysteria2 in core_config_path + run_local_doctor standalone.
        let cfg_path = dir.join("core-config.json");
        std::fs::write(
            &cfg_path,
            serde_json::to_string_pretty(&json!({
                "outbounds": [
                    {
                        "type": "hysteria2",
                        "tag": "hy2-compiled",
                        "up_mbps": 1500,
                        "down_mbps": 500
                    },
                    {
                        "type": "urltest",
                        "tag": "ut-compiled-quic",
                        "outbounds": ["hy2-compiled", "vless-1"],
                        "interval": "15s",
                        "tolerance": 20
                    }
                ]
            }))
            .unwrap(),
        )
        .unwrap();

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let standalone = rt.block_on(async {
            {
                let mut d = state.data.write().await;
                d.settings.lang = "en".to_string();
                d.settings.core_config_path = cfg_path.to_string_lossy().into_owned();
                d.outbound_sources = store_bad.outbound_sources.clone();
                d.balancers = store_bad.balancers.clone();
                d.sections = store_bad.sections.clone();
            }
            {
                let now = unix_now_secs();
                let mut l = state.live.write().await;
                l.core_running = true;
                l.wan_healthy = true;
                l.dns_healthy = true;
                l.nft_table_active = true;
                l.outbound_health = vec![crate::store::OutboundHealthEntry {
                    tag: "hy2-compiled".to_string(),
                    kind: "hysteria2".to_string(),
                    dial_ok: 2000,
                    dial_fail: 2,
                    last_err_class: "quic_timeout".to_string(),
                    ..Default::default()
                }];
                l.outbound_deltas.insert(
                    "hy2-compiled".to_string(),
                    crate::store::OutboundDialDelta {
                        prev_ok: 2000,
                        prev_fail: 2,
                        dial_ok_delta: 0,
                        dial_fail_delta: 2,
                        updated_at: now - 5,
                    },
                );
            }
            run_local_doctor(&state).await
        });
        for expected in [
            "outbound_err_quic_timeout_hy2-compiled",
            "quic_hysteria2_brutal_rate",
            "quic_masque_mtu",
            "quic_urltest_aggressive_bal_quic",
            "quic_urltest_aggressive_ut-compiled-quic",
        ] {
            assert!(
                standalone.findings.iter().any(|f| f.id == expected),
                "standalone run_local_doctor missing {expected}: {:?}",
                standalone
                    .findings
                    .iter()
                    .map(|f| &f.id)
                    .collect::<Vec<_>>()
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn doctor_snapshot_and_effective_inbounds_preserve_firewall_and_public_port() {
        let mut store = RouterStoreData::default();
        store.servers.push(crate::store::InboundServer {
            id: "srv_vless".to_string(),
            enabled: true,
            label: "VLESS Reality".to_string(),
            protocol: "vless".to_string(),
            listen: "0.0.0.0".to_string(),
            listen_port: 443,
            public_port: 8443,
            open_firewall_port: true,
            behind_reverse_proxy: false,
            server_uuid: "secret-uuid-should-not-leak".to_string(),
            password: "secret-password".to_string(),
            reality_private_key: "secret-private-key".to_string(),
            ..Default::default()
        });

        let (snapshot, _) = build_doctor_store_snapshot(&store);
        assert_eq!(snapshot.servers.len(), 1);
        let snap_srv = &snapshot.servers[0];
        assert_eq!(snap_srv.id, "srv_vless");
        assert!(snap_srv.open_firewall_port);
        assert_eq!(snap_srv.listen_port, 443);
        assert_eq!(snap_srv.public_port, 8443);
        assert!(snap_srv.server_uuid.is_empty());
        assert!(snap_srv.password.is_empty());
        assert!(snap_srv.reality_private_key.is_empty());

        let summary = build_effective_inbounds_summary(&store);
        assert_eq!(summary.len(), 1);
        assert_eq!(summary[0]["id"], "srv_vless");
        assert_eq!(summary[0]["open_firewall_port"], true);
        assert_eq!(summary[0]["listen_port"], 443);
        assert_eq!(summary[0]["public_port"], 8443);
        assert_eq!(summary[0]["effective_public_port"], 8443);
        assert_eq!(summary[0]["behind_reverse_proxy"], false);
    }

    #[test]
    fn test_curl_proxy_probe_output_ok() {
        assert!(curl_proxy_probe_output_ok(
            Some(7),
            "curl: (7) Failed to connect"
        ));
        assert!(curl_proxy_probe_output_ok(Some(28), ""));
        assert!(curl_proxy_probe_output_ok(Some(0), ""));
        assert!(!curl_proxy_probe_output_ok(Some(4), ""));
        assert!(!curl_proxy_probe_output_ok(
            Some(4),
            "curl: (4) proxy support is disabled in this libcurl"
        ));
        assert!(!curl_proxy_probe_output_ok(Some(7), "feature not built in"));
        assert!(!curl_proxy_probe_output_ok(Some(2), "unknown option"));
        assert!(!curl_proxy_probe_output_ok(Some(127), "command not found"));
        assert!(!curl_proxy_probe_output_ok(None, ""));
    }

    #[tokio::test]
    async fn test_build_bugreport_yaml_is_valid_yaml_and_masks_all_private_data() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon-bugreport-yaml-test-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let cfg_path = dir.join("tachyon.yaml");
        let state = crate::store::AppState::load_or_create(&cfg_path).expect("state");
        {
            let mut d = state.data.write().await;
            d.settings.clash_api_secret = "clash-super-secret".to_string();
            d.settings.agent_api_token = "agent-secret-token".to_string();
            d.outbound_sources.push(crate::store::OutboundSource {
                id: "src_test_sub".to_string(),
                enabled: true,
                source_type: "subscription".to_string(),
                subscription_urls: vec![
                    "https://private.sub.example/api/sub/superSecretSubTok".to_string(),
                ],
                hwid: "HWID-PRIVATE-999".to_string(),
                proxy_links: vec![
                    "vless://11111111-2222-3333-4444-555555555555@203.0.113.77:443?pbk=privPbk#SecretNode"
                        .to_string(),
                ],
                ..Default::default()
            });
        }
        {
            let mut live = state.live.write().await;
            live.recent_logs.push(
                "dial tcp 203.0.113.88:443 vless://aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee@vpn.secret.test:443"
                    .to_string(),
            );
        }
        let core = std::sync::Arc::new(crate::core_mgr::CoreManager::new(std::sync::Arc::clone(
            &state,
        )));
        let yaml = build_bugreport_yaml(&state, &core).await;
        assert!(yaml.starts_with("# Tachyon Bug Report (YAML)"));
        assert!(!yaml.contains("clash-super-secret"));
        assert!(!yaml.contains("agent-secret-token"));
        assert!(!yaml.contains("superSecretSubTok"));
        assert!(!yaml.contains("private.sub.example"));
        assert!(!yaml.contains("HWID-PRIVATE-999"));
        assert!(!yaml.contains("11111111-2222-3333-4444-555555555555"));
        assert!(!yaml.contains("203.0.113.77"));
        assert!(!yaml.contains("203.0.113.88"));
        assert!(!yaml.contains("vpn.secret.test"));
        assert!(yaml.contains("***"));

        let parsed = crate::yaml_codec::parse_yaml(&yaml).expect("valid YAML bugreport");
        assert_eq!(parsed["meta"]["schema"], "tachyon-bugreport/v1");
        assert!(parsed.get("system").is_some());
        assert!(parsed.get("doctor").is_some());
        assert!(parsed.get("telemetry").is_some());
        assert!(parsed.get("config").is_some());
        assert!(parsed.get("logs").is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_diagnostics_v1_dsl_inbound_wireguard_and_fakeip_port() {
        let v1_doc = json!({
            "schema": "tachyon/v1",
            "listeners": [
                { "id": "tg-bot-in", "type": "mixed", "listen": "127.0.0.1:17899" },
                { "id": "service-mixed-in", "type": "mixed", "listen": "127.0.0.1:4534" }
            ],
            "upstreams": [
                {
                    "id": "srv-wg-home",
                    "type": "wireguard",
                    "private_key": "aaaa",
                    "peers": [{ "public_key": "bbbb" }]
                },
                { "id": "sel-MAIN", "type": "select", "members": ["direct"] },
                { "id": "direct", "type": "direct" }
            ],
            "routing": {
                "rules": [
                    "listener:srv-wg-home -> sel-MAIN",
                    "listener:tg-bot-in -> sel-MAIN"
                ],
                "default": "direct"
            }
        });
        assert_eq!(
            inbound_only_wireguard_endpoint_tags(&v1_doc),
            vec!["srv-wg-home".to_string()],
            "v1 listener:<tag> rule must mark WG server endpoint as inbound-only"
        );
        assert_eq!(
            read_fakeip_probe_proxy_port_from_str(&v1_doc.to_string()),
            17899,
            "v1 listener:tg-bot-in -> sel-MAIN must select tg-bot-in proxy port"
        );
    }

    #[test]
    fn test_issue_804_explain_route_condition_operator_and_expression_parity() {
        let mut store = RouterStoreData::empty_base();
        store.outbound_sources = vec![crate::store::OutboundSource {
            id: "src_vpn".to_string(),
            enabled: true,
            name: "VPN".to_string(),
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-4111-8111-111111111111@vpn.example.org:443?security=tls#VPN1"
                    .to_string(),
            ],
            ..Default::default()
        }];
        store.conditions = vec![
            crate::store::TrafficCondition {
                id: "cond_alpha".to_string(),
                enabled: true,
                name: "Alpha".to_string(),
                condition_type: "atomic".to_string(),
                user_domains: vec!["alpha.example".to_string()],
                ..Default::default()
            },
            crate::store::TrafficCondition {
                id: "cond_beta".to_string(),
                enabled: true,
                name: "Beta".to_string(),
                condition_type: "atomic".to_string(),
                user_domains: vec!["beta.example".to_string()],
                ..Default::default()
            },
            crate::store::TrafficCondition {
                id: "cond_dev".to_string(),
                enabled: true,
                name: "Dev".to_string(),
                condition_type: "atomic".to_string(),
                client_ips: vec!["192.168.1.50/32".to_string()],
                ..Default::default()
            },
        ];
        store.sections = vec![crate::store::RoutingSection {
            id: "sec_test".to_string(),
            enabled: true,
            label: "Test Section".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_vpn".to_string()],
            condition_refs: vec!["cond_alpha".to_string(), "cond_beta".to_string()],
            condition_operator: "or".to_string(),
            ..Default::default()
        }];

        // 1. OR matches either condition independently
        let r_alpha = explain_route(&store, "192.168.1.99", "alpha.example", 443, "tcp");
        assert_eq!(r_alpha.matched_section_id, "sec_test");
        let r_beta = explain_route(&store, "192.168.1.99", "beta.example", 443, "tcp");
        assert_eq!(r_beta.matched_section_id, "sec_test");
        let r_other = explain_route(&store, "192.168.1.99", "other.example", 443, "tcp");
        assert_ne!(r_other.matched_section_id, "sec_test");

        // 2. AND requires ALL active conditions to match simultaneously
        store.sections[0].condition_refs = vec!["cond_dev".to_string(), "cond_alpha".to_string()];
        store.sections[0].condition_operator = "and".to_string();
        let r_and_ok = explain_route(&store, "192.168.1.50", "alpha.example", 443, "tcp");
        assert_eq!(r_and_ok.matched_section_id, "sec_test");
        let r_and_wrong_client = explain_route(&store, "192.168.1.99", "alpha.example", 443, "tcp");
        assert_ne!(r_and_wrong_client.matched_section_id, "sec_test");
        let r_and_wrong_dest = explain_route(&store, "192.168.1.50", "beta.example", 443, "tcp");
        assert_ne!(r_and_wrong_dest.matched_section_id, "sec_test");

        // 3. NOT matches when NONE of the active referenced conditions match
        store.sections[0].condition_refs = vec!["cond_alpha".to_string(), "cond_beta".to_string()];
        store.sections[0].condition_operator = "not".to_string();
        let r_not_excluded = explain_route(&store, "192.168.1.50", "alpha.example", 443, "tcp");
        assert_ne!(r_not_excluded.matched_section_id, "sec_test");
        let r_not_matched = explain_route(&store, "192.168.1.50", "gamma.example", 443, "tcp");
        assert_eq!(r_not_matched.matched_section_id, "sec_test");

        // 4. Boolean condition_expression evaluates precedence accurately
        store.sections[0].condition_operator = "and".to_string();
        store.sections[0].condition_expression =
            "cond_alpha OR (cond_dev AND NOT cond_beta)".to_string();
        assert_eq!(
            explain_route(&store, "192.168.1.99", "alpha.example", 443, "tcp").matched_section_id,
            "sec_test"
        );
        assert_eq!(
            explain_route(&store, "192.168.1.50", "gamma.example", 443, "tcp").matched_section_id,
            "sec_test"
        );
        assert_ne!(
            explain_route(&store, "192.168.1.50", "beta.example", 443, "tcp").matched_section_id,
            "sec_test"
        );
        assert_ne!(
            explain_route(&store, "192.168.1.99", "gamma.example", 443, "tcp").matched_section_id,
            "sec_test"
        );
    }

    #[test]
    fn test_is_private_or_local_target_ip_recognizes_default_legacy_and_custom_fakeip_v6() {
        let mut settings = crate::store::GlobalSettings::default();
        assert!(!is_private_or_local_target_ip("2001:2::1", &settings));
        assert!(!is_private_or_local_target_ip("fc00::1", &settings));
        assert!(is_private_or_local_target_ip(
            "fd12:3456:789a::1",
            &settings
        ));

        settings.fakeip_inet6_range = "fd12:3456:789a::/48".to_string();
        assert!(!is_private_or_local_target_ip(
            "fd12:3456:789a::1",
            &settings
        ));
        assert!(!is_private_or_local_target_ip("2001:2::1", &settings));
        assert!(!is_private_or_local_target_ip("fc00::1", &settings));
    }

    #[test]
    fn test_fastnat_tun_conflict_and_deleted_binary_findings() {
        assert_eq!(parse_fastnat_proc_value("1\n"), Some(true));
        assert_eq!(parse_fastnat_proc_value("0\n"), Some(false));
        assert_eq!(parse_fastnat_proc_value("  "), None);

        let mut findings = Vec::new();
        append_fastnat_and_deleted_binary_findings(
            true,
            "tun",
            Some(true),
            true,
            false,
            &mut findings,
        );
        assert!(
            findings
                .iter()
                .any(|f| f.id == "keenetic_fastnat_tun_conflict")
        );
        assert!(findings.iter().any(|f| f.id == "stale_deleted_binary"));

        let mut no_tun_findings = Vec::new();
        append_fastnat_and_deleted_binary_findings(
            true,
            "tproxy",
            Some(true),
            false,
            false,
            &mut no_tun_findings,
        );
        assert!(no_tun_findings.is_empty());
    }

    #[test]
    fn test_build_bugreport_yaml_runs_on_512kib_stack() {
        std::thread::Builder::new()
            .name("bugreport-512k".into())
            .stack_size(512 * 1024)
            .spawn(|| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("build runtime");
                rt.block_on(async {
                    let dir = std::env::temp_dir().join(format!(
                        "tachyon_bugreport_512k_{}_{:08x}",
                        std::process::id(),
                        rand::random::<u32>()
                    ));
                    std::fs::create_dir_all(&dir).unwrap();
                    let state = AppState::load_or_create(dir.join("tachyon.yaml")).expect("state");
                    let core = CoreManager::new(Arc::clone(&state));
                    let yaml = Box::pin(build_bugreport_yaml(&state, &core)).await;
                    assert!(yaml.starts_with("# Tachyon Bug Report (YAML)"));
                    assert!(yaml.contains("tachyon-bugreport/v1"));
                    let _ = std::fs::remove_dir_all(&dir);
                });
            })
            .expect("spawn 512k thread")
            .join()
            .expect("512k bugreport thread must not overflow stack or panic");
    }

    #[test]
    fn test_trace_rules_two_mode_matches_port_ranges_and_exclude_port_ranges() {
        let mut store = RouterStoreData::empty_base();
        store.conditions.push(crate::store::TrafficCondition {
            id: "cond_discord_udp".into(),
            enabled: true,
            name: "Discord (UDP 19294-19344, 50000-50100)".into(),
            condition_type: "atomic".into(),
            ports: vec!["19294-19344".into(), "50000-50100".into()],
            ..Default::default()
        });
        store.sections.push(crate::store::RoutingSection {
            id: "sec_discord_udp".into(),
            label: "Discord (UDP)".into(),
            enabled: true,
            action: "proxy".into(),
            connection_type: "proxy".into(),
            condition_refs: vec!["cond_discord_udp".into()],
            exclude_ports: vec!["50050-50060".into()],
            ..Default::default()
        });

        // 1) Presence mode with single port inside range (50000) in the port field.
        let presence = trace_rules_two_mode(
            &store,
            &json!({ "mode": "presence", "search": "", "port": "50000" }),
        );
        assert_eq!(presence["presence_conditions"].as_array().unwrap().len(), 1);
        assert_eq!(presence["presence_sections"].as_array().unwrap().len(), 1);

        // 2) Exact mode with port inside second range (50100) wins the section.
        let exact = trace_rules_two_mode(
            &store,
            &json!({ "mode": "exact", "search": "", "port": "50100" }),
        );
        assert_eq!(exact["winning_section"]["id"], "sec_discord_udp");

        // 3) Range query in either `port` or `search` field matches overlapping ranges.
        let range_in_search = trace_rules_two_mode(
            &store,
            &json!({ "mode": "presence", "search": "19300-19310", "port": "" }),
        );
        assert_eq!(
            range_in_search["presence_conditions"]
                .as_array()
                .unwrap()
                .len(),
            1
        );

        // 4) Excluded port range on section skips section even when condition matches.
        let excluded = trace_rules_two_mode(
            &store,
            &json!({ "mode": "exact", "search": "", "port": "50055" }),
        );
        assert!(excluded["winning_section"].is_null());

        // 5) Port outside ranges does not match.
        let miss = trace_rules_two_mode(
            &store,
            &json!({ "mode": "presence", "search": "", "port": "50101" }),
        );
        assert!(miss["presence_conditions"].as_array().unwrap().is_empty());
    }

    #[test]
    fn test_doctor_flags_busybox_clobbered_ip_symlink() {
        let mut findings = Vec::new();
        append_ip_symlink_busybox_finding(
            Some(("/sbin/ip", "/usr/libexec/ip-full")),
            false,
            &mut findings,
        );
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].id, "ip_symlink_busybox");
        assert!(findings[0].detail.contains("/usr/libexec/ip-full"));
        assert!(
            findings[0]
                .detail
                .contains("ln -sf /usr/libexec/ip-full /sbin/ip")
        );
    }

    #[test]
    fn test_all_emitted_quick_fix_ids_exist_in_catalog() {
        let src_files = [
            include_str!("diagnostics.rs"),
            include_str!("dns_doctor.rs"),
        ];
        let mut checked = 0usize;
        for src in src_files {
            // Restrict scan to production code before `#[cfg(test)]`
            let prod = src.split("#[cfg(test)]").next().unwrap_or(src);
            for line in prod.lines() {
                let t = line.trim();
                if let Some(rest) = t.strip_prefix("quick_fix_id:")
                    && let Some(first_q) = rest.find('"')
                    && let Some(end_q) = rest[first_q + 1..].find('"')
                {
                    let fid = &rest[first_q + 1..first_q + 1 + end_q];
                    if !fid.is_empty() && !fid.contains('{') {
                        assert!(
                            crate::remediation::is_known_fix(fid),
                            "quick_fix_id `{fid}` is missing from remediation::FIX_CATALOG"
                        );
                        checked += 1;
                    }
                }
            }
        }
        assert!(
            checked >= 20,
            "expected to scan >=20 quick_fix_id literals, got {checked}"
        );
    }

    #[test]
    fn test_remediation_helpers_and_routing_rules() {
        // RFC 2822 HTTP Date parser
        let ts = parse_http_date_rfc2822("Wed, 21 Oct 2015 07:28:00 GMT");
        assert_eq!(ts, Some(1_445_412_480));
        assert_eq!(parse_http_date_rfc2822("not a date"), None);

        // Policy routing table verification
        let ok_rules = "0:\tfrom all lookup local\n32765:\tfrom all fwmark 0x1 lookup 100\n";
        let ok_route = "local default dev lo scope host\n";
        assert!(check_routing_table_rules_output(ok_rules, ok_route, "tproxy").is_ok());
        assert!(
            check_routing_table_rules_output("0: from all lookup local\n", "", "tproxy").is_err()
        );

        // Non-colliding FakeIP CIDR selection
        let chosen =
            select_non_colliding_fakeip_cidr_with("198.18.0.0/15", |c| c == "198.18.0.0/15");
        assert!(chosen.is_some());
        assert_ne!(chosen, Some("198.18.0.0/15"));

        // tmpfs cleanup
        let dir = std::env::temp_dir().join(format!("tachyon_cleanup_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let old_file = dir.join("stale.tmp");
        std::fs::write(&old_file, b"stale data").unwrap();
        let removed = cleanup_tmpfs_dir_in(&dir);
        let _ = removed;
        let _ = std::fs::remove_dir_all(&dir);

        // Store mutators: hysteria2 brutal, masque mtu, quic urltest, shadowed sections
        let mut store = RouterStoreData::default();
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "hy2_1".into(),
            source_type: "masque".into(),
            outbound_jsons: vec![
                json!({"type": "hysteria2", "up_mbps": 2000, "down_mbps": 2000}).to_string(),
            ],
            masque_mtu: 1500,
            ..Default::default()
        });
        assert!(clamp_hysteria2_brutal_in_store(&mut store, 50) > 0);
        let hy2_src = store
            .outbound_sources
            .iter()
            .find(|s| s.id == "hy2_1")
            .unwrap();
        let clamped_hy2: Value = serde_json::from_str(&hy2_src.outbound_jsons[0]).unwrap();
        assert_eq!(clamped_hy2["up_mbps"], 50);
        assert_eq!(clamped_hy2["down_mbps"], 50);
        assert!(normalize_masque_mtu_in_store(&mut store) > 0);
        let hy2_src_after = store
            .outbound_sources
            .iter()
            .find(|s| s.id == "hy2_1")
            .unwrap();
        assert!(hy2_src_after.masque_mtu <= 1360);

        store.balancers.push(crate::store::BalancerConfig {
            id: "bal_1".into(),
            check_interval: 5,
            urltest_active_check_interval: "5s".into(),
            tolerance: 10,
            ..Default::default()
        });
        assert!(relax_quic_urltest_in_store(&mut store, Some("bal_1")) > 0);
        let bal = store.balancers.iter().find(|b| b.id == "bal_1").unwrap();
        assert!(bal.check_interval >= 30);

        let _ = reorder_shadowed_sections_in_store(&mut store);

        // BusyBox symlink repair (only exercises helper safely in temp dir)
        let sym_dir = std::env::temp_dir().join(format!("tachyon_sym_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&sym_dir);
        std::fs::create_dir_all(&sym_dir).unwrap();
        let fake_ip = sym_dir.join("ip");
        let fake_target = sym_dir.join("ip-full");
        std::fs::write(&fake_target, b"bin").unwrap();
        let _ = repair_busybox_ip_symlink_in(&fake_ip, &fake_target);
        let _ = std::fs::remove_dir_all(&sym_dir);
    }

    #[tokio::test]
    async fn test_apply_doctor_plan_respects_mode() {
        let dir = std::env::temp_dir().join(format!("tachyon_plan_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
        let core = CoreManager::new(Arc::clone(&state));
        // Add a config_change candidate via collect_plan_candidates check (pure)
        // and verify apply_doctor_plan executes cleanly in SafeOnly mode.
        let mut rep = DoctorReport::default();
        rep.findings.push(DoctorFinding {
            id: "flow_offloading_conflict".into(),
            severity: "warning".into(),
            subsystem: "nftables".into(),
            title: "Flow offloading conflict".into(),
            quick_fix_id: "disable_flow_offloading".into(),
            ..Default::default()
        });
        rep.findings.push(DoctorFinding {
            id: "low_memory".into(),
            severity: "warning".into(),
            subsystem: "memory".into(),
            title: "Low memory".into(),
            quick_fix_id: "trim_core_memory".into(),
            ..Default::default()
        });
        let cands = crate::remediation::collect_plan_candidates(&rep);
        assert!(cands.iter().any(|c| {
            c.fix_id == "disable_flow_offloading"
                && c.risk_tier == crate::remediation::RiskTier::ConfigChange
        }));
        let safe_res = Box::pin(crate::remediation::apply_doctor_plan(
            &state,
            &core,
            crate::remediation::DoctorPlanMode::SafeOnly,
            "test",
        ))
        .await;
        assert!(safe_res.final_report.checks_total > 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
