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

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct DryRunChange {
    pub path: String,
    pub label: String,
    pub before: String,
    pub after: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct DryRunPreview {
    pub changes: Vec<DryRunChange>,
    pub restart_impact: String,
    pub writes_flash: bool,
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
    #[serde(default)]
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<DryRunPreview>,
}

pub type VerifiedFixOutcome = (VerifiedFixResult, Option<Box<DoctorReport>>);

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

pub(super) fn is_en_lang(lang: &str) -> bool {
    lang.trim().eq_ignore_ascii_case("en")
}

pub fn evaluate_odhcpd_ipv6_dns(dhcp_conf_raw: &str, odhcpd_present: bool) -> (bool, String) {
    evaluate_odhcpd_ipv6_dns_lang(dhcp_conf_raw, odhcpd_present, false)
}

pub(super) fn evaluate_odhcpd_ipv6_dns_lang(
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

pub(super) fn format_anomalies_detail(anom_hosts: &[Value]) -> String {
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
pub(super) fn build_doctor_report_boxed<'a>(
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

pub(super) fn bin_available_in_system(bin: &str) -> bool {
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

mod doctor;
mod probes;
mod quick_fix;
mod route_explain;
mod speedtest_mtu;
mod support_bundle;

#[cfg(test)]
mod tests;

pub use doctor::*;
pub use probes::*;
pub use quick_fix::*;
pub use route_explain::*;
pub use speedtest_mtu::*;
pub use support_bundle::*;

#[cfg(test)]
pub(crate) use probes::build_ipv6_leak_summary;
pub(crate) use route_explain::{domain_matches_excluded_token, explain_route_static};
#[cfg(feature = "monitoring-full")]
pub(crate) use support_bundle::local_dns_probe_addr_for;
pub(crate) use support_bundle::{
    FAKEIP_PROBE_DOMAIN, FakeIpProbePayloadInput, build_dns_query_packet,
    format_fakeip_probe_payload, local_dns_probe_addr, parse_dns_fakeip_response, resolve_curl_bin,
};
