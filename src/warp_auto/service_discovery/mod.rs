//! Service-Aware Endpoint Discovery, 4-tier TRS Catalog Integration,
//! Persistent Compatibility Matrix Cache, and Safe Deploy/Export for WARP Auto.

use std::collections::{HashMap, HashSet, VecDeque};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde_json::{Value, json};

use crate::core_mgr::{CoreManager, WarpAccountBundle};
use crate::crypto_gen::{sha256_bytes_hex, write_bytes_with_mode_if_changed};
use crate::snapshots::data_dir_for_state;
use crate::store::{AppState, BalancerConfig, GlobalSettings, OutboundSource, unix_now_secs};
use crate::transaction;

#[cfg(test)]
use super::policy::materialize_cached_nodes;
use super::policy::{materialize_cached_nodes_for_source, normalize_code_list};
use super::probe::{
    curl_via_proxy_capped, is_low_ram_host, is_valid_googlevideo_report_mapping,
    wait_cancelled_or_deadline,
};
use super::types::*;

mod cache;
mod probes;
mod profiles;

pub(super) use cache::CompatibilityMatrix;
use cache::{MatrixLookup, is_near_stale, ttl_for_status};

#[cfg(test)]
pub(super) use probes::is_allowed_googlevideo_media_url;
use probes::{
    probe_mtproto_req_pq, probe_tcp_connect_via_proxy, probe_wss_upgrade_via_proxy,
    probe_youtube_media_range_via_proxy,
};

#[cfg(test)]
use profiles::curated_service_profile;
#[cfg(test)]
pub(super) use profiles::extract_bounded_trs_profile;
use profiles::{
    ProbeKind, ServiceProbeTarget, ServiceProfileDef, curated_catalog_entries,
    direct_curl_fetch_bounded, parse_catalog_services_json, resolve_service_profile_with_context,
};

pub const TIER_ROUTING_RULESET: &str = "routing_ruleset";
pub const TIER_GENERIC_TRS: &str = "generic_trs_limited";
pub const TIER_SERVICE_APP: &str = "service_specific_app";
pub const TIER_DEEP_DIAG: &str = "deep_diagnostic";

pub const STATUS_VERIFIED: &str = "verified_profile";
pub const STATUS_REACHABLE_GENERIC: &str = "reachable_generic";
pub const STATUS_PARTIAL: &str = "partial";
pub const STATUS_FAILED: &str = "failed";
pub const STATUS_INSUFFICIENT: &str = "insufficient_data";
pub const STATUS_NOT_TESTED: &str = "not_tested";
pub const STATUS_STALE: &str = "stale";
pub const STATUS_UNTESTED: &str = "untested";
pub const STATUS_UNKNOWN: &str = "unknown";

pub const CATALOG_URL: &str =
    "https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/release/catalog.json";
pub const JSON_LIST_BASE_URL: &str =
    "https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/release/json";

const MAX_JSON_RULESET_BYTES: usize = 2 * 1024 * 1024;
const MAX_CUSTOM_PROFILES_BYTES: usize = 512 * 1024;
const MAX_RULES_SCAN: usize = 5_000;
const MAX_DOMAINS_EXTRACT: usize = 2_000;
const MATRIX_TTL_SECS: i64 = 3600;
const MAX_MATRIX_ENTRIES: usize = 64;

const NOISE_DOMAIN_TOKENS: &[&str] = &[
    "googletagmanager.com",
    "google-analytics.com",
    "doubleclick.net",
    "googlesyndication.com",
    "facebook.net",
    "sentry.io",
    "datadoghq.com",
    "crashlytics.com",
    "branch.io",
    "app-measurement.com",
    "akamaized.net",
    "akamaihd.net",
    "akadns.net",
    "edgesuite.net",
    "edgekey.net",
    "cloudfront.net",
    "fastly.net",
    "fastlylb.net",
    "conductrics.com",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceTier {
    Low,
    Standard,
    High,
}

impl ResourceTier {
    pub fn parse_or_auto(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "low" | "router_128mb" | "128mb" => Self::Low,
            "standard" | "router_256mb" | "256mb" => Self::Standard,
            "high" | "desktop_offload" | "desktop" => Self::High,
            _ => {
                if is_low_ram_host() {
                    Self::Low
                } else {
                    Self::Standard
                }
            }
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Standard => "standard",
            Self::High => "high",
        }
    }

    pub fn max_bytes_per_candidate(&self) -> usize {
        match self {
            Self::Low => 196_608,
            Self::Standard => 393_216,
            Self::High => 1_048_576,
        }
    }

    pub fn target_concurrency(&self) -> usize {
        match self {
            Self::Low => 2,
            Self::Standard | Self::High => 3,
        }
    }

    pub fn timeout_secs(&self) -> u64 {
        match self {
            Self::Low => 5,
            Self::Standard => 6,
            Self::High => 8,
        }
    }

    pub fn run_deep_optional(&self) -> bool {
        !matches!(self, Self::Low)
    }

    pub fn scan_budget_limits(&self) -> (usize, usize) {
        match self {
            Self::Low => (96, 1536 * 1024),
            Self::Standard => (240, 4 * 1024 * 1024),
            Self::High => (240, 8 * 1024 * 1024),
        }
    }
}

/// Tracks scan-wide application-layer probe count and received body/payload bytes (does NOT
/// account for wire-level TCP/TLS/QUIC encapsulation overhead). Uses `Mutex` (no 64-bit atomics).
#[derive(Debug, Default)]
struct BudgetState {
    probes_used: usize,
    app_bytes_used: usize,
    reserved_app_bytes: usize,
}

#[derive(Debug)]
pub struct ScanBudgetTracker {
    pub max_probes: usize,
    pub max_app_bytes: usize,
    inner: Mutex<BudgetState>,
}

/// RAII reservation of one probe slot and bounded app-layer byte slice inside `ScanBudgetTracker`.
pub struct BudgetReservation<'a> {
    tracker: &'a ScanBudgetTracker,
    reserved_bytes: usize,
    committed: bool,
}

impl<'a> BudgetReservation<'a> {
    pub fn granted_bytes(&self) -> usize {
        self.reserved_bytes
    }

    pub fn commit(mut self, actual_app_bytes: usize) {
        if let Ok(mut g) = self.tracker.inner.lock() {
            g.reserved_app_bytes = g.reserved_app_bytes.saturating_sub(self.reserved_bytes);
            g.app_bytes_used = g.app_bytes_used.saturating_add(actual_app_bytes);
        }
        self.reserved_bytes = 0;
        self.committed = true;
    }
}

impl Drop for BudgetReservation<'_> {
    fn drop(&mut self) {
        if !self.committed
            && self.reserved_bytes > 0
            && let Ok(mut g) = self.tracker.inner.lock()
        {
            g.reserved_app_bytes = g.reserved_app_bytes.saturating_sub(self.reserved_bytes);
        }
    }
}

impl ScanBudgetTracker {
    pub fn new(max_probes: usize, max_app_bytes: usize) -> Self {
        Self {
            max_probes,
            max_app_bytes,
            inner: Mutex::new(BudgetState::default()),
        }
    }

    pub fn for_tier(tier: ResourceTier) -> Self {
        let (max_probes, max_app_bytes) = tier.scan_budget_limits();
        Self::new(max_probes, max_app_bytes)
    }

    /// Account already-completed Stage-1..3 app-layer bytes without taking a probe reservation.
    pub fn record_app(&self, probes: usize, app_bytes: usize) {
        if let Ok(mut g) = self.inner.lock() {
            g.probes_used = g.probes_used.saturating_add(probes);
            g.app_bytes_used = g.app_bytes_used.saturating_add(app_bytes);
        }
    }

    /// Atomically reserve `probes` + `min_app_bytes..=want_app_bytes` before starting network I/O.
    pub fn try_reserve(
        &self,
        probes: usize,
        want_app_bytes: usize,
        min_app_bytes: usize,
    ) -> Option<BudgetReservation<'_>> {
        let mut g = self.inner.lock().ok()?;
        let rem_probes = self.max_probes.saturating_sub(g.probes_used);
        let used_and_res = g.app_bytes_used.saturating_add(g.reserved_app_bytes);
        let rem_bytes = self.max_app_bytes.saturating_sub(used_and_res);
        if rem_probes < probes || rem_bytes < min_app_bytes {
            return None;
        }
        let grant = want_app_bytes.min(rem_bytes).max(min_app_bytes);
        g.probes_used = g.probes_used.saturating_add(probes);
        g.reserved_app_bytes = g.reserved_app_bytes.saturating_add(grant);
        Some(BudgetReservation {
            tracker: self,
            reserved_bytes: grant,
            committed: false,
        })
    }

    #[cfg(test)]
    pub fn remaining(&self) -> (usize, usize) {
        let Ok(g) = self.inner.lock() else {
            return (0, 0);
        };
        let used_and_res = g.app_bytes_used.saturating_add(g.reserved_app_bytes);
        (
            self.max_probes.saturating_sub(g.probes_used),
            self.max_app_bytes.saturating_sub(used_and_res),
        )
    }

    #[cfg(test)]
    pub fn exceeded(&self) -> bool {
        let Ok(g) = self.inner.lock() else {
            return true;
        };
        let used_and_res = g.app_bytes_used.saturating_add(g.reserved_app_bytes);
        g.probes_used >= self.max_probes || used_and_res >= self.max_app_bytes
    }
}

#[derive(Debug, Clone, Default)]
pub struct ScanNetworkContext {
    pub fingerprint: String,
    pub dns_strategy: String,
    pub wan6_available: bool,
    pub rulesets_dir: Option<PathBuf>,
}

#[cfg(any(target_os = "linux", test))]
pub(super) fn parse_ip_addr_global_ipv4(txt: &str) -> Vec<String> {
    let mut ips = Vec::new();
    for line in txt.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        for pair in tokens.windows(2) {
            if pair[0] == "inet" {
                let cidr = pair[1].trim();
                if !cidr.is_empty() && !ips.iter().any(|x| x == cidr) {
                    ips.push(cidr.to_string());
                }
            }
        }
    }
    ips.sort_unstable();
    ips
}

#[cfg(any(target_os = "linux", test))]
pub(super) fn hash_wan_routes_and_addrs(
    entries: &[(String, Option<String>, Vec<String>)],
) -> String {
    if entries.is_empty() {
        return "wan:unknown".to_string();
    }
    let mut parts = Vec::with_capacity(entries.len());
    for (dev, via, addrs) in entries {
        let v = via.as_deref().unwrap_or("direct");
        if addrs.is_empty() {
            parts.push(format!("{dev}:{v}"));
        } else {
            parts.push(format!("{dev}:{v}@{}", addrs.join(",")));
        }
    }
    parts.sort_unstable();
    sha256_bytes_hex(parts.join("|").as_bytes())[..12].to_string()
}

pub fn detect_wan_route_fingerprint() -> String {
    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = crate::net_stack::std_ip_command()
            .args(["-4", "route", "show", "default"])
            .output()
            && out.status.success()
        {
            let txt = String::from_utf8_lossy(&out.stdout);
            let routes = crate::watchdog::parse_ipv4_default_routes(&txt);
            if !routes.is_empty() {
                let mut entries = Vec::with_capacity(routes.len());
                for r in &routes {
                    let addrs = crate::net_stack::std_ip_command()
                        .args(["-4", "-o", "addr", "show", "dev", &r.dev, "scope", "global"])
                        .output()
                        .ok()
                        .filter(|o| o.status.success())
                        .map(|o| parse_ip_addr_global_ipv4(&String::from_utf8_lossy(&o.stdout)))
                        .unwrap_or_default();
                    entries.push((r.dev.clone(), r.via.clone(), addrs));
                }
                return hash_wan_routes_and_addrs(&entries);
            }
        }
        "wan:unknown".to_string()
    }
    #[cfg(not(target_os = "linux"))]
    {
        "wan:unknown".to_string()
    }
}

pub fn compute_network_context_hash(
    settings: &GlobalSettings,
    src: &OutboundSource,
    wan6_available: bool,
    wan_route_fp: &str,
    bundle: &WarpAccountBundle,
) -> ScanNetworkContext {
    let acct_raw = format!("{}|{}", bundle.masque_device_id, bundle.wg_device_id);
    let acct_hash = if acct_raw == "|" {
        "none".to_string()
    } else {
        sha256_bytes_hex(acct_raw.as_bytes())[..12].to_string()
    };
    let dns_srvs = settings.dns_servers.join(",");
    let raw = format!(
        "wan={wan_route_fp}|v6={wan6_available}|ip6m={}|en6={}|dns={}:{}:{}:{}:{}:{}:{}:{}:{}|det={}:{}|if={}|acct={acct_hash}",
        settings.ipv6_mode,
        settings.enable_ipv6,
        settings.dns_type,
        dns_srvs,
        settings.dns_strategy,
        settings.dns_upstream_mode,
        settings.dns_detour_enabled,
        settings.dns_detour_section,
        settings.fakeip_enabled,
        settings.fakeip_inet4_range,
        settings.fakeip_inet6_range,
        src.outbound_detour_enabled,
        src.outbound_detour_section,
        src.bind_interface,
    );
    ScanNetworkContext {
        fingerprint: sha256_bytes_hex(raw.as_bytes())[..16].to_string(),
        dns_strategy: settings.dns_strategy.clone(),
        wan6_available,
        rulesets_dir: Some(crate::diagnostics::effective_rulesets_dir(settings)),
    }
}

pub fn normalize_service_ids(raw: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for item in raw {
        for part in item.split([',', ';', ' ', '\t', '\n', '\r']) {
            let clean = part.trim().to_ascii_lowercase();
            if !clean.is_empty() && !out.contains(&clean) {
                out.push(clean);
            }
        }
    }
    out
}

pub fn normalize_match_mode(raw: &str) -> String {
    if raw.trim().eq_ignore_ascii_case("any") {
        "any".to_string()
    } else {
        "and".to_string()
    }
}

// ---------------------------------------------------------------------------
// Candidate Evaluation Engine (Traffic Cap + AND/ANY Early Exit + Homogeneous Jitter)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct ServiceBatchEvalOutcome {
    pub evaluations: HashMap<String, ServiceEvalRecord>,
    pub match_mode: String,
    pub and_matched: bool,
    pub any_matched: bool,
    pub probes_sent: usize,
    pub bytes_downloaded: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServiceCompatSummary {
    pub matched: bool,
    pub and_matched: bool,
    pub any_matched: bool,
    pub partial: bool,
    pub has_stale: bool,
    pub has_untested: bool,
    pub matched_services: Vec<String>,
    pub missing_services: Vec<String>,
    pub failed_services: Vec<String>,
}

/// True when `ev` represents a verified/generic-reachable service pass that has not exceeded its
/// differential TTL (if `now_unix > 0`).
pub fn is_service_eval_passing(ev: &ServiceEvalRecord, now_unix: i64) -> bool {
    let st = ev.status.as_str();
    if st != STATUS_VERIFIED && st != STATUS_REACHABLE_GENERIC {
        return false;
    }
    if now_unix > 0 {
        let ttl = ttl_for_status(st);
        if ttl <= 0 || ev.checked_unix <= 0 || now_unix.saturating_sub(ev.checked_unix) > ttl {
            return false;
        }
    }
    true
}

/// Dynamically recompute AND/ANY service compatibility from persisted `ServiceEvalRecord`s,
/// selected service IDs, match mode, and current clock without relying on stale booleans.
pub fn recompute_service_compatibility(
    selected_services: &[String],
    match_mode: &str,
    evals: &HashMap<String, ServiceEvalRecord>,
    now_unix: i64,
) -> ServiceCompatSummary {
    let svcs = normalize_service_ids(selected_services);
    if svcs.is_empty() {
        return ServiceCompatSummary {
            matched: true,
            ..Default::default()
        };
    }

    let mut summary = ServiceCompatSummary::default();
    let mut partial_found = false;
    for sid in &svcs {
        let Some(ev) = evals.get(sid) else {
            summary.has_untested = true;
            summary.missing_services.push(sid.clone());
            continue;
        };
        let st = ev.status.as_str();
        if st == STATUS_NOT_TESTED || st == STATUS_UNTESTED {
            summary.has_untested = true;
            summary.missing_services.push(sid.clone());
            continue;
        }
        let ttl = ttl_for_status(st);
        let expired = st == STATUS_STALE
            || (now_unix > 0
                && (ev.checked_unix <= 0
                    || ttl <= 0
                    || now_unix.saturating_sub(ev.checked_unix) > ttl));
        if expired {
            summary.has_stale = true;
            summary.missing_services.push(sid.clone());
            continue;
        }
        if st == STATUS_VERIFIED || st == STATUS_REACHABLE_GENERIC {
            summary.matched_services.push(sid.clone());
        } else if st == STATUS_PARTIAL || st == STATUS_INSUFFICIENT || st == STATUS_UNKNOWN {
            partial_found = true;
            summary.failed_services.push(sid.clone());
        } else {
            summary.failed_services.push(sid.clone());
        }
    }

    summary.and_matched = summary.matched_services.len() == svcs.len();
    summary.any_matched = !summary.matched_services.is_empty();
    let mode_any = normalize_match_mode(match_mode) == "any";
    summary.matched = if mode_any {
        summary.any_matched
    } else {
        summary.and_matched
    };
    summary.partial = !summary.matched && (summary.any_matched || partial_found);
    summary
}

fn normalize_percent_encoding(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            )
        {
            let b = ((hi << 4) | lo) as u8;
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
                out.push(b);
            } else {
                out.push(b'%');
                out.push(HEX[(b >> 4) as usize]);
                out.push(HEX[(b & 0x0F) as usize]);
            }
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(crate) fn normalize_probe_target_key(kind: ProbeKind, raw: &str, default_port: u16) -> String {
    let trimmed = raw.trim();
    if matches!(kind, ProbeKind::MtprotoReqPq | ProbeKind::TcpConnect) {
        let host_clean = trimmed.trim_matches(|c| c == '[' || c == ']');
        let host_norm = if let Ok(ip) = host_clean.parse::<IpAddr>() {
            match ip {
                IpAddr::V4(v4) => v4.to_string(),
                IpAddr::V6(v6) => format!("[{v6}]"),
            }
        } else {
            host_clean.to_ascii_lowercase()
        };
        return format!("{host_norm}:{default_port}");
    }

    let before_frag = trimmed.split('#').next().unwrap_or(trimmed);
    let Some((scheme_raw, rest)) = before_frag.split_once("://") else {
        return normalize_percent_encoding(before_frag);
    };
    let scheme = scheme_raw.to_ascii_lowercase();
    let split_idx = rest.find(['/', '?']);
    let (auth_raw, tail_raw) = match split_idx {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let auth_host_port = auth_raw.rsplit_once('@').map_or(auth_raw, |(_, hp)| hp);
    let (host_raw, port_raw) = if let Some(after_open) = auth_host_port.strip_prefix('[') {
        if let Some(close_idx) = after_open.find(']') {
            let h = &after_open[..close_idx];
            let rem = &after_open[close_idx + 1..];
            (h, rem.strip_prefix(':'))
        } else {
            (auth_host_port, None)
        }
    } else if let Some((h, p)) = auth_host_port.rsplit_once(':') {
        if !h.contains(':') && !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) {
            (h, Some(p))
        } else {
            (auth_host_port, None)
        }
    } else {
        (auth_host_port, None)
    };

    let host_norm = if let Ok(ip) = host_raw.trim().parse::<IpAddr>() {
        match ip {
            IpAddr::V4(v4) => v4.to_string(),
            IpAddr::V6(v6) => format!("[{v6}]"),
        }
    } else {
        host_raw.trim().to_ascii_lowercase()
    };

    let scheme_default = match scheme.as_str() {
        "https" | "wss" => Some(443u16),
        "http" | "ws" => Some(80u16),
        _ => None,
    };
    let explicit_port = port_raw
        .and_then(|p| p.parse::<u16>().ok())
        .filter(|&p| p > 0);
    let effective_port = explicit_port
        .or(scheme_default)
        .or((default_port > 0).then_some(default_port));
    let port_suffix = match (effective_port, scheme_default) {
        (Some(ep), Some(sd)) if ep == sd => String::new(),
        (Some(ep), _) => format!(":{ep}"),
        (None, _) => String::new(),
    };

    let (path_raw, query_opt) = match tail_raw.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (tail_raw, None),
    };
    let norm_path = if path_raw.is_empty() {
        "/".to_string()
    } else {
        normalize_percent_encoding(path_raw)
    };
    let norm_tail = match query_opt {
        Some(q) => format!("{norm_path}?{}", normalize_percent_encoding(q)),
        None => norm_path,
    };
    format!("{scheme}://{host_norm}{port_suffix}{norm_tail}")
}

pub(crate) fn probe_dedup_key(tgt: &ServiceProbeTarget) -> String {
    let mut codes = tgt.expected_codes.clone();
    codes.sort_unstable();
    codes.dedup();
    let code_str: Vec<String> = codes.iter().map(u16::to_string).collect();
    let norm_target = normalize_probe_target_key(tgt.kind.clone(), &tgt.url_or_host, tgt.port);
    format!(
        "{}|{}|[{}]|{}|{}|{}|{}",
        tgt.kind.as_str(),
        norm_target,
        code_str.join(","),
        tgt.body_substring,
        tgt.forbidden_substring,
        tgt.validate_googlevideo,
        tgt.min_bytes
    )
}

/// Returns `true` when executed Telegram checks already rule out `STATUS_VERIFIED`, matching
/// `aggregate_service_eval`: requires `>= 3/5` MTProto DCs, `dc5` (`91.108.*`), `tg_web_https`, and `tg_api_bot`.
pub(crate) fn telegram_cannot_reach_verified(checks: &[ServiceCheckRecord]) -> bool {
    const MTPROTO_IDS: [&str; 5] = [
        "tg_dc1_mtproto",
        "tg_dc2_mtproto",
        "tg_dc3_mtproto",
        "tg_dc4_mtproto",
        "tg_dc5_mtproto",
    ];
    let mut mtproto_fail = 0usize;
    let mut dc5_failed = false;
    let mut web_failed = false;
    let mut api_failed = false;

    for c in checks {
        if c.ok {
            continue;
        }
        let id = c.check_id.as_str();
        if MTPROTO_IDS.contains(&id) {
            mtproto_fail += 1;
            if id == "tg_dc5_mtproto" {
                dc5_failed = true;
            }
        } else if id == "tg_web_https" {
            web_failed = true;
        } else if id == "tg_api_bot" {
            api_failed = true;
        }
    }

    mtproto_fail >= 3 || dc5_failed || web_failed || api_failed
}

pub(crate) fn aggregate_service_eval(
    prof: &ServiceProfileDef,
    checks: &[ServiceCheckRecord],
    now_unix: i64,
    base_jitter_ms: u32,
    base_loss_pct: f32,
    budget_exhausted: bool,
) -> ServiceEvalRecord {
    if prof.targets.is_empty() || checks.is_empty() {
        return ServiceEvalRecord {
            service_id: prof.service_id.clone(),
            status: STATUS_INSUFFICIENT.to_string(),
            profile_version: prof.profile_version.clone(),
            profile_tier: prof.profile_tier.to_string(),
            confidence: prof.confidence.to_string(),
            checked_unix: now_unix,
            jitter_ms: base_jitter_ms,
            loss_pct: base_loss_pct,
            failure_reason: if budget_exhausted {
                "traffic_budget_exceeded".to_string()
            } else {
                "no_checks_executed".to_string()
            },
            confidence_note: prof.auth_limitation_note.clone(),
            ..Default::default()
        };
    }

    let mut by_id: HashMap<&str, &ServiceCheckRecord> = HashMap::new();
    for c in checks {
        by_id.insert(c.check_id.as_str(), c);
    }
    let req_targets: Vec<&ServiceProbeTarget> =
        prof.targets.iter().filter(|t| t.required).collect();
    let opt_targets: Vec<&ServiceProbeTarget> =
        prof.targets.iter().filter(|t| !t.required).collect();
    let req_pass = req_targets
        .iter()
        .filter(|t| by_id.get(t.check_id.as_str()).is_some_and(|c| c.ok))
        .count();
    let req_fail = req_targets
        .iter()
        .filter(|t| by_id.get(t.check_id.as_str()).is_some_and(|c| !c.ok))
        .count();
    let req_missing = req_targets.len().saturating_sub(req_pass + req_fail);
    let opt_fail = opt_targets
        .iter()
        .filter(|t| {
            !t.requires_auth_for_full
                && !t.advisory
                && by_id.get(t.check_id.as_str()).is_some_and(|c| !c.ok)
        })
        .count();

    let mut verified_aspects: Vec<String> = Vec::new();
    let mut unverified_aspects: Vec<String> = Vec::new();
    let mut verification_scope = String::new();
    let mut custom_failure_tag: Option<String> = None;

    let status = if prof.service_id == "telegram" {
        let is_dc_ok = |id: &str| by_id.get(id).is_some_and(|c| c.ok);
        let pass_149 = [
            "tg_dc1_mtproto",
            "tg_dc2_mtproto",
            "tg_dc3_mtproto",
            "tg_dc4_mtproto",
        ]
        .into_iter()
        .filter(|id| is_dc_ok(id))
        .count();
        let pass_91 = usize::from(is_dc_ok("tg_dc5_mtproto"));
        let mtproto_pass = pass_149 + pass_91;
        let web_ok = is_dc_ok("tg_web_https");
        let api_ok = is_dc_ok("tg_api_bot");
        let any_mtproto_attempted = [
            "tg_dc1_mtproto",
            "tg_dc2_mtproto",
            "tg_dc3_mtproto",
            "tg_dc4_mtproto",
            "tg_dc5_mtproto",
        ]
        .into_iter()
        .any(|id| by_id.contains_key(id));

        if pass_149 > 0 {
            verified_aspects.push("mtproto_dc1_4_149_154".to_string());
        }
        if pass_91 > 0 {
            verified_aspects.push("mtproto_dc5_91_108".to_string());
        }
        if web_ok {
            verified_aspects.push("telegram_web_https".to_string());
        }
        if api_ok {
            verified_aspects.push("telegram_bot_api".to_string());
        }
        unverified_aspects.push("mtproto_auth_session".to_string());
        unverified_aspects.push("tg_voice_calls".to_string());
        verification_scope = "mtproto_multi_dc_and_https".to_string();

        if budget_exhausted && !any_mtproto_attempted {
            STATUS_INSUFFICIENT
        } else if mtproto_pass == 0 {
            STATUS_FAILED
        } else if mtproto_pass >= 3 && pass_149 >= 1 && pass_91 >= 1 && web_ok && api_ok {
            STATUS_VERIFIED
        } else {
            if pass_91 == 0 {
                custom_failure_tag = Some("dc5_91_108_prefix_unreachable".to_string());
            } else if mtproto_pass < 3 {
                custom_failure_tag = Some(format!("mtproto_insufficient_dcs:{mtproto_pass}/5"));
            } else if !web_ok || !api_ok {
                custom_failure_tag = Some("tg_web_or_api_failed".to_string());
            }
            STATUS_PARTIAL
        }
    } else if req_fail == 0 && req_missing == 0 {
        if prof.profile_tier == TIER_GENERIC_TRS {
            if checks.iter().any(|c| c.ok && c.check_id.contains("_ip_")) {
                verified_aspects.push("trs_tcp_reachability".to_string());
            } else {
                verified_aspects.push("trs_https_reachability".to_string());
            }
            unverified_aspects.push("app_layer_semantics".to_string());
            verification_scope = "generic_trs_reachability".to_string();
            STATUS_REACHABLE_GENERIC
        } else if opt_fail > 0 {
            STATUS_PARTIAL
        } else {
            STATUS_VERIFIED
        }
    } else if req_missing > 0 && req_fail == 0 {
        STATUS_INSUFFICIENT
    } else if req_pass > 0 {
        STATUS_PARTIAL
    } else {
        STATUS_FAILED
    };

    if prof.service_id == "discord" {
        verification_scope = "app_without_voice".to_string();
        if by_id.get("discord_rest_gateway").is_some_and(|c| c.ok) {
            verified_aspects.push("discord_rest_gateway".to_string());
        }
        if let Some(ws) = by_id.get("discord_wss_upgrade") {
            if ws.ok {
                verified_aspects.push("discord_wss_101".to_string());
                verified_aspects.push("discord_gateway_hello_op10".to_string());
            } else if ws.status_code == 101 {
                verified_aspects.push("discord_wss_101".to_string());
                unverified_aspects.push("discord_gateway_hello_op10".to_string());
            }
        }
        if by_id.get("discord_cdn_media").is_some_and(|c| c.ok) {
            verified_aspects.push("discord_cdn_media".to_string());
        }
        unverified_aspects.push("voice_udp_auth_gated".to_string());
    } else if prof.service_id == "youtube" {
        if by_id.get("youtube_robots").is_some_and(|c| c.ok)
            || by_id.get("youtube_innertube_204").is_some_and(|c| c.ok)
        {
            verified_aspects.push("youtube_control_plane".to_string());
        }
        if by_id.get("googlevideo_mapping").is_some_and(|c| c.ok) {
            verified_aspects.push("googlevideo_cdn_mapping".to_string());
        }
        if by_id.get("ytimg_thumb").is_some_and(|c| c.ok) {
            verified_aspects.push("ytimg_thumbnails".to_string());
        }
        if let Some(mr) = by_id.get("youtube_ios_media_range") {
            if mr.ok {
                verified_aspects.push("googlevideo_media_range_64k".to_string());
                verification_scope = "media_transfer_verified".to_string();
            } else if mr.error.starts_with("url_acquisition_bot_gated") {
                unverified_aspects.push("media_url_bot_gated".to_string());
                unverified_aspects.push("media_stream_playback".to_string());
                verification_scope = "url_acquisition_bot_gated".to_string();
            } else {
                unverified_aspects.push("media_stream_playback".to_string());
                verification_scope = "media_transfer_failed".to_string();
            }
        } else {
            unverified_aspects.push("media_stream_playback".to_string());
            verification_scope = "infra_and_cdn_only".to_string();
        }
    } else if verification_scope.is_empty() && prof.profile_tier == TIER_SERVICE_APP {
        verification_scope = if prof.service_id == "custom" {
            "custom_url_l7".to_string()
        } else {
            "curated_app_l7".to_string()
        };
        for c in checks {
            if c.ok {
                verified_aspects.push(c.check_id.clone());
            } else {
                unverified_aspects.push(c.check_id.clone());
            }
        }
    }

    let ok_lats: Vec<u32> = checks
        .iter()
        .filter(|c| c.ok && c.elapsed_ms > 0)
        .map(|c| c.elapsed_ms)
        .collect();
    let avg_lat = if ok_lats.is_empty() {
        0
    } else {
        ok_lats.iter().sum::<u32>() / (ok_lats.len() as u32)
    };
    let mut fails: Vec<String> = checks
        .iter()
        .filter(|c| !c.ok)
        .map(|c| {
            format!(
                "{}:{}",
                c.check_id,
                if c.error.is_empty() {
                    "failed"
                } else {
                    &c.error
                }
            )
        })
        .collect();
    if let Some(tag) = custom_failure_tag
        && !fails.iter().any(|f| f == &tag)
    {
        fails.insert(0, tag);
    }
    if budget_exhausted && !fails.iter().any(|f| f == "traffic_budget_exceeded") {
        fails.insert(0, "traffic_budget_exceeded".to_string());
    }
    fails.truncate(3);

    ServiceEvalRecord {
        service_id: prof.service_id.clone(),
        status: status.to_string(),
        profile_version: prof.profile_version.clone(),
        profile_tier: prof.profile_tier.to_string(),
        confidence: prof.confidence.to_string(),
        checked_unix: now_unix,
        latency_ms: avg_lat,
        jitter_ms: base_jitter_ms, // strictly from Stage-3 homogeneous RTT burst
        loss_pct: base_loss_pct,
        failure_reason: fails.join("; "),
        confidence_note: prof.auth_limitation_note.clone(),
        verified_aspects,
        unverified_aspects,
        verification_scope,
        checks: checks.to_vec(),
    }
}

pub(crate) struct OutcomeFinalizeParams<'a> {
    pub(crate) profiles: &'a [ServiceProfileDef],
    pub(crate) evals: &'a mut HashMap<String, ServiceEvalRecord>,
    pub(crate) match_mode: &'a str,
    pub(crate) early_exited: bool,
    pub(crate) early_reason: &'a str,
    pub(crate) now_unix: i64,
    pub(crate) probes_sent: usize,
    pub(crate) bytes_downloaded: usize,
}

pub(crate) fn finalize_and_or_any_outcome(
    params: OutcomeFinalizeParams<'_>,
) -> ServiceBatchEvalOutcome {
    let OutcomeFinalizeParams {
        profiles,
        evals,
        match_mode,
        early_exited,
        early_reason,
        now_unix,
        probes_sent,
        bytes_downloaded,
    } = params;
    if early_exited {
        for p in profiles {
            evals
                .entry(p.service_id.clone())
                .or_insert_with(|| ServiceEvalRecord {
                    service_id: p.service_id.clone(),
                    status: STATUS_NOT_TESTED.to_string(),
                    profile_version: p.profile_version.clone(),
                    profile_tier: p.profile_tier.to_string(),
                    confidence: p.confidence.to_string(),
                    checked_unix: now_unix,
                    failure_reason: String::new(),
                    confidence_note: format!(
                        "Skipped due to AND early exit after another required service failed ({early_reason})"
                    ),
                    unverified_aspects: vec!["not_tested_and_early_exit".to_string()],
                    verification_scope: "not_tested".to_string(),
                    ..Default::default()
                });
        }
    }
    let selected_ids: Vec<String> = profiles.iter().map(|p| p.service_id.clone()).collect();
    let compat = recompute_service_compatibility(&selected_ids, match_mode, evals, 0);
    ServiceBatchEvalOutcome {
        evaluations: evals.clone(),
        match_mode: normalize_match_mode(match_mode),
        and_matched: compat.and_matched,
        any_matched: compat.any_matched,
        probes_sent,
        bytes_downloaded,
    }
}

async fn execute_single_target_probe(
    proxy_port: u16,
    tgt: &ServiceProbeTarget,
    max_app_bytes: usize,
    timeout_secs: u64,
    ctrl: Option<&Arc<ScanControl>>,
    deadline: Instant,
) -> ServiceCheckRecord {
    match tgt.kind {
        ProbeKind::MtprotoReqPq => {
            let (ok, sz, ms, err) = probe_mtproto_req_pq(
                proxy_port,
                &tgt.url_or_host,
                tgt.port,
                timeout_secs,
                ctrl,
                deadline,
            )
            .await;
            ServiceCheckRecord {
                check_id: tgt.check_id.clone(),
                ok,
                required: tgt.required,
                status_code: 0,
                elapsed_ms: ms,
                bytes_transferred: sz,
                confidence: tgt.confidence.to_string(),
                error: err,
            }
        }
        ProbeKind::TcpConnect => {
            let (ok, sz, ms, err) = probe_tcp_connect_via_proxy(
                proxy_port,
                &tgt.url_or_host,
                tgt.port,
                timeout_secs,
                ctrl,
                deadline,
            )
            .await;
            ServiceCheckRecord {
                check_id: tgt.check_id.clone(),
                ok,
                required: tgt.required,
                status_code: 0,
                elapsed_ms: ms,
                bytes_transferred: sz,
                confidence: tgt.confidence.to_string(),
                error: err,
            }
        }
        ProbeKind::WssUpgrade => {
            let (ok, code, sz, ms, err) = probe_wss_upgrade_via_proxy(
                proxy_port,
                &tgt.url_or_host,
                timeout_secs,
                max_app_bytes.min(8192),
                ctrl,
                deadline,
            )
            .await;
            ServiceCheckRecord {
                check_id: tgt.check_id.clone(),
                ok,
                required: tgt.required,
                status_code: code,
                elapsed_ms: ms,
                bytes_transferred: sz,
                confidence: tgt.confidence.to_string(),
                error: err,
            }
        }
        ProbeKind::Https => {
            let per_cap = if tgt.validate_googlevideo {
                max_app_bytes.min(24_576)
            } else {
                max_app_bytes.min(65_536)
            };
            let (ok, code, sz, ms, body) = curl_via_proxy_capped(
                proxy_port,
                &tgt.url_or_host,
                per_cap.max(tgt.min_bytes).max(1024),
                timeout_secs,
                ctrl,
                deadline,
            )
            .await;
            let code_ok =
                ok && (tgt.expected_codes.is_empty() || tgt.expected_codes.contains(&code));
            let body_ok = tgt.body_substring.is_empty() || body.contains(tgt.body_substring);
            let not_forbidden = tgt.forbidden_substring.is_empty()
                || !body.to_ascii_lowercase().contains(tgt.forbidden_substring);
            let gv_ok =
                !tgt.validate_googlevideo || is_valid_googlevideo_report_mapping(code, &body);
            let sz_ok = sz >= tgt.min_bytes;
            let passed = code_ok && body_ok && not_forbidden && gv_ok && sz_ok;
            let err = if passed {
                String::new()
            } else if !not_forbidden {
                "geo_blocked".to_string()
            } else {
                format!("HTTP {code} bytes={sz}")
            };
            ServiceCheckRecord {
                check_id: tgt.check_id.clone(),
                ok: passed,
                required: tgt.required,
                status_code: code,
                elapsed_ms: ms,
                bytes_transferred: sz,
                confidence: tgt.confidence.to_string(),
                error: err,
            }
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct ServiceTargetsRunOutcome {
    pub(crate) checks: Vec<ServiceCheckRecord>,
    pub(crate) probes_sent: usize,
    pub(crate) bytes_downloaded: usize,
    pub(crate) budget_exhausted: bool,
    pub(crate) aborted: bool,
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_service_targets_concurrent<F, Fut>(
    service_id: &str,
    mode: &str,
    ordered: &[ServiceProbeTarget],
    max_concurrency: usize,
    max_bytes: usize,
    total_bytes: &mut usize,
    dedup: &mut HashMap<String, ServiceCheckRecord>,
    scan_budget: &ScanBudgetTracker,
    ctrl: Option<&Arc<ScanControl>>,
    deadline: Instant,
    mut run_probe: F,
) -> ServiceTargetsRunOutcome
where
    F: FnMut(ServiceProbeTarget, usize) -> Fut,
    Fut: std::future::Future<Output = ServiceCheckRecord> + Send + 'static,
{
    let concurrency = max_concurrency.max(1);
    let mut pending: VecDeque<(usize, ServiceProbeTarget)> =
        ordered.iter().cloned().enumerate().collect();
    let mut deferred_by_dk: HashMap<String, Vec<ServiceProbeTarget>> = HashMap::new();
    let mut in_flight_dks: HashSet<String> = HashSet::new();
    let mut reservations: HashMap<usize, BudgetReservation<'_>> = HashMap::new();
    let mut join_set: tokio::task::JoinSet<(usize, String, ServiceCheckRecord)> =
        tokio::task::JoinSet::new();
    let mut outcome = ServiceTargetsRunOutcome::default();
    let mut stop_profile = false;

    let should_stop_and = |checks: &[ServiceCheckRecord], last_required: bool, last_ok: bool| {
        if mode != "and" {
            return false;
        }
        if service_id == "telegram" {
            telegram_cannot_reach_verified(checks)
        } else {
            last_required && !last_ok
        }
    };

    loop {
        if stop_profile {
            break;
        }

        while !stop_profile && join_set.len() < concurrency {
            if ctrl.is_some_and(|c| c.is_cancelled()) || Instant::now() >= deadline {
                outcome.aborted = true;
                stop_profile = true;
                break;
            }
            let Some((idx, tgt)) = pending.pop_front() else {
                break;
            };
            let dk = probe_dedup_key(&tgt);
            if let Some(prev) = dedup.get(&dk) {
                let mut cloned = prev.clone();
                cloned.check_id = tgt.check_id.clone();
                cloned.required = tgt.required;
                let passed = cloned.ok;
                let req = cloned.required;
                outcome.checks.push(cloned);
                if should_stop_and(&outcome.checks, req, passed) {
                    stop_profile = true;
                    break;
                }
                continue;
            }
            if in_flight_dks.contains(&dk) {
                deferred_by_dk.entry(dk).or_default().push(tgt);
                continue;
            }
            let in_flight_reserved: usize = reservations
                .values()
                .map(BudgetReservation::granted_bytes)
                .sum();
            let cand_rem = max_bytes.saturating_sub(total_bytes.saturating_add(in_flight_reserved));
            let min_need = match tgt.kind {
                ProbeKind::MtprotoReqPq | ProbeKind::TcpConnect => {
                    tgt.estimated_bytes.clamp(64, 128)
                }
                _ => tgt.min_bytes.max(tgt.estimated_bytes.min(1024)),
            };
            if cand_rem < min_need {
                if !join_set.is_empty() {
                    pending.push_front((idx, tgt));
                    break;
                }
                outcome.budget_exhausted = true;
                stop_profile = true;
                break;
            }
            let want_bytes = cand_rem.min(tgt.estimated_bytes.max(min_need));
            let Some(res) = scan_budget.try_reserve(1, want_bytes, min_need) else {
                if !join_set.is_empty() {
                    pending.push_front((idx, tgt));
                    break;
                }
                outcome.budget_exhausted = true;
                stop_profile = true;
                break;
            };
            let granted = res.granted_bytes();
            reservations.insert(idx, res);
            in_flight_dks.insert(dk.clone());
            outcome.probes_sent += 1;
            let fut = run_probe(tgt, granted);
            join_set.spawn(async move {
                let rec = fut.await;
                (idx, dk, rec)
            });
        }

        if stop_profile || join_set.is_empty() {
            break;
        }

        let next_item = tokio::select! {
            joined = join_set.join_next() => joined,
            _ = wait_cancelled_or_deadline(ctrl, deadline) => {
                outcome.aborted = true;
                break;
            }
        };
        let Some(joined) = next_item else {
            break;
        };
        let Ok((idx, dk, rec)) = joined else {
            continue;
        };
        if let Some(res) = reservations.remove(&idx) {
            res.commit(rec.bytes_transferred);
        }
        in_flight_dks.remove(&dk);
        *total_bytes = total_bytes.saturating_add(rec.bytes_transferred);
        outcome.bytes_downloaded = outcome
            .bytes_downloaded
            .saturating_add(rec.bytes_transferred);
        dedup.insert(dk.clone(), rec.clone());
        let passed = rec.ok;
        let req = rec.required;
        outcome.checks.push(rec);
        if should_stop_and(&outcome.checks, req, passed) {
            break;
        }
        if let Some(deferred) = deferred_by_dk.remove(&dk)
            && let Some(prev) = dedup.get(&dk)
        {
            for dt in deferred {
                let mut cloned = prev.clone();
                cloned.check_id = dt.check_id;
                cloned.required = dt.required;
                let d_ok = cloned.ok;
                let d_req = cloned.required;
                outcome.checks.push(cloned);
                if should_stop_and(&outcome.checks, d_req, d_ok) {
                    stop_profile = true;
                    break;
                }
            }
        }
    }

    join_set.abort_all();
    drop(reservations);
    outcome
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn evaluate_candidate_services_native(
    proxy_port: u16,
    src: &OutboundSource,
    cand: &CandidateEndpoint,
    i1_val: &str,
    colo: &str,
    colo_cc: &str,
    exit_cc: &str,
    egress_ip_hash: &str,
    base_bytes_used: usize,
    base_jitter_ms: u32,
    base_loss_pct: f32,
    core_version: &str,
    net_ctx: &ScanNetworkContext,
    data_dir: &Path,
    scan_budget: &ScanBudgetTracker,
    shared_matrix: &Arc<Mutex<CompatibilityMatrix>>,
    ctrl: Option<&Arc<ScanControl>>,
    deadline: Instant,
) -> ServiceBatchEvalOutcome {
    let service_ids = normalize_service_ids(&src.warp_auto_services);
    let mode = normalize_match_mode(&src.warp_auto_match_mode);
    let tier = ResourceTier::parse_or_auto(&src.warp_auto_resource_tier);
    let max_bytes = tier.max_bytes_per_candidate();
    let timeout_secs = tier.timeout_secs();
    let now_unix = unix_now_secs();

    let mut profiles = Vec::new();
    for sid in &service_ids {
        if let Some(p) = resolve_service_profile_with_context(
            data_dir,
            net_ctx.rulesets_dir.as_deref(),
            sid,
            &src.warp_auto_check_custom_url,
        )
        .await
        {
            profiles.push(p);
        }
    }
    if profiles.is_empty() {
        return ServiceBatchEvalOutcome {
            evaluations: HashMap::new(),
            match_mode: mode,
            and_matched: false,
            any_matched: false,
            probes_sent: 0,
            bytes_downloaded: 0,
        };
    }

    let v6_flag = if net_ctx.wan6_available {
        "v6=1"
    } else {
        "v6=0"
    };
    let resolved_awg = ResolvedWarpAutoAwgProfile::resolve_for_protocol(src, &cand.protocol);
    let awg_params = resolved_awg
        .as_ref()
        .map(ResolvedWarpAutoAwgProfile::params_signature)
        .unwrap_or_default();
    let effective_mtu = resolved_awg.as_ref().map_or(WARP_AUTO_FIXED_MTU, |p| p.mtu);
    let extra_tag = format!("{v6_flag}|tier={}", tier.as_str());
    let params_hash = CompatibilityMatrix::transport_params_hash_ext(
        &cand.protocol,
        &cand.sni,
        effective_mtu,
        i1_val,
        &awg_params,
        &net_ctx.dns_strategy,
        &extra_tag,
    );

    let mut dedup: HashMap<String, ServiceCheckRecord> = HashMap::new();
    let mut evals: HashMap<String, ServiceEvalRecord> = HashMap::new();
    let mut total_bytes = base_bytes_used;
    let mut extra_bytes = 0usize;
    let mut probes_sent = 0usize;
    let mut early_exited = false;
    let mut early_reason = String::new();

    for prof in &profiles {
        if ctrl.is_some_and(|c| c.is_cancelled()) || Instant::now() >= deadline {
            break;
        }
        let lookup = MatrixLookup {
            transport: &cand.protocol,
            endpoint: &cand.endpoint,
            service_id: &prof.service_id,
            network_context: &net_ctx.fingerprint,
            core_version,
            params_hash: &params_hash,
            observed_colo: colo,
            observed_exit_country: exit_cc,
            observed_egress_ip_hash: egress_ip_hash,
        };
        let cached_opt = shared_matrix
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_fresh_eval(&lookup, &prof.profile_version, now_unix);
        if let Some(mut cached) = cached_opt {
            let near_stale_ok = if is_near_stale(&cached, now_unix) {
                if let Some(first_req) = prof
                    .targets
                    .iter()
                    .find(|t| t.required)
                    .or_else(|| prof.targets.first())
                {
                    let cand_rem = max_bytes.saturating_sub(total_bytes);
                    let want = cand_rem.min(first_req.estimated_bytes.max(1024));
                    if let Some(res) = scan_budget.try_reserve(1, want, 256) {
                        let re = execute_single_target_probe(
                            proxy_port,
                            first_req,
                            res.granted_bytes(),
                            timeout_secs,
                            ctrl,
                            deadline,
                        )
                        .await;
                        res.commit(re.bytes_transferred);
                        probes_sent += 1;
                        extra_bytes += re.bytes_transferred;
                        total_bytes += re.bytes_transferred;
                        re.ok
                    } else {
                        false
                    }
                } else {
                    true
                }
            } else {
                true
            };
            if near_stale_ok {
                if is_near_stale(&cached, now_unix) {
                    cached.checked_unix = now_unix;
                    shared_matrix
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .record(
                            &cand.protocol,
                            &cand.endpoint,
                            colo,
                            colo_cc,
                            exit_cc,
                            egress_ip_hash,
                            &net_ctx.fingerprint,
                            core_version,
                            &params_hash,
                            cached.clone(),
                        );
                }
                let status_ok = is_service_eval_passing(&cached, 0);
                evals.insert(prof.service_id.clone(), cached);
                if mode == "and" && !status_ok {
                    early_exited = true;
                    early_reason = format!("skipped_after_{}_cached", prof.service_id);
                    break;
                }
                continue;
            }
        }

        let mut ordered: Vec<ServiceProbeTarget> = prof
            .targets
            .iter()
            .filter(|t| t.required)
            .cloned()
            .collect();
        if tier.run_deep_optional() || prof.service_id == "telegram" {
            ordered.extend(prof.targets.iter().filter(|t| !t.required).cloned());
        }

        let target_run = run_service_targets_concurrent(
            &prof.service_id,
            &mode,
            &ordered,
            tier.target_concurrency(),
            max_bytes,
            &mut total_bytes,
            &mut dedup,
            scan_budget,
            ctrl,
            deadline,
            |tgt, granted| {
                let ctrl_c = ctrl.cloned();
                async move {
                    execute_single_target_probe(
                        proxy_port,
                        &tgt,
                        granted,
                        timeout_secs,
                        ctrl_c.as_ref(),
                        deadline,
                    )
                    .await
                }
            },
        )
        .await;
        let mut checks = target_run.checks;
        probes_sent += target_run.probes_sent;
        extra_bytes += target_run.bytes_downloaded;
        let budget_exhausted = target_run.budget_exhausted;
        if target_run.aborted {
            break;
        }

        // High-tier optional advisory YouTube IOS media playback probe (never rejects valid infra).
        if !budget_exhausted
            && prof.service_id == "youtube"
            && tier == ResourceTier::High
            && !checks.is_empty()
            && checks.iter().filter(|c| c.required).all(|c| c.ok)
        {
            let cand_rem = max_bytes.saturating_sub(total_bytes);
            if cand_rem >= 32 * 1024 {
                let (mr, mr_probes) = probe_youtube_media_range_via_proxy(
                    proxy_port,
                    scan_budget,
                    cand_rem,
                    timeout_secs,
                    ctrl,
                    deadline,
                )
                .await;
                probes_sent += mr_probes;
                total_bytes += mr.bytes_transferred;
                extra_bytes += mr.bytes_transferred;
                if mr_probes > 0 || mr.error != "traffic_budget_exceeded" {
                    checks.push(mr);
                }
            }
        }

        let ev = aggregate_service_eval(
            prof,
            &checks,
            now_unix,
            base_jitter_ms,
            base_loss_pct,
            budget_exhausted,
        );
        let verified = is_service_eval_passing(&ev, 0);
        shared_matrix
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .record(
                &cand.protocol,
                &cand.endpoint,
                colo,
                colo_cc,
                exit_cc,
                egress_ip_hash,
                &net_ctx.fingerprint,
                core_version,
                &params_hash,
                ev.clone(),
            );
        evals.insert(prof.service_id.clone(), ev);

        if mode == "and" && !verified {
            early_exited = true;
            early_reason = format!("skipped_after_{}", prof.service_id);
            break;
        }
    }

    finalize_and_or_any_outcome(OutcomeFinalizeParams {
        profiles: &profiles,
        evals: &mut evals,
        match_mode: &mode,
        early_exited,
        early_reason: &early_reason,
        now_unix,
        probes_sent,
        bytes_downloaded: extra_bytes,
    })
}

// ---------------------------------------------------------------------------
// Public API Helpers: Catalog, Deploy (Section / urltest Balancer), Safe Export
// ---------------------------------------------------------------------------

pub(super) fn runtime_matrix_cache_path() -> Option<PathBuf> {
    super::types::warp_auto_runtime_tmpfs_dir()
        .ok()
        .map(|d| d.join("compatibility_matrix.json"))
}

pub(super) fn runtime_trs_catalog_cache_path() -> Option<PathBuf> {
    super::types::warp_auto_runtime_tmpfs_dir()
        .ok()
        .map(|d| d.join("trs_catalog.json"))
}

pub(super) fn runtime_trs_json_dir() -> Option<PathBuf> {
    super::types::warp_auto_runtime_tmpfs_dir()
        .ok()
        .map(|d| d.join("trs_json"))
}

pub(super) fn load_runtime_compatibility_matrix() -> CompatibilityMatrix {
    CompatibilityMatrix::load_or_empty(runtime_matrix_cache_path(), MATRIX_TTL_SECS)
}

pub(super) fn flush_runtime_compatibility_matrix(
    shared_matrix: &Arc<Mutex<CompatibilityMatrix>>,
    now_unix: i64,
) {
    let mut matrix = shared_matrix.lock().unwrap_or_else(|e| e.into_inner());
    matrix.prune_expired(now_unix);
    let _ = matrix.save();
}

pub async fn get_services_catalog_json(_state: &AppState, refresh: bool) -> Value {
    let cache_path_opt = runtime_trs_catalog_cache_path();
    let mut offline_fallback = false;
    let mut services = curated_catalog_entries();

    let need_fetch = refresh || !cache_path_opt.as_ref().is_some_and(|p| p.is_file());
    let fetched = if need_fetch {
        direct_curl_fetch_bounded(CATALOG_URL, MAX_JSON_RULESET_BYTES, 6).await
    } else {
        None
    };

    if let Some(raw) = fetched {
        let parsed = parse_catalog_services_json(&raw);
        if !parsed.is_empty() {
            if let Some(ref cache_path) = cache_path_opt {
                let is_sym =
                    std::fs::symlink_metadata(cache_path).is_ok_and(|m| m.file_type().is_symlink());
                if !is_sym {
                    let _ = write_bytes_with_mode_if_changed(cache_path, raw.as_bytes(), 0o600);
                }
            }
            services = parsed;
        } else {
            offline_fallback = true;
        }
    } else if let Some(cached) = cache_path_opt
        .as_ref()
        .and_then(|cp| read_bounded_non_symlink_text(cp, MAX_JSON_RULESET_BYTES))
    {
        let parsed = parse_catalog_services_json(&cached);
        if !parsed.is_empty() {
            services = parsed;
        } else {
            offline_fallback = true;
        }
    } else {
        offline_fallback = true;
    }

    json!({
        "ok": true,
        "success": true,
        "offline_fallback": offline_fallback,
        "tiers": [TIER_ROUTING_RULESET, TIER_GENERIC_TRS, TIER_SERVICE_APP, TIER_DEEP_DIAG],
        "services": services,
    })
}

pub async fn deploy_warp_auto_slots(core: &Arc<CoreManager>, req: &Value) -> anyhow::Result<Value> {
    let source_id = req
        .get("source_id")
        .or_else(|| req.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let mode = req
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("balancer")
        .trim()
        .to_ascii_lowercase();
    let target_id = req
        .get("target_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if source_id.is_empty() {
        anyhow::bail!("source_id is required");
    }

    let data_dir = data_dir_for_state(&core.state);
    let st_path = super::types::state_file_path(&data_dir, &source_id);
    let (src_snapshot, preflight_nodes) = {
        let d = core.state.data.read().await;
        let Some(src) = d
            .outbound_sources
            .iter()
            .find(|s| s.id == source_id && s.source_type == "warp_auto")
        else {
            anyhow::bail!("WARP Auto source '{source_id}' not found");
        };
        (src.clone(), src.cached_nodes.clone())
    };

    let req_slots: Option<HashSet<u8>> = req.get("slots").and_then(Value::as_array).map(|arr| {
        arr.iter()
            .filter_map(|v| v.as_u64().and_then(|n| u8::try_from(n).ok()))
            .collect()
    });

    let req_services = normalize_service_ids(&src_snapshot.warp_auto_services);
    let match_mode = normalize_match_mode(&src_snapshot.warp_auto_match_mode);
    let include_partial = req
        .get("include_partial")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let now_unix = unix_now_secs();

    let st = super::types::load_state_file(&st_path).unwrap_or_default();
    let tags: Vec<String> = st
        .slots
        .iter()
        .filter(|s| s.health != SlotHealthState::Empty && !s.endpoint.is_empty())
        .filter(|s| req_slots.as_ref().is_none_or(|rs| rs.contains(&s.slot)))
        .filter(|s| {
            if req_slots.is_some() || req_services.is_empty() {
                return true;
            }
            let compat = recompute_service_compatibility(
                &req_services,
                &match_mode,
                &s.service_evaluations,
                now_unix,
            );
            compat.matched || (include_partial && compat.partial)
        })
        .map(|s| s.tag.clone())
        .collect();
    if tags.is_empty() && !(req_services.is_empty() || req_slots.is_some()) {
        anyhow::bail!(
            "No active WARP Auto slots match selected service policy for '{source_id}' (run scan or pass slots explicitly)"
        );
    }
    if tags.is_empty() && preflight_nodes.is_empty() {
        anyhow::bail!("No active WARP Auto slots available to deploy for '{source_id}'");
    }
    if mode == "section" && target_id.is_empty() {
        anyhow::bail!("target_id is required when mode == 'section'");
    }

    let source_id_for_patch = source_id.clone();
    let mode_for_patch = mode.clone();
    let target_id_for_patch = target_id.clone();
    let tags_for_patch = tags.clone();
    let st_slots = st.slots.clone();
    let fallback_allowed = req_services.is_empty() || req_slots.is_some();

    let patch_outcome = Box::pin(transaction::commit_patched_transaction_boxed(
        &core.state,
        "save",
        |store| {
            let Some(src_idx) = store
                .outbound_sources
                .iter()
                .position(|s| s.id == source_id_for_patch && s.source_type == "warp_auto")
            else {
                return transaction::StorePatchOutcome::Abort(Err(format!(
                    "WARP Auto source '{source_id_for_patch}' not found"
                )));
            };

            let effective_tags = if !tags_for_patch.is_empty() {
                tags_for_patch.clone()
            } else if fallback_allowed {
                store.outbound_sources[src_idx]
                    .cached_nodes
                    .iter()
                    .map(|n| n.tag.clone())
                    .collect()
            } else {
                Vec::new()
            };
            if effective_tags.is_empty() {
                return transaction::StorePatchOutcome::Abort(Err(format!(
                    "No active WARP Auto slots available to deploy for '{source_id_for_patch}'"
                )));
            }

            let deployed_id: String = if mode_for_patch == "section" {
                let Some(sec) = store
                    .sections
                    .iter_mut()
                    .find(|s| s.id == target_id_for_patch)
                else {
                    return transaction::StorePatchOutcome::Abort(Err(format!(
                        "Section '{target_id_for_patch}' not found"
                    )));
                };
                let prefix = format!("warp-auto-{source_id_for_patch}-");
                let keep_and_merge = |list: &mut Vec<String>| {
                    list.retain(|t| !t.starts_with(&prefix));
                    for tag in &effective_tags {
                        if !list.contains(tag) {
                            list.push(tag.clone());
                        }
                    }
                };
                keep_and_merge(&mut sec.section_include_outbounds);
                keep_and_merge(&mut sec.dashboard_include_outbounds);
                target_id_for_patch.clone()
            } else {
                let bal_id = if target_id_for_patch.is_empty() {
                    format!(
                        "bal_wa_{}",
                        super::types::sanitize_source_id(&source_id_for_patch)
                    )
                } else {
                    target_id_for_patch.clone()
                };
                if let Some(bal) = store.balancers.iter_mut().find(|b| b.id == bal_id) {
                    bal.enabled = true;
                    bal.balancer_type = "urltest".to_string();
                    bal.include_servers = effective_tags.clone();
                    if bal.check_interval == 0 {
                        bal.check_interval = 30;
                    }
                    if bal.tolerance == 0 {
                        bal.tolerance = 50;
                    }
                } else {
                    store.balancers.push(BalancerConfig {
                        id: bal_id.clone(),
                        enabled: true,
                        name: format!("WARP Auto ({source_id_for_patch})"),
                        balancer_type: "urltest".to_string(),
                        mode: "least_test".to_string(),
                        check_interval: 30,
                        tolerance: 50,
                        include_servers: effective_tags.clone(),
                        ..Default::default()
                    });
                }
                bal_id
            };

            if store.outbound_sources[src_idx].cached_nodes.is_empty() && !st_slots.is_empty() {
                let nodes = materialize_cached_nodes_for_source(
                    &store.outbound_sources[src_idx],
                    &st_slots,
                );
                store.outbound_sources[src_idx].cached_nodes = nodes;
            }
            transaction::StorePatchOutcome::Commit(Ok((deployed_id, effective_tags)))
        },
    ))
    .await?;

    let (deployed_id, effective_tags) = match patch_outcome {
        transaction::StorePatchOutcome::Commit(Ok(res)) => res,
        transaction::StorePatchOutcome::Commit(Err(msg))
        | transaction::StorePatchOutcome::Abort(Err(msg)) => anyhow::bail!("{msg}"),
        transaction::StorePatchOutcome::Abort(Ok(_)) => unreachable!(),
    };
    {
        let cur = core.state.data.read().await;
        crate::ubus_bridge::sync_from_store_to_json_and_cache(&cur);
    }
    let _ = Box::pin(core.apply_or_reload()).await;

    Ok(json!({
        "ok": true,
        "success": true,
        "mode": if mode == "section" { "section" } else { "balancer" },
        "target_id": deployed_id,
        "source_id": source_id,
        "tags": effective_tags,
    }))
}

pub async fn export_warp_auto_source(state: &AppState, source_id: &str) -> anyhow::Result<Value> {
    let clean_id = source_id.trim();
    if clean_id.is_empty() {
        anyhow::bail!("source_id is required");
    }
    let src = {
        let d = state.data.read().await;
        d.outbound_sources
            .iter()
            .find(|s| s.id == clean_id && s.source_type == "warp_auto")
            .cloned()
    }
    .ok_or_else(|| anyhow::anyhow!("WARP Auto source '{clean_id}' not found"))?;

    let data_dir = data_dir_for_state(state);
    let st_path = super::types::state_file_path(&data_dir, &src.id);
    let st = super::types::load_state_file(&st_path).unwrap_or_default();
    let svcs = normalize_service_ids(&src.warp_auto_services);
    let mode = normalize_match_mode(&src.warp_auto_match_mode);
    let now_unix = unix_now_secs();

    let exported_slots: Vec<Value> = st
        .slots
        .iter()
        .filter(|s| s.health != SlotHealthState::Empty && !s.endpoint.is_empty())
        .map(|s| {
            let compat =
                recompute_service_compatibility(&svcs, &mode, &s.service_evaluations, now_unix);
            json!({
                "slot": s.slot,
                "tag": s.tag,
                "protocol": s.protocol,
                "endpoint": s.endpoint,
                "host": s.host,
                "port": s.port,
                "sni": s.sni,
                "colo": s.colo,
                "colo_country": s.colo_country,
                "exit_country": s.exit_country,
                "latency_ms": s.latency_ms,
                "jitter_ms": s.jitter_ms,
                "loss_pct": s.loss_pct,
                "health": s.health,
                "service_and_matched": compat.and_matched,
                "service_any_matched": compat.any_matched,
                "service_evaluations": s.service_evaluations,
                "credentials_redacted": true,
            })
        })
        .collect();

    let raw_payload = json!({
        "ok": true,
        "success": true,
        "schema_version": 1,
        "source_id": src.id,
        "name": src.name,
        "protocol": WarpAutoProtocol::parse(&src.warp_auto_protocol).as_str(),
        "services": normalize_service_ids(&src.warp_auto_services),
        "match_mode": normalize_match_mode(&src.warp_auto_match_mode),
        "resource_tier": ResourceTier::parse_or_auto(&src.warp_auto_resource_tier).as_str(),
        "include_colos": normalize_code_list(&src.warp_auto_include_colos),
        "exclude_colos": normalize_code_list(&src.warp_auto_exclude_colos),
        "include_colo_countries": normalize_code_list(&src.warp_auto_include_colo_countries),
        "exclude_colo_countries": normalize_code_list(&src.warp_auto_exclude_colo_countries),
        "include_exit_countries": normalize_code_list(&src.warp_auto_include_exit_countries),
        "exclude_exit_countries": normalize_code_list(&src.warp_auto_exclude_exit_countries),
        "slots": exported_slots,
    });
    let safe = crate::crypto_gen::redact_json_value(&raw_payload);
    Ok(safe)
}

#[cfg(test)]
mod tests;
