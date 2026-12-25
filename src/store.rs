//! Persistent state and data models for `tachyon` (Pure-Rust OpenWrt Router Orchestrator).
//!
//! Designed for minimal memory footprint (<1.5 MB in-memory state) and zero NAND flash wear:
//! configuration writes pass through `write_json_if_changed`, and all runtime telemetry rings/maps
//! have strict capacity caps and automatic TTL eviction.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::RwLock;

use crate::crypto_gen;
use crate::sys_info::{LanDevice, ProcessIdentity};

pub const MAX_THROUGHPUT_POINTS: usize = 60;
pub const MAX_RECENT_LOGS: usize = 150;
pub const MAX_EVENTS_RING: usize = 200;
pub const MAX_HONEYPOT_HITS: usize = 100;
pub const MAX_HONEYPOT_STRIKES: usize = 2048;
pub const MAX_SESSIONS: usize = 64;
pub const MAX_NODE_LATENCIES: usize = 2048;
pub const MAX_JOBS: usize = 16;
pub const MAX_OUTBOUND_DELTA_ENTRIES: usize = 512;
pub const OUTBOUND_DELTA_TTL_SECS: i64 = 300;
pub const MAX_GROUP_FLAP_GROUPS: usize = 64;
pub const MAX_GROUP_FLAP_EVENTS_PER_GROUP: usize = 16;
pub const MAX_GROUP_FLAP_RECENT_TARGETS: usize = 8;
pub const GROUP_FLAP_WINDOW_SECS: i64 = 600;
pub const GROUP_FLAP_THRESHOLD: usize = 4;
pub const LEGACY_UCI_BACKUP_PATH: &str = "/etc/tachyon/backup-pre-2.0/tachyon.uci";
pub const LEGACY_UCI_IMPORTED_MIGRATION: &str = "legacy_uci_imported_v1";

#[cfg(any(not(target_has_atomic = "64"), test))]
struct FallbackAtomicU64(std::sync::Mutex<u64>);

#[cfg(any(not(target_has_atomic = "64"), test))]
impl FallbackAtomicU64 {
    const fn new(val: u64) -> Self {
        Self(std::sync::Mutex::new(val))
    }

    fn load(&self, _order: Ordering) -> u64 {
        *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn store(&self, val: u64, _order: Ordering) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = val;
    }

    fn fetch_add(&self, val: u64, _order: Ordering) -> u64 {
        let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let prev = *guard;
        *guard = prev.wrapping_add(val);
        prev
    }
}

/// Drop-in `AtomicU64` wrapper that uses native `std::sync::atomic::AtomicU64`
/// when `target_has_atomic = "64"` and falls back to `Mutex<u64>` on MIPS32.
pub struct PortableAtomicU64(
    #[cfg(target_has_atomic = "64")] std::sync::atomic::AtomicU64,
    #[cfg(not(target_has_atomic = "64"))] FallbackAtomicU64,
);

impl Default for PortableAtomicU64 {
    fn default() -> Self {
        Self::new(0)
    }
}

impl PortableAtomicU64 {
    pub const fn new(val: u64) -> Self {
        #[cfg(target_has_atomic = "64")]
        {
            Self(std::sync::atomic::AtomicU64::new(val))
        }
        #[cfg(not(target_has_atomic = "64"))]
        {
            Self(FallbackAtomicU64::new(val))
        }
    }

    pub fn load(&self, order: Ordering) -> u64 {
        self.0.load(order)
    }

    pub fn store(&self, val: u64, order: Ordering) {
        self.0.store(val, order);
    }

    pub fn fetch_add(&self, val: u64, order: Ordering) -> u64 {
        self.0.fetch_add(val, order)
    }
}

/// Effective Tachyon daemon version (supports prerelease SemVer via `TACHYON_BUILD_VERSION`).
pub const TACHYON_VERSION: &str = match option_env!("TACHYON_BUILD_VERSION") {
    Some(v) if !v.is_empty() => v,
    _ => env!("CARGO_PKG_VERSION"),
};

/// Git commit SHA baked into the binary at build time (via `build.rs` / `TACHYON_BUILD_COMMIT`).
pub const TACHYON_COMMIT_SHA: &str = match option_env!("TACHYON_BUILD_COMMIT") {
    Some(v) if !v.is_empty() => v,
    _ => "",
};

/// Build edition (`"full"` or `"light"`).
pub const TACHYON_EDITION: &str = if cfg!(feature = "full") {
    "full"
} else {
    "light"
};

pub const HAS_SERVER_INBOUNDS: bool = cfg!(feature = "server-inbounds");
pub const HAS_TG_BOT: bool = cfg!(feature = "tg-bot");
pub const HAS_AI_DOCTOR: bool = cfg!(feature = "ai-doctor");
pub const HAS_MCP: bool = cfg!(feature = "mcp");
pub const HAS_PARENTAL: bool = cfg!(feature = "parental");
pub const HAS_ADGUARD_HOSTS: bool = cfg!(feature = "adguard-hosts");
pub const HAS_FUZZER: bool = cfg!(feature = "fuzzer");
pub const HAS_SMART_DETECT: bool = cfg!(feature = "smart-detect");
pub const HAS_SWITCH_HISTORY: bool = cfg!(feature = "switch-history");
pub const HAS_CONFIG_HISTORY: bool = cfg!(feature = "config-history");
pub const HAS_MONITORING_FULL: bool = cfg!(feature = "monitoring-full");
pub const HAS_WARP_AUTO: bool = cfg!(feature = "warp-auto");

pub fn edition_capabilities_json() -> Value {
    json!({
        "edition": TACHYON_EDITION,
        "server_inbounds": HAS_SERVER_INBOUNDS,
        "tg_bot": HAS_TG_BOT,
        "ai_doctor": HAS_AI_DOCTOR,
        "mcp": HAS_MCP,
        "parental": HAS_PARENTAL,
        "adguard_hosts": HAS_ADGUARD_HOSTS,
        "fuzzer": HAS_FUZZER,
        "smart_detect": HAS_SMART_DETECT,
        "switch_history": HAS_SWITCH_HISTORY,
        "config_history": HAS_CONFIG_HISTORY,
        "monitoring_full": HAS_MONITORING_FULL,
        "warp_auto": HAS_WARP_AUTO,
    })
}

pub fn unix_now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Decodes subscription header metadata (`profile-title`, `announce`) that carries a
/// `base64:` prefix (standard or URL-safe base64, padded or unpadded) into UTF-8 text.
/// Returns the original string untouched if it has no `base64:` prefix or fails to decode.
pub fn decode_sub_header_value(raw: &str) -> String {
    let trimmed = raw.trim();
    let Some(prefix) = trimmed.get(..7) else {
        return raw.to_string();
    };
    if !prefix.eq_ignore_ascii_case("base64:") {
        return raw.to_string();
    }
    let payload = trimmed[7..].trim();
    if payload.is_empty() {
        return raw.to_string();
    }
    let try_decode = |s: &str| {
        base64::engine::general_purpose::STANDARD
            .decode(s)
            .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(s))
            .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(s))
            .or_else(|_| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(s))
    };
    let decoded = try_decode(payload).or_else(|_| {
        let compact: String = payload
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        try_decode(&compact)
    });
    match decoded {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(_) => raw.to_string(),
        },
        Err(_) => raw.to_string(),
    }
}

fn default_true() -> bool {
    true
}

fn default_panel_auth_mode() -> String {
    "luci".to_string()
}

pub fn normalize_panel_auth_mode(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "custom" | "separate" | "panel" | "local" => "custom".to_string(),
        _ => "luci".to_string(),
    }
}

pub fn effective_panel_auth_mode_for(raw: &str, is_entware: bool) -> String {
    if is_entware {
        "custom".to_string()
    } else {
        normalize_panel_auth_mode(raw)
    }
}

pub fn effective_panel_auth_mode(raw: &str) -> String {
    effective_panel_auth_mode_for(raw, crate::platform::is_entware())
}

pub(crate) fn ensure_entware_default_panel_auth_for(
    settings: &mut GlobalSettings,
    is_entware: bool,
) -> bool {
    if !is_entware {
        return false;
    }
    let mut changed = false;
    if settings.panel_auth_mode != "custom" {
        settings.panel_auth_mode = "custom".to_string();
        changed = true;
    }
    if settings.admin_user.trim().is_empty() {
        settings.admin_user = "admin".to_string();
        changed = true;
    }
    if settings.admin_pass_hash.trim().is_empty() || settings.admin_pass_salt.trim().is_empty() {
        let salt = crypto_gen::generate_hex(8);
        let initial_pass = std::env::var("TACHYON_INITIAL_ADMIN_PASS")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| settings.admin_user.clone());
        let hash = crypto_gen::hash_password(&initial_pass, &salt);
        settings.admin_pass_salt = salt;
        settings.admin_pass_hash = hash;
        changed = true;
    }
    changed
}

pub(crate) fn ensure_entware_default_panel_auth(settings: &mut GlobalSettings) -> bool {
    ensure_entware_default_panel_auth_for(settings, crate::platform::is_entware())
}

fn default_ui_mode() -> String {
    "simple".to_string()
}

fn default_ipv6_mode() -> String {
    "auto".to_string()
}

fn default_tun_inet4() -> String {
    "172.19.0.1/30".to_string()
}

pub fn normalize_ui_mode(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "advanced" => "advanced".to_string(),
        "simple" | "basic" | "" => "simple".to_string(),
        _ => "simple".to_string(),
    }
}

pub fn normalize_ipv6_mode(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "off" | "disabled" | "disable" | "0" | "false" | "no" | "leak_guard" | "ipv4_only"
        | "ipv4" => "off".to_string(),
        "dual_stack" | "full" | "1" | "true" | "yes" | "on" | "ipv4_ipv6" => {
            "dual_stack".to_string()
        }
        "tunnel_over_v4" | "v6_over_v4" => "tunnel_over_v4".to_string(),
        "auto" | "" => "auto".to_string(),
        _ => "auto".to_string(),
    }
}

pub fn normalize_dns_strategy(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "ipv4_only" => "ipv4_only".to_string(),
        "prefer_ipv4" | "" => "prefer_ipv4".to_string(),
        "prefer_ipv6" => "prefer_ipv6".to_string(),
        "ipv6_only" => "ipv6_only".to_string(),
        _ => "prefer_ipv4".to_string(),
    }
}

pub fn normalize_tcp_profile(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "auto" | "windows" | "macos" | "ios" | "android" | "linux" | "default" => {
            raw.trim().to_ascii_lowercase()
        }
        _ => String::new(),
    }
}

pub fn validate_luci_launcher_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(
            "LuCI launcher URL must not contain whitespace or control characters".to_string(),
        );
    }
    let Some((scheme_raw, rest)) = trimmed.split_once("://") else {
        return Err("LuCI launcher URL must start with http:// or https://".to_string());
    };
    let scheme = scheme_raw.to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https") {
        return Err("LuCI launcher URL must use http:// or https://".to_string());
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or("");
    let host = if let Some(after_open) = host_port.strip_prefix('[') {
        let Some((v6_host, tail)) = after_open.split_once(']') else {
            return Err("LuCI launcher URL has malformed IPv6 host".to_string());
        };
        if !tail.is_empty() && !tail.starts_with(':') {
            return Err("LuCI launcher URL has malformed host".to_string());
        }
        v6_host
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    if host.is_empty() || host.starts_with('.') {
        return Err("LuCI launcher URL must contain a valid host".to_string());
    }
    Ok(format!("{scheme}://{rest}"))
}

pub fn normalize_luci_launcher_url(raw: &str) -> String {
    validate_luci_launcher_url(raw).unwrap_or_default()
}

pub fn sanitize_cache_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with("/tmp/") || trimmed.starts_with("/var/run/") {
        trimmed.to_string()
    } else {
        "/tmp/tachyon-core/cache.db".to_string()
    }
}

fn default_sidebar_pos() -> String {
    "left".to_string()
}

fn default_sub_wan_port() -> u16 {
    8449
}

fn default_adaptive_checkpoint_interval_secs() -> u64 {
    1800
}

pub(crate) fn parse_expected_status_rule_line(raw: &str) -> Option<(String, Vec<u16>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (url_part, codes_part) = trimmed.rsplit_once('=')?;
    let url = url_part.trim();
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return None;
    }
    let mut codes: Vec<u16> = codes_part
        .split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter_map(|tok| tok.trim().parse::<u16>().ok())
        .filter(|&c| (100..=599).contains(&c))
        .collect();
    codes.sort_unstable();
    codes.dedup();
    if codes.is_empty() {
        return None;
    }
    Some((url.to_string(), codes))
}

pub(crate) fn parse_expected_status_by_url_list(items: &[String]) -> BTreeMap<String, Vec<u16>> {
    let mut map = BTreeMap::new();
    for item in items {
        let trimmed = item.trim();
        if trimmed.starts_with('{')
            && let Ok(obj) = serde_json::from_str::<BTreeMap<String, Vec<u16>>>(trimmed)
        {
            for (u, mut codes) in obj {
                let u_trim = u.trim();
                if !u_trim.starts_with("http://") && !u_trim.starts_with("https://") {
                    continue;
                }
                codes.retain(|&c| (100..=599).contains(&c));
                codes.sort_unstable();
                codes.dedup();
                if !codes.is_empty() {
                    map.insert(u_trim.to_string(), codes);
                }
            }
            continue;
        }
        if let Some((u, codes)) = parse_expected_status_rule_line(trimmed) {
            map.insert(u, codes);
        }
    }
    map
}

pub(crate) fn format_expected_status_by_url_uci(map: &BTreeMap<String, Vec<u16>>) -> Vec<String> {
    map.iter()
        .filter(|(_, codes)| !codes.is_empty())
        .map(|(url, codes)| {
            let joined = codes
                .iter()
                .map(u16::to_string)
                .collect::<Vec<_>>()
                .join(",");
            format!("{url}={joined}")
        })
        .collect()
}

fn deserialize_expected_status_by_url<'de, D>(
    deserializer: D,
) -> Result<BTreeMap<String, Vec<u16>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val = Value::deserialize(deserializer)?;
    let mut out = BTreeMap::new();
    match val {
        Value::Object(obj) => {
            for (k, v) in obj {
                let url = k.trim();
                if !url.starts_with("http://") && !url.starts_with("https://") {
                    continue;
                }
                let mut codes = Vec::new();
                if let Some(arr) = v.as_array() {
                    for item in arr {
                        let parsed = item
                            .as_u64()
                            .and_then(|n| u16::try_from(n).ok())
                            .or_else(|| item.as_str().and_then(|s| s.trim().parse::<u16>().ok()));
                        if let Some(c) = parsed
                            && (100..=599).contains(&c)
                        {
                            codes.push(c);
                        }
                    }
                } else if let Some(s) = v.as_str() {
                    for tok in s.split(|c: char| c == ',' || c.is_ascii_whitespace()) {
                        if let Ok(c) = tok.trim().parse::<u16>()
                            && (100..=599).contains(&c)
                        {
                            codes.push(c);
                        }
                    }
                }
                codes.sort_unstable();
                codes.dedup();
                if !codes.is_empty() {
                    out.insert(url.to_string(), codes);
                }
            }
        }
        Value::Array(arr) => {
            let lines: Vec<String> = arr
                .into_iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect();
            out = parse_expected_status_by_url_list(&lines);
        }
        Value::String(s) => {
            let lines: Vec<String> = s.lines().map(str::to_string).collect();
            out = parse_expected_status_by_url_list(&lines);
        }
        _ => {}
    }
    Ok(out)
}

fn default_accent_theme() -> String {
    "blue".to_string()
}

fn default_lang() -> String {
    "ru".to_string()
}

fn default_dashboard_preset() -> String {
    "standard".to_string()
}

/// Single QoS/DSCP or interception rule for native eBPF TC mode.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EbpfDscpRule {
    #[serde(default = "default_ebpf_proto")]
    pub protocol: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port_range: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cidr: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dscp: Option<String>,
}

fn default_ebpf_proto() -> String {
    "tcp,udp".to_string()
}

fn default_proxy_mode() -> String {
    "tproxy".to_string()
}

fn default_tun_iface() -> String {
    "tun0".to_string()
}

fn default_tun_stack() -> String {
    "mixed".to_string()
}

fn default_tun_mtu() -> u16 {
    1400
}

fn default_dns_type() -> String {
    "udp".to_string()
}

fn deserialize_bool_from_str_or_bool<'de, D>(de: D) -> Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    match serde_json::Value::deserialize(de)? {
        Value::Bool(b) => Ok(b),
        Value::Number(n) => Ok(n.as_f64().is_some_and(|v| v != 0.0)),
        Value::String(s) => {
            let norm = s.trim().to_ascii_lowercase();
            Ok(!matches!(
                norm.as_str(),
                "none" | "0" | "false" | "off" | "disabled" | "no"
            ))
        }
        Value::Null => Ok(true),
        _ => Ok(true),
    }
}

fn deserialize_opt_bool_from_str_or_bool<'de, D>(de: D) -> Result<Option<bool>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    match serde_json::Value::deserialize(de)? {
        Value::Null => Ok(None),
        Value::Bool(b) => Ok(Some(b)),
        Value::Number(n) => Ok(Some(n.as_f64().is_some_and(|v| v != 0.0))),
        Value::String(s) => {
            let norm = s.trim().to_ascii_lowercase();
            if norm.is_empty() || norm == "auto" {
                Ok(None)
            } else {
                Ok(Some(!matches!(
                    norm.as_str(),
                    "none" | "0" | "false" | "off" | "disabled" | "no"
                )))
            }
        }
        _ => Ok(None),
    }
}

fn deserialize_u32_from_str_or_num<'de, D>(de: D) -> Result<u32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    match serde_json::Value::deserialize(de)? {
        Value::Number(n) => Ok(n.as_u64().and_then(|v| u32::try_from(v).ok()).unwrap_or(0)),
        Value::String(s) => Ok(s.trim().parse::<u32>().unwrap_or(0)),
        _ => Ok(0),
    }
}

fn parse_detect_server_country_uci(raw: Option<&str>) -> (bool, String) {
    let Some(val) = raw else {
        return (true, String::new());
    };
    let norm = val.trim().to_ascii_lowercase();
    match norm.as_str() {
        "none" | "0" | "false" | "off" | "disabled" | "no" => (false, String::new()),
        "flag_emoji" | "country_is" => (true, norm),
        "" | "1" | "true" | "on" | "yes" => (true, String::new()),
        _ => (true, String::new()),
    }
}

fn format_detect_server_country_uci(enabled: bool, mode: &str) -> &str {
    if !enabled {
        "none"
    } else {
        let trimmed = mode.trim();
        if trimmed.is_empty() { "1" } else { trimmed }
    }
}

fn default_dns_strategy() -> String {
    "prefer_ipv4".to_string()
}

fn default_entware_dns_mode() -> String {
    "redirect".to_string()
}

fn default_entware_dns_port() -> u16 {
    1053
}

fn default_stream_port() -> u16 {
    8090
}

fn default_dns_ttl() -> u32 {
    60
}

fn default_latency_url() -> String {
    "https://www.gstatic.com/generate_204".to_string()
}

fn default_balancer_tolerance() -> u32 {
    50
}

fn default_log_level() -> String {
    "warn".to_string()
}

/// Normalize log levels for `tachyon-core` (`trace`, `debug`, `info`, `warn`, `error`, `fatal`).
/// Legacy configs (e.g. `panic` or `off` from 1.x / sing-box) are mapped safely so `tachyon-core check` never rejects them.
pub fn normalize_core_log_level(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "trace" => "trace",
        "debug" => "debug",
        "info" => "info",
        "warn" | "warning" => "warn",
        "error" | "err" => "error",
        "fatal" | "panic" => "fatal",
        _ => "warn",
    }
}

fn default_sub_format() -> String {
    "base64".to_string()
}

fn default_sub_mode() -> String {
    "all".to_string()
}

fn default_sub_scheme() -> String {
    "https".to_string()
}

fn default_sub_title() -> String {
    "Tachyon Router".to_string()
}

fn default_tab_name() -> String {
    "dashboard".to_string()
}

fn default_routing_strategy() -> String {
    "split".to_string()
}

#[cfg(feature = "tg-bot")]
fn default_quiet_start() -> String {
    "23:00".to_string()
}

#[cfg(feature = "tg-bot")]
fn default_quiet_end() -> String {
    "07:00".to_string()
}

fn default_tunnel_section_name() -> String {
    "Main".to_string()
}

fn default_tun_udp_timeout() -> String {
    "5m".to_string()
}

fn default_tcp_profile() -> String {
    "default".to_string()
}

fn default_threshold_3() -> u32 {
    3
}

fn default_threshold_2() -> u32 {
    2
}

fn default_threshold_5() -> u32 {
    5
}

fn default_interval_60() -> u32 {
    60
}

fn default_interval_180() -> u32 {
    180
}

fn deserialize_string_or_number<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = serde_json::Value::deserialize(deserializer)?;
    match v {
        serde_json::Value::Null => Ok(String::new()),
        serde_json::Value::String(s) => Ok(s),
        serde_json::Value::Number(n) => Ok(n.to_string()),
        serde_json::Value::Bool(b) => Ok(if b { "1" } else { "0" }.to_string()),
        _ => Ok(String::new()),
    }
}

fn deserialize_opt_non_empty_string<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = serde_json::Value::deserialize(deserializer)?;
    match v {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::String(s) => {
            let trimmed = s.trim();
            Ok((!trimmed.is_empty()).then(|| trimmed.to_string()))
        }
        serde_json::Value::Number(n) => Ok(Some(n.to_string())),
        _ => Err(serde::de::Error::custom("expected string or null")),
    }
}

fn deserialize_opt_u16_from_str_or_num<'de, D>(deserializer: D) -> Result<Option<u16>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = serde_json::Value::deserialize(deserializer)?;
    match v {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::Number(n) => n
            .as_u64()
            .and_then(|val| u16::try_from(val).ok())
            .map(Some)
            .ok_or_else(|| serde::de::Error::custom("invalid u16")),
        serde_json::Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                trimmed
                    .parse::<u16>()
                    .map(Some)
                    .map_err(serde::de::Error::custom)
            }
        }
        _ => Err(serde::de::Error::custom("expected u16, string, or null")),
    }
}

fn deserialize_string_or_string_list<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = serde_json::Value::deserialize(deserializer)?;
    match v {
        serde_json::Value::Null => Ok(String::new()),
        serde_json::Value::String(s) => Ok(s),
        serde_json::Value::Array(arr) => {
            let parts: Vec<String> = arr
                .into_iter()
                .filter_map(|item| item.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
                .collect();
            Ok(parts.join(", "))
        }
        _ => Ok(String::new()),
    }
}

fn default_retention_24() -> u32 {
    24
}

fn default_dns_check_interval() -> String {
    "30s".to_string()
}

fn default_dns_rec_interval() -> String {
    "60s".to_string()
}

fn default_dns_check_timeout() -> String {
    "5s".to_string()
}

fn default_fakeip_v4() -> String {
    "198.18.0.0/15".to_string()
}

pub const DEFAULT_FAKEIP_EXCLUDE_DOMAINS: &[&str] = &[
    "dns.msftncsi.com",
    "www.msftncsi.com",
    "www.msftconnecttest.com",
    "ipv6.msftconnecttest.com",
    "ipv6.msftncsi.com",
    "network-test.debian.org",
    "nmcheck.gnome.org",
    "detectportal.firefox.com",
    "captive.apple.com",
    "connectivitycheck.gstatic.com",
    "connectivitycheck.android.com",
    "clients3.google.com",
    "resolver1.opendns.com",
];

fn default_fakeip_exclude() -> Vec<String> {
    DEFAULT_FAKEIP_EXCLUDE_DOMAINS
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

pub const DEFAULT_FAKEIP_V6: &str = "2001:2::/48";
pub const LEGACY_FAKEIP_V6: &str = "fc00::/18";

fn default_fakeip_v6() -> String {
    DEFAULT_FAKEIP_V6.to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectiveIpv6State {
    Disabled,
    LeakGuard,
    TunnelOverV4,
    Full,
}

impl EffectiveIpv6State {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::LeakGuard => "leak_guard",
            Self::TunnelOverV4 => "tunnel_over_v4",
            Self::Full => "full",
        }
    }

    pub fn is_active(self) -> bool {
        matches!(self, Self::TunnelOverV4 | Self::Full)
    }

    pub fn is_leak_guard(self) -> bool {
        matches!(self, Self::LeakGuard)
    }

    pub fn is_tunnel_over_v4(self) -> bool {
        matches!(self, Self::TunnelOverV4)
    }
}

pub fn parse_ipv6_cidr(raw: &str) -> Option<(u128, u8)> {
    let s = raw.trim();
    let (ip_str, prefix_len) = match s.split_once('/') {
        Some((ip, plen)) => (ip.trim(), plen.trim().parse::<u8>().ok()?),
        None => (s, 128u8),
    };
    if prefix_len > 128 {
        return None;
    }
    let ip: std::net::Ipv6Addr = ip_str.parse().ok()?;
    let mask = if prefix_len == 0 {
        0u128
    } else {
        !0u128 << (128 - prefix_len as u32)
    };
    Some((u128::from(ip) & mask, prefix_len))
}

pub fn cidr_v6_overlaps(a: &str, b: &str) -> bool {
    let Some((net_a, len_a)) = parse_ipv6_cidr(a) else {
        return false;
    };
    let Some((net_b, len_b)) = parse_ipv6_cidr(b) else {
        return false;
    };
    let min_len = len_a.min(len_b);
    if min_len == 0 {
        return true;
    }
    let mask = !0u128 << (128 - min_len as u32);
    (net_a & mask) == (net_b & mask)
}

/// Parse an IPv4 CIDR string (`a.b.c.d/prefix` or bare `a.b.c.d` -> `/32`)
/// into `(masked_network_u32, prefix_len)`.
pub fn parse_ipv4_cidr(raw: &str) -> Option<(u32, u8)> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let (ip_str, prefix_len) = match s.split_once('/') {
        Some((ip, plen)) => {
            let plen_trim = plen.trim();
            if plen_trim.is_empty() || !plen_trim.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            (ip.trim(), plen_trim.parse::<u8>().ok()?)
        }
        None => (s, 32u8),
    };
    if prefix_len > 32 {
        return None;
    }
    let ip: std::net::Ipv4Addr = ip_str.parse().ok()?;
    let mask = if prefix_len == 0 {
        0u32
    } else {
        !0u32 << (32 - prefix_len as u32)
    };
    Some((u32::from(ip) & mask, prefix_len))
}

/// Return true if two valid IPv4 CIDRs overlap.
pub fn cidr_v4_overlaps(a: &str, b: &str) -> bool {
    let Some((net_a, len_a)) = parse_ipv4_cidr(a) else {
        return false;
    };
    let Some((net_b, len_b)) = parse_ipv4_cidr(b) else {
        return false;
    };
    let min_len = len_a.min(len_b);
    if min_len == 0 {
        return true;
    }
    let mask = !0u32 << (32 - min_len as u32);
    (net_a & mask) == (net_b & mask)
}

/// Return true if two CIDRs of the same address family overlap.
pub fn cidrs_overlap(a: &str, b: &str) -> bool {
    cidr_v4_overlaps(a, b) || cidr_v6_overlaps(a, b)
}

/// Canonicalize an IPv4 or IPv6 CIDR by zeroing host bits.
pub fn mask_cidr(raw: &str) -> Option<String> {
    if let Some((net, len)) = parse_ipv4_cidr(raw) {
        return Some(format!("{}/{}", std::net::Ipv4Addr::from(net), len));
    }
    if let Some((net, len)) = parse_ipv6_cidr(raw) {
        return Some(format!("{}/{}", std::net::Ipv6Addr::from(net), len));
    }
    None
}

/// Return true if `raw` is a valid IPv4 address, IPv6 address, or IPv6 link-local
/// address with a `%zone` interface suffix.
pub fn valid_ip_with_zone(raw: &str) -> bool {
    let s = raw.trim();
    if s.is_empty() || s.contains('/') {
        return false;
    }
    if let Some((addr, zone)) = s.split_once('%') {
        if addr.is_empty() || zone.is_empty() || zone.len() > 32 || zone.contains('%') {
            return false;
        }
        if !zone
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-'))
        {
            return false;
        }
        return addr.parse::<std::net::Ipv6Addr>().is_ok();
    }
    s.parse::<std::net::IpAddr>().is_ok()
}

/// Return true if `ip_str` belongs to `cidr_str` (same family).
pub fn ip_in_cidr(ip_str: &str, cidr_str: &str) -> bool {
    let ip_clean = ip_str.trim();
    if ip_clean.is_empty() || ip_clean.contains('/') {
        return false;
    }
    if ip_clean.contains('%') && !valid_ip_with_zone(ip_clean) {
        return false;
    }
    let ip_no_zone = ip_clean.split_once('%').map_or(ip_clean, |(a, _)| a);
    let Ok(ip) = ip_no_zone.parse::<std::net::IpAddr>() else {
        return false;
    };
    match ip {
        std::net::IpAddr::V4(v4) => {
            let Some((net, len)) = parse_ipv4_cidr(cidr_str) else {
                return false;
            };
            let mask = if len == 0 {
                0u32
            } else {
                !0u32 << (32 - len as u32)
            };
            (u32::from(v4) & mask) == net
        }
        std::net::IpAddr::V6(v6) => {
            let Some((net, len)) = parse_ipv6_cidr(cidr_str) else {
                return false;
            };
            let mask = if len == 0 {
                0u128
            } else {
                !0u128 << (128 - len as u32)
            };
            (u128::from(v6) & mask) == net
        }
    }
}

pub fn runtime_state_dir() -> std::path::PathBuf {
    #[cfg(all(target_os = "linux", not(test)))]
    {
        let primary = crate::platform::paths().runtime_tmpfs_dir.clone();
        if primary.is_dir() || std::fs::create_dir_all(&primary).is_ok() {
            return primary;
        }
        let tmp_dir = std::path::Path::new("/tmp/tachyon-rs");
        if tmp_dir.is_dir() || std::fs::create_dir_all(tmp_dir).is_ok() {
            return tmp_dir.to_path_buf();
        }
    }
    let fallback = std::env::temp_dir().join("tachyon-rs");
    let _ = std::fs::create_dir_all(&fallback);
    fallback
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RuntimeIpv6Cache {
    pub wan6_available: bool,
    pub wan_ipv6: Vec<String>,
    pub lan_ipv6: Vec<String>,
    pub wan6_prefixes: Vec<String>,
    pub updated_at: i64,
}

#[cfg(all(target_os = "linux", not(test)))]
fn is_non_tunnel_ifname(ifname: &str) -> bool {
    let lower = ifname.to_ascii_lowercase();
    lower != "lo"
        && !lower.starts_with("tun")
        && !lower.starts_with("tap")
        && !lower.starts_with("tailscale")
        && !lower.starts_with("fptn")
        && !lower.starts_with("wg")
        && !lower.starts_with("awg")
        && !lower.starts_with("utun")
}

#[cfg(all(target_os = "linux", not(test)))]
fn parse_proc_if_inet6_line(line: &str) -> Option<(std::net::Ipv6Addr, u8, u8, String)> {
    let parts: Vec<&str> = line.split_whitespace().collect();
    if parts.len() < 6 || parts[0].len() != 32 {
        return None;
    }
    let raw = u128::from_str_radix(parts[0], 16).ok()?;
    let plen = u8::from_str_radix(parts[2], 16).ok()?;
    let scope = u8::from_str_radix(parts[3], 16).ok()?;
    let ifname = parts[5].to_string();
    Some((std::net::Ipv6Addr::from(raw), plen.min(128), scope, ifname))
}

#[cfg(all(target_os = "linux", not(test)))]
fn is_global_routable_v6(ip: &std::net::Ipv6Addr) -> bool {
    let segs = ip.segments();
    // 2000::/3 global unicast, excluding 2001:db8::/32 docs and 2001:20::/28 ORCHIDv2
    let is_global_unicast = (segs[0] & 0xe000) == 0x2000;
    let is_doc = segs[0] == 0x2001 && segs[1] == 0x0db8;
    let is_orchid = segs[0] == 0x2001 && (segs[1] & 0xfff0) == 0x0020;
    is_global_unicast && !is_doc && !is_orchid
}

pub fn probe_wan6_runtime_state() -> RuntimeIpv6Cache {
    #[cfg_attr(not(all(target_os = "linux", not(test))), allow(unused_mut))]
    let mut cache = RuntimeIpv6Cache {
        updated_at: unix_now_secs(),
        ..Default::default()
    };
    #[cfg(all(target_os = "linux", not(test)))]
    {
        let mut wan_addrs = Vec::new();
        let mut lan_addrs = Vec::new();
        let mut prefixes = Vec::new();
        if let Ok(raw_if6) = std::fs::read_to_string("/proc/net/if_inet6") {
            for line in raw_if6.lines() {
                let Some((ip, plen, scope, ifname)) = parse_proc_if_inet6_line(line) else {
                    continue;
                };
                if scope != 0 || !is_non_tunnel_ifname(&ifname) || !is_global_routable_v6(&ip) {
                    continue;
                }
                let lower_if = ifname.to_ascii_lowercase();
                let is_lan = lower_if == "br-lan"
                    || lower_if == "br0"
                    || lower_if.starts_with("br-")
                    || lower_if.starts_with("lan");
                if is_lan {
                    if !lan_addrs.contains(&ip.to_string()) {
                        lan_addrs.push(ip.to_string());
                    }
                    if plen <= 64 {
                        let mask = if plen == 0 {
                            0u128
                        } else {
                            !0u128 << (128 - plen as u32)
                        };
                        let net = std::net::Ipv6Addr::from(u128::from(ip) & mask);
                        let pfx = format!("{net}/{plen}");
                        if !prefixes.contains(&pfx) {
                            prefixes.push(pfx);
                        }
                    }
                } else {
                    let s = ip.to_string();
                    if !wan_addrs.contains(&s) {
                        wan_addrs.push(s);
                    }
                }
            }
        }
        let mut has_default_v6_route = false;
        if let Ok(raw_rt6) = std::fs::read_to_string("/proc/net/ipv6_route") {
            for line in raw_rt6.lines() {
                let cols: Vec<&str> = line.split_whitespace().collect();
                if cols.len() >= 10
                    && cols[0] == "00000000000000000000000000000000"
                    && cols[1] == "00"
                    && is_non_tunnel_ifname(cols[9])
                {
                    has_default_v6_route = true;
                    break;
                }
            }
        }
        cache.wan6_available =
            !wan_addrs.is_empty() || !lan_addrs.is_empty() || has_default_v6_route;
        cache.wan_ipv6 = wan_addrs;
        cache.lan_ipv6 = lan_addrs;
        cache.wan6_prefixes = prefixes;
        persist_wan6_runtime_cache(&runtime_state_dir().join("ipv6-state.json"), &mut cache);
    }
    cache
}

/// Write the IPv6 probe result only when the observed addresses changed. The
/// watchdog calls this every 15 s; a fresh `updated_at` must not turn an
/// otherwise identical snapshot into a write.
#[cfg(any(test, all(target_os = "linux", not(test))))]
fn persist_wan6_runtime_cache(path: &std::path::Path, cache: &mut RuntimeIpv6Cache) {
    if let Ok(raw) = std::fs::read_to_string(path)
        && let Ok(prev) = serde_json::from_str::<RuntimeIpv6Cache>(&raw)
        && prev.wan6_available == cache.wan6_available
        && prev.wan_ipv6 == cache.wan_ipv6
        && prev.lan_ipv6 == cache.lan_ipv6
        && prev.wan6_prefixes == cache.wan6_prefixes
    {
        cache.updated_at = prev.updated_at;
    }
    let _ = crate::crypto_gen::write_json_if_changed(path, cache);
}

pub fn load_cached_wan6_runtime_state() -> RuntimeIpv6Cache {
    let path = runtime_state_dir().join("ipv6-state.json");
    if let Ok(raw) = std::fs::read_to_string(&path)
        && let Ok(parsed) = serde_json::from_str::<RuntimeIpv6Cache>(&raw)
    {
        return parsed;
    }
    RuntimeIpv6Cache::default()
}

pub fn detect_wan6_runtime_available() -> bool {
    #[cfg(test)]
    {
        false
    }
    #[cfg(not(test))]
    {
        probe_wan6_runtime_state().wan6_available
    }
}

pub fn resolve_effective_ipv6_state(
    settings: &GlobalSettings,
    wan6_available: bool,
) -> EffectiveIpv6State {
    match normalize_ipv6_mode(&settings.ipv6_mode).as_str() {
        "off" => {
            if settings.ipv6_leak_guard {
                EffectiveIpv6State::LeakGuard
            } else {
                EffectiveIpv6State::Disabled
            }
        }
        "dual_stack" => EffectiveIpv6State::Full,
        "tunnel_over_v4" => EffectiveIpv6State::TunnelOverV4,
        _ => {
            // In "auto" mode: active when upstream WAN6 exists, or when legacy callers/tests
            // explicitly set `settings.enable_ipv6 = true`.
            if wan6_available || settings.enable_ipv6 {
                EffectiveIpv6State::Full
            } else if settings.ipv6_leak_guard {
                EffectiveIpv6State::LeakGuard
            } else {
                EffectiveIpv6State::Disabled
            }
        }
    }
}

pub fn effective_dns_strategy(settings: &GlobalSettings, ipv6_state: EffectiveIpv6State) -> String {
    if !ipv6_state.is_active() {
        "ipv4_only".to_string()
    } else {
        normalize_dns_strategy(&settings.dns_strategy)
    }
}

pub fn effective_tun_inet4(settings: &GlobalSettings) -> String {
    let t = settings.tun_inet4.trim();
    if t.is_empty() {
        "172.19.0.1/30".to_string()
    } else {
        t.to_string()
    }
}

pub fn effective_tun_inet6(
    settings: &GlobalSettings,
    ipv6_state: EffectiveIpv6State,
) -> Option<String> {
    if !ipv6_state.is_active() {
        return None;
    }
    let fakeip_v6 = if settings.fakeip_inet6_range.trim().is_empty() {
        DEFAULT_FAKEIP_V6
    } else {
        settings.fakeip_inet6_range.trim()
    };
    let configured = settings.tun_inet6.trim();
    if !configured.is_empty() && !cidr_v6_overlaps(configured, fakeip_v6) {
        return Some(configured.to_string());
    }
    let fallback = "fdfe:dcba:9876::1/126";
    if !cidr_v6_overlaps(fallback, fakeip_v6) {
        Some(fallback.to_string())
    } else {
        Some("fd99:7ac4:9001::1/126".to_string())
    }
}

fn default_sub_engine() -> String {
    "core".to_string()
}

fn default_update_channel() -> String {
    "auto".to_string()
}

fn default_comp_check_int() -> String {
    "12h".to_string()
}

fn default_auto_upd_mode() -> String {
    "immediate".to_string()
}

pub fn normalize_component_auto_update_mode(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "schedule" | "scheduled" => "schedule".to_string(),
        _ => "immediate".to_string(),
    }
}

fn default_auto_upd_time() -> String {
    "04:00".to_string()
}

fn default_latency_mode() -> String {
    "standard".to_string()
}

fn default_engine_variant() -> String {
    "tachyon-core".to_string()
}

fn default_qos_engine() -> String {
    "auto".to_string()
}

fn default_off_str() -> String {
    "off".to_string()
}

fn default_self_heal_mode() -> String {
    "safe_auto".to_string()
}

pub fn normalize_self_heal_mode(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "observe" | "off" | "diagnostic" => "observe",
        "full_auto" | "full" | "aggressive" => "full_auto",
        _ => "safe_auto",
    }
}

fn default_auto_str() -> String {
    "auto".to_string()
}

pub fn normalize_auto_mode(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => "1".to_string(),
        "0" | "false" | "no" | "off" => "0".to_string(),
        _ => "auto".to_string(),
    }
}

/// Enabled sections whose traffic is captured/proxied and set `fail_policy = "block"`.
/// Actions that never proxy (`bypass`, `block`, `dns`, `hosts`) never trigger router-wide Fail-Closed.
pub fn is_fail_closed_section(sec: &RoutingSection) -> bool {
    if !sec.enabled {
        return false;
    }
    let act = sec.action.trim().to_ascii_lowercase();
    if matches!(act.as_str(), "bypass" | "block" | "dns" | "hosts") {
        return false;
    }
    sec.fail_policy.trim().eq_ignore_ascii_case("block")
}

pub fn has_fail_closed_section(store: &RouterStoreData) -> bool {
    store.sections.iter().any(is_fail_closed_section)
}

fn effective_auto_flag(flag: bool, mode: &str, fail_closed: bool) -> bool {
    if flag {
        return true;
    }
    match mode.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => true,
        "0" | "false" | "no" | "off" => false,
        _ => fail_closed,
    }
}

pub fn effective_dns_intercept_all(store: &RouterStoreData) -> bool {
    effective_auto_flag(
        store.settings.dns_intercept_all,
        &store.settings.dns_intercept_all_mode,
        has_fail_closed_section(store),
    )
}

pub fn effective_webrtc_leak_protect(store: &RouterStoreData) -> bool {
    effective_auto_flag(
        store.settings.webrtc_leak_protect,
        &store.settings.webrtc_leak_protect_mode,
        has_fail_closed_section(store),
    )
}

fn default_snapshot_max() -> u32 {
    10
}

fn default_session_ttl() -> u32 {
    86_400
}

fn default_ai_temp() -> f32 {
    0.3
}

fn default_ai_max_tokens() -> u32 {
    2048
}

fn default_ai_doctor_timeout() -> u64 {
    30
}

fn default_dns_fastest_ip_timeout_ms() -> u64 {
    200
}

fn default_desync_addr_fail_threshold() -> u32 {
    3
}

fn default_desync_addr_quarantine_secs() -> u64 {
    600
}

fn default_safe_update_confirm_mins() -> u16 {
    10
}

fn default_clash_mode() -> String {
    "rule".to_string()
}

fn default_routing_profile_mode() -> String {
    "auto".to_string()
}

fn default_routing_profile_priority() -> i32 {
    100
}

fn default_kick_connections() -> String {
    "affected".to_string()
}

fn default_trigger_mode() -> String {
    "manual".to_string()
}

fn default_override_behavior() -> String {
    "inherit".to_string()
}

pub fn normalize_profile_slug(raw: &str) -> Option<String> {
    let clean: String = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = clean.trim_matches(['-', '_']);
    if trimmed.is_empty() {
        return None;
    }
    let clipped: String = trimmed.chars().take(32).collect();
    Some(clipped)
}

fn default_probe_interval_secs() -> u32 {
    30
}

fn default_probe_timeout_ms() -> u32 {
    3000
}

fn default_probe_threshold() -> u32 {
    3
}

pub fn default_whitelist_baseline_targets() -> Vec<String> {
    vec![
        "77.88.8.8:443".to_string(),
        "vk.com:443".to_string(),
        "yandex.ru:443".to_string(),
    ]
}

pub fn default_whitelist_restricted_targets() -> Vec<String> {
    vec![
        "1.1.1.1:443".to_string(),
        "8.8.8.8:443".to_string(),
        "9.9.9.9:443".to_string(),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RoutingProfile {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_trigger_mode")]
    pub trigger_mode: String,
    #[serde(default)]
    pub trigger_ifaces: Vec<String>,
    #[serde(default)]
    pub routing_strategy_override: String,
    #[serde(default)]
    pub default_tunnel_section: String,
    #[serde(default = "default_kick_connections")]
    pub kick_connections: String,
    #[serde(default = "default_routing_profile_priority")]
    pub priority: i32,
    #[serde(default)]
    pub probe_baseline_targets: Vec<String>,
    #[serde(default)]
    pub probe_restricted_targets: Vec<String>,
    #[serde(default = "default_probe_interval_secs")]
    pub probe_interval_secs: u32,
    #[serde(default = "default_probe_timeout_ms")]
    pub probe_timeout_ms: u32,
    #[serde(default = "default_probe_threshold")]
    pub probe_activate_count: u32,
    #[serde(default = "default_probe_threshold")]
    pub probe_recover_count: u32,
    #[serde(default = "default_true")]
    pub probe_check_tunnel: bool,
}

impl Default for RoutingProfile {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            enabled: true,
            trigger_mode: default_trigger_mode(),
            trigger_ifaces: Vec::new(),
            routing_strategy_override: String::new(),
            default_tunnel_section: String::new(),
            kick_connections: default_kick_connections(),
            priority: default_routing_profile_priority(),
            probe_baseline_targets: Vec::new(),
            probe_restricted_targets: Vec::new(),
            probe_interval_secs: default_probe_interval_secs(),
            probe_timeout_ms: default_probe_timeout_ms(),
            probe_activate_count: default_probe_threshold(),
            probe_recover_count: default_probe_threshold(),
            probe_check_tunnel: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SectionModeOverride {
    #[serde(default)]
    pub mode: String,
    #[serde(default = "default_override_behavior")]
    pub behavior: String,
    #[serde(default)]
    pub target_section_id: String,
    #[serde(default)]
    pub target_outbound: String,
    #[serde(default)]
    pub replace_conditions: bool,
    #[serde(default)]
    pub domains: Vec<String>,
    #[serde(default)]
    pub condition_refs: Vec<String>,
}

impl Default for SectionModeOverride {
    fn default() -> Self {
        Self {
            mode: String::new(),
            behavior: default_override_behavior(),
            target_section_id: String::new(),
            target_outbound: String::new(),
            replace_conditions: false,
            domains: Vec::new(),
            condition_refs: Vec::new(),
        }
    }
}

pub fn normalize_routing_profiles(items: Vec<RoutingProfile>) -> Vec<RoutingProfile> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for mut item in items {
        let Some(slug) =
            normalize_profile_slug(&item.id).or_else(|| normalize_profile_slug(&item.name))
        else {
            continue;
        };
        if slug == "rule" || !seen.insert(slug.clone()) {
            continue;
        }
        item.id = slug.clone();
        if item.name.trim().is_empty() {
            item.name = slug;
        } else {
            item.name = item.name.trim().to_string();
        }
        item.trigger_mode = match item.trigger_mode.trim().to_ascii_lowercase().as_str() {
            "wan_backup" | "backup" => "wan_backup".to_string(),
            "wan_primary" | "primary" => "wan_primary".to_string(),
            "wan_iface" | "iface" | "mwan3" => "wan_iface".to_string(),
            "whitelist_probe" | "whitelist" | "probe" => "whitelist_probe".to_string(),
            _ => "manual".to_string(),
        };
        let clean_target_list = |items: Vec<String>| -> Vec<String> {
            let mut res = Vec::new();
            for raw in items {
                let t = raw.trim();
                if !t.is_empty() && !res.iter().any(|x: &String| x.eq_ignore_ascii_case(t)) {
                    res.push(t.to_string());
                }
            }
            res
        };
        item.probe_baseline_targets = clean_target_list(item.probe_baseline_targets);
        item.probe_restricted_targets = clean_target_list(item.probe_restricted_targets);
        if item.trigger_mode == "whitelist_probe" {
            if item.probe_baseline_targets.is_empty() {
                item.probe_baseline_targets = default_whitelist_baseline_targets();
            }
            if item.probe_restricted_targets.is_empty() {
                item.probe_restricted_targets = default_whitelist_restricted_targets();
            }
        }
        item.probe_interval_secs = if item.probe_interval_secs == 0 {
            default_probe_interval_secs()
        } else {
            item.probe_interval_secs.clamp(10, 600)
        };
        item.probe_timeout_ms = if item.probe_timeout_ms == 0 {
            default_probe_timeout_ms()
        } else {
            item.probe_timeout_ms.clamp(500, 15_000)
        };
        item.probe_activate_count = if item.probe_activate_count == 0 {
            default_probe_threshold()
        } else {
            item.probe_activate_count.clamp(1, 20)
        };
        item.probe_recover_count = if item.probe_recover_count == 0 {
            default_probe_threshold()
        } else {
            item.probe_recover_count.clamp(1, 20)
        };
        let mut clean_ifaces = Vec::new();
        for iface in item.trigger_ifaces {
            let trimmed = iface.trim();
            if !trimmed.is_empty()
                && !clean_ifaces
                    .iter()
                    .any(|x: &String| x.eq_ignore_ascii_case(trimmed))
            {
                clean_ifaces.push(trimmed.to_string());
            }
        }
        item.trigger_ifaces = clean_ifaces;
        item.routing_strategy_override = match item
            .routing_strategy_override
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "split" => "split".to_string(),
            "full_tunnel" => "full_tunnel".to_string(),
            _ => String::new(),
        };
        item.default_tunnel_section = item.default_tunnel_section.trim().to_string();
        item.kick_connections = match item.kick_connections.trim().to_ascii_lowercase().as_str() {
            "all" => "all".to_string(),
            "none" | "off" => "none".to_string(),
            _ => "affected".to_string(),
        };
        out.push(item);
    }
    out
}

fn default_stun_target_mode() -> String {
    "cidr".to_string()
}

fn default_stun_ports() -> Vec<u16> {
    vec![3478]
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WebrtcStunException {
    #[serde(default)]
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub source: String,
    #[serde(default = "default_stun_target_mode")]
    pub target_mode: String,
    #[serde(default)]
    pub target_cidrs: Vec<String>,
    #[serde(default = "default_stun_ports")]
    pub udp_ports: Vec<u16>,
}

impl Default for WebrtcStunException {
    fn default() -> Self {
        Self {
            id: String::new(),
            enabled: true,
            label: String::new(),
            source: String::new(),
            target_mode: default_stun_target_mode(),
            target_cidrs: Vec::new(),
            udp_ports: default_stun_ports(),
        }
    }
}

pub fn sanitize_stun_exception_id(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(48)
        .collect()
}

fn is_valid_mac_addr(s: &str) -> bool {
    let parts: Vec<&str> = s.split(':').collect();
    parts.len() == 6
        && parts
            .iter()
            .all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn is_valid_ip_or_scoped_cidr(raw: &str, allow_source: bool) -> bool {
    let s = raw.trim();
    if s.is_empty() {
        return false;
    }
    if let Ok(_ip) = s.parse::<std::net::IpAddr>() {
        return true;
    }
    if let Some((ip_part, pfx_part)) = s.split_once('/') {
        let Ok(pfx) = pfx_part.parse::<u8>() else {
            return false;
        };
        if let Ok(_v4) = ip_part.parse::<std::net::Ipv4Addr>() {
            return (8..=32).contains(&pfx);
        }
        if let Ok(_v6) = ip_part.parse::<std::net::Ipv6Addr>() {
            return (32..=128).contains(&pfx);
        }
        return false;
    }
    allow_source && is_valid_mac_addr(s)
}

pub fn validate_webrtc_stun_exception(exc: &WebrtcStunException) -> Result<(), String> {
    let src = exc.source.trim();
    if src.is_empty() {
        return Err("source is required".to_string());
    }
    if matches!(src, "0.0.0.0/0" | "::/0") {
        return Err("wildcard source (0.0.0.0/0 or ::/0) is not allowed".to_string());
    }
    if !is_valid_ip_or_scoped_cidr(src, true) {
        return Err(format!(
            "invalid source '{src}': expected IPv4/IPv6, CIDR (/8+ v4 or /32+ v6), or MAC address"
        ));
    }
    let mode = exc.target_mode.trim().to_ascii_lowercase();
    match mode.as_str() {
        "cidr" => {
            if exc.target_cidrs.is_empty() {
                return Err("target_cidrs must not be empty when target_mode is 'cidr'".to_string());
            }
            for c in &exc.target_cidrs {
                let t = c.trim();
                if matches!(t, "0.0.0.0/0" | "::/0") {
                    return Err(
                        "wildcard target CIDR (0.0.0.0/0 or ::/0) is not allowed".to_string()
                    );
                }
                if !is_valid_ip_or_scoped_cidr(t, false) {
                    return Err(format!(
                        "invalid target CIDR '{t}': expected IPv4/IPv6 or CIDR (/8+ v4 or /32+ v6)"
                    ));
                }
            }
        }
        "tailscale_derp" => {}
        other => {
            return Err(format!(
                "invalid target_mode '{other}': expected 'cidr' or 'tailscale_derp'"
            ));
        }
    }
    if exc.udp_ports.is_empty() {
        return Err("udp_ports must not be empty".to_string());
    }
    if exc.udp_ports.contains(&0) {
        return Err("udp_ports must be in 1..=65535".to_string());
    }
    Ok(())
}

pub fn normalize_webrtc_stun_exceptions(
    items: Vec<WebrtcStunException>,
) -> Vec<WebrtcStunException> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (idx, mut item) in items.into_iter().enumerate() {
        let mut id = sanitize_stun_exception_id(&item.id);
        if id.is_empty() {
            id = format!("exc_{}", idx + 1);
        }
        let base_id = id.clone();
        let mut suffix = 2usize;
        while !seen.insert(id.clone()) {
            id = format!("{base_id}_{suffix}");
            suffix += 1;
        }
        item.id = id;
        item.label = item.label.trim().to_string();
        item.source = item.source.trim().to_ascii_lowercase();
        item.target_mode = match item.target_mode.trim().to_ascii_lowercase().as_str() {
            "tailscale_derp" => "tailscale_derp".to_string(),
            _ => "cidr".to_string(),
        };
        item.target_cidrs = item
            .target_cidrs
            .into_iter()
            .map(|c| c.trim().to_string())
            .filter(|c| !c.is_empty())
            .collect();
        if item.udp_ports.is_empty() {
            item.udp_ports = default_stun_ports();
        } else {
            item.udp_ports.retain(|p| *p > 0);
            item.udp_ports.sort_unstable();
            item.udp_ports.dedup();
            if item.udp_ports.is_empty() {
                item.udp_ports = default_stun_ports();
            }
        }
        out.push(item);
    }
    out
}

pub fn parse_webrtc_stun_exceptions_json(raw: &str) -> Option<Vec<WebrtcStunException>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Some(Vec::new());
    }
    serde_json::from_str::<Vec<WebrtcStunException>>(trimmed)
        .ok()
        .map(normalize_webrtc_stun_exceptions)
}

pub fn parse_routing_profiles_json(raw: &str) -> Option<Vec<RoutingProfile>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Some(Vec::new());
    }
    serde_json::from_str::<Vec<RoutingProfile>>(trimmed)
        .ok()
        .map(normalize_routing_profiles)
}

pub fn normalize_section_mode_overrides(
    items: Vec<SectionModeOverride>,
) -> Vec<SectionModeOverride> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for mut ov in items {
        let Some(mode) = normalize_profile_slug(&ov.mode) else {
            continue;
        };
        if !seen.insert(mode.clone()) {
            continue;
        }
        ov.mode = mode;
        ov.behavior = match ov.behavior.trim().to_ascii_lowercase().as_str() {
            "disable" | "off" => "disable".to_string(),
            "direct" => "direct".to_string(),
            "block" | "reject" => "block".to_string(),
            "section" => "section".to_string(),
            "outbound" => "outbound".to_string(),
            _ => "inherit".to_string(),
        };
        ov.target_section_id = ov.target_section_id.trim().to_string();
        ov.target_outbound = ov.target_outbound.trim().to_string();
        ov.domains = ov
            .domains
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        ov.condition_refs = ov
            .condition_refs
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let trivial = ov.behavior == "inherit"
            && !ov.replace_conditions
            && ov.domains.is_empty()
            && ov.condition_refs.is_empty();
        if !trivial {
            out.push(ov);
        }
    }
    out
}

pub fn parse_section_mode_overrides_json(raw: &str) -> Option<Vec<SectionModeOverride>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Some(Vec::new());
    }
    serde_json::from_str::<Vec<SectionModeOverride>>(trimmed)
        .ok()
        .map(normalize_section_mode_overrides)
}

fn default_dns_spoof_rcodes() -> Vec<String> {
    vec![
        "NXDOMAIN".to_string(),
        "REFUSED".to_string(),
        "SERVFAIL".to_string(),
    ]
}

pub fn normalize_safe_update_confirm_mins(mins: u16) -> u16 {
    match mins {
        0 => 10,
        1..=7 => 5,
        8..=12 => 10,
        _ => 15,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GlobalSettings {
    pub config_version: String,
    pub listen_addr: String,
    pub listen_port: u16,
    pub web_base_path: String,
    #[serde(default)]
    pub luci_launcher_url: String,
    #[serde(default)]
    pub luci_launcher_auto_open: bool,
    pub admin_user: String,
    pub admin_pass_hash: String,
    pub admin_pass_salt: String,
    pub session_secret: String,
    #[serde(default = "default_true")]
    pub panel_auth_enabled: bool,
    #[serde(default = "default_panel_auth_mode")]
    pub panel_auth_mode: String,
    #[serde(default = "default_ui_mode")]
    pub ui_mode: String,
    #[serde(default)]
    pub lite_mode: bool,
    #[serde(default = "default_sidebar_pos")]
    pub sidebar_pos: String,
    #[serde(default)]
    pub sidebar_collapsed: bool,
    #[serde(default = "default_accent_theme", alias = "theme_accent")]
    pub accent_theme: String,
    #[serde(default = "default_lang")]
    pub lang: String,
    #[serde(default = "default_tab_name")]
    pub default_tab: String,
    #[serde(default = "default_dashboard_preset")]
    pub dashboard_preset: String,
    #[serde(default)]
    pub dashboard_widgets_json: String,
    #[serde(default)]
    pub studio_views_json: String,
    #[serde(default)]
    pub tab_order: Vec<String>,
    #[serde(default)]
    pub hidden_tabs: Vec<String>,
    #[serde(default = "default_true")]
    pub show_tab_dashboard: bool,
    #[serde(default = "default_true")]
    pub show_tab_section: bool,
    #[serde(default = "default_true")]
    pub show_tab_server: bool,
    #[serde(default = "default_true")]
    pub show_tab_profile: bool,
    #[serde(default = "default_true")]
    pub show_tab_schedule: bool,
    #[serde(default = "default_true")]
    pub show_tab_guest_mode: bool,
    #[serde(default = "default_true")]
    pub show_tab_local_devices: bool,
    #[serde(default = "default_true")]
    pub show_tab_monitoring: bool,
    #[serde(default = "default_true")]
    pub show_tab_diagnostic: bool,
    #[serde(default = "default_true")]
    pub show_tab_updates: bool,
    #[serde(default = "default_true")]
    pub show_tab_telegram: bool,
    #[serde(default = "default_true")]
    pub show_tab_outbounds: bool,
    #[serde(default = "default_true")]
    pub show_tab_conditions: bool,
    #[serde(default = "default_true")]
    pub show_tab_balancers: bool,
    #[serde(default = "default_true")]
    pub show_tab_settings_dns: bool,
    #[serde(default = "default_true")]
    pub show_tab_settings_network: bool,
    #[serde(default = "default_true")]
    pub show_tab_settings_services: bool,
    #[serde(default = "default_true")]
    pub show_tab_settings_advanced: bool,
    #[serde(default = "default_true")]
    pub show_tab_settings_ai: bool,
    #[serde(default = "default_true")]
    pub show_tab_settings_updates: bool,

    pub core_bin_path: String,
    pub core_config_path: String,
    pub cache_path: String,
    pub rulesets_dir: String,
    pub clash_api_addr: String,
    pub clash_api_secret: String,
    #[serde(default)]
    pub agent_api_token: String,

    #[serde(default = "default_routing_strategy")]
    pub routing_strategy: String,
    #[serde(default = "default_tunnel_section_name")]
    pub default_tunnel_section: String,
    #[serde(default = "default_proxy_mode")]
    pub proxy_mode: String,
    #[serde(default = "default_true")]
    pub selective_tproxy: bool,
    #[serde(default)]
    pub ebpf_interfaces: Vec<String>,
    #[serde(default = "default_true")]
    pub ebpf_auto_fallback_tproxy: bool,
    #[serde(default = "default_true")]
    pub ebpf_stats_enabled: bool,
    #[serde(default)]
    pub ebpf_dscp_enabled: bool,
    #[serde(default)]
    pub ebpf_default_dscp: String,
    #[serde(default)]
    pub ebpf_dscp_rules: Vec<EbpfDscpRule>,
    #[serde(default = "default_tun_iface")]
    pub tun_interface: String,
    #[serde(default = "default_tun_stack")]
    pub tun_stack: String,
    #[serde(default = "default_true")]
    pub tun_auto_route: bool,
    #[serde(default = "default_tun_mtu")]
    pub tun_mtu: u16,
    #[serde(default = "default_tun_inet4")]
    pub tun_inet4: String,
    #[serde(default)]
    pub tun_inet6: String,
    #[serde(default)]
    pub tun_gso: bool,
    #[serde(default = "default_true")]
    pub tun_endpoint_independent_nat: bool,
    #[serde(default = "default_tun_udp_timeout")]
    pub tun_udp_timeout: String,
    #[serde(default = "default_true")]
    pub tun_kill_switch: bool,
    #[serde(default, alias = "sqm_enabled")]
    pub smart_queue: bool,
    #[serde(default)]
    pub sqm_download_kbps: u32,
    #[serde(default)]
    pub sqm_upload_kbps: u32,
    #[serde(default)]
    pub sqm_interface: String,
    #[serde(default)]
    pub qos_cake_diffserv: bool,
    #[serde(default)]
    pub qos_inbound_limit_kbps: u32,
    #[serde(default = "default_tcp_profile")]
    pub tcp_profile: String,
    #[serde(default = "default_true")]
    pub tcp_bbr: bool,
    #[serde(default = "default_true")]
    pub selector_auto_failover: bool,
    pub source_network_interfaces: Vec<String>,
    #[serde(default = "crate::keenetic_policy::default_mode")]
    pub keenetic_policy_mode: String,
    #[serde(default)]
    pub keenetic_policy_ids: Vec<String>,
    // Resolved only for the firewall compiler, never accepted from YAML or RPC.
    #[serde(skip)]
    pub(crate) keenetic_scope: Option<crate::keenetic_policy::Scope>,
    #[serde(default)]
    pub enable_output_network_interface: bool,
    #[serde(default)]
    pub excluded_ips: Vec<String>,
    #[serde(default)]
    pub output_network_interface: String,
    #[serde(default)]
    pub enable_badwan_interface_monitoring: bool,
    #[serde(default)]
    pub show_router_connections: bool,
    #[serde(default)]
    pub badwan_monitored_interfaces: Vec<String>,
    #[serde(default = "default_threshold_5")]
    pub badwan_reload_delay: u32,
    #[serde(default = "default_ipv6_mode")]
    pub ipv6_mode: String,
    #[serde(default = "default_true")]
    pub ipv6_leak_guard: bool,
    #[serde(default)]
    pub enable_ipv6: bool,
    #[serde(default = "default_true")]
    pub enable_yacd: bool,
    #[serde(default)]
    pub enable_yacd_wan_access: bool,
    #[serde(default)]
    pub yacd_secret_key: String,
    #[serde(default)]
    pub disable_quic: bool,
    #[serde(default = "default_off_str")]
    pub disable_quic_mode: String,
    #[serde(default)]
    pub block_doh: bool,
    #[serde(default)]
    pub dns_intercept_all: bool,
    #[serde(default = "default_auto_str")]
    pub dns_intercept_all_mode: String,
    #[serde(default)]
    pub webrtc_leak_protect: bool,
    #[serde(default = "default_auto_str")]
    pub webrtc_leak_protect_mode: String,
    #[serde(default)]
    pub webrtc_stun_exceptions: Vec<WebrtcStunException>,
    #[serde(default)]
    pub route_router_traffic: bool,
    #[serde(default)]
    pub route_router_traffic_section: String,
    #[serde(default)]
    pub wifi_calling_direct: bool,
    #[serde(default)]
    pub corporate_vpn_direct: bool,
    #[serde(default)]
    pub corporate_vpn_gateways: Vec<String>,
    #[serde(default, alias = "torrent_isolation")]
    pub isolate_p2p: bool,
    #[serde(default = "default_off_str")]
    pub bittorrent_policy: String,
    #[serde(default)]
    pub p2p_ports: String,
    #[serde(default)]
    pub direct_bypass_enabled: bool,
    #[serde(default)]
    pub direct_bypass_port: u16,
    #[serde(default, alias = "console_gaming_mode")]
    pub game_console_optimizer: bool,
    #[serde(default)]
    pub game_console_ips: Vec<String>,
    #[serde(default)]
    pub exclude_ntp: bool,
    #[serde(default)]
    pub dont_touch_dhcp: bool,
    #[serde(default, alias = "torrserver_direct")]
    pub torrserver_direct_enabled: bool,
    #[serde(default)]
    pub torrserver_ports: Vec<u16>,
    #[serde(default)]
    pub tailscale_enabled: bool,
    #[serde(default = "default_auto_str")]
    pub tailscale_web_access: String,

    #[serde(default = "default_dns_type")]
    pub dns_type: String,
    pub dns_servers: Vec<String>,
    pub bootstrap_dns_servers: Vec<String>,
    #[serde(default)]
    pub fallback_dns_server: String,
    #[serde(default)]
    pub dns_fallback_servers: Vec<String>,
    #[serde(default)]
    pub fallback_wan_main: bool,
    #[serde(default)]
    pub fallback_wan_bootstrap: bool,
    #[serde(default = "default_dns_check_interval")]
    pub dns_check_interval: String,
    #[serde(default = "default_dns_rec_interval")]
    pub dns_recovery_check_interval: String,
    #[serde(default = "default_dns_check_timeout")]
    pub dns_check_timeout: String,
    #[serde(default = "default_threshold_3")]
    pub dns_failure_threshold: u32,
    #[serde(default = "default_threshold_2")]
    pub dns_recovery_threshold: u32,
    #[serde(default)]
    pub dns_upstream_mode: String,
    #[serde(default = "default_dns_ttl")]
    pub dns_rewrite_ttl: u32,
    #[serde(default = "default_dns_strategy")]
    pub dns_strategy: String,
    #[serde(default)]
    pub dns_detour_enabled: bool,
    #[serde(default)]
    pub dns_detour_section: String,
    #[serde(default = "default_true")]
    pub dns_local_cache: bool,
    #[serde(default = "default_true")]
    pub dns_turbo_cache: bool,
    #[serde(default)]
    pub dns_cache_size: u32,
    #[serde(default = "default_true")]
    pub dns_strip_svcb_hints: bool,
    #[serde(default)]
    pub dns_desync_doh_dot: bool,
    #[serde(default = "default_true")]
    pub fakeip_enabled: bool,
    #[serde(default = "default_fakeip_v4")]
    pub fakeip_inet4_range: String,
    #[serde(default = "default_fakeip_v6")]
    pub fakeip_inet6_range: String,
    #[serde(default = "default_fakeip_exclude")]
    pub fakeip_exclude: Vec<String>,

    #[serde(default)]
    pub hosts_enabled: bool,
    #[serde(default)]
    pub hosts_list_urls: Vec<String>,
    #[serde(default)]
    pub hosts_list_auto_update: bool,
    #[serde(default)]
    pub hosts_list_update_interval: String,
    #[serde(default)]
    pub static_hosts: Vec<String>,
    #[serde(default)]
    pub github_mirror: String,
    #[serde(default)]
    pub github_token: String,

    #[serde(default = "default_true")]
    pub enable_watchdog: bool,
    #[serde(default = "default_true")]
    pub emergency_direct_bypass: bool,
    #[serde(default)]
    pub wan_failover_enabled: bool,
    #[serde(default)]
    pub wan_failover_primary: String,
    #[serde(default)]
    pub wan_failover_backup: String,
    #[serde(default)]
    pub wan_failover_probe_hosts: Vec<String>,
    #[serde(default = "default_threshold_3")]
    pub wan_failover_failure_threshold: u32,
    #[serde(default = "default_threshold_3")]
    pub wan_failover_recovery_threshold: u32,
    #[serde(default)]
    pub recovery_bypass: bool,
    #[serde(default)]
    pub router_name: String,
    #[serde(default)]
    pub memory_limit_mb: u32,
    #[serde(default = "default_log_level")]
    pub log_level: String,

    #[serde(default)]
    pub smart_detect: bool,
    #[serde(default)]
    pub smart_detect_mode: String,
    #[serde(default = "default_true")]
    pub smart_detect_expand_to_root: bool,
    #[serde(default)]
    pub smart_detect_sections: Vec<String>,
    #[serde(default)]
    pub smart_detect_section: String,
    #[serde(default)]
    pub smart_detect_exclude: Vec<String>,
    #[serde(default)]
    pub smart_detect_exclude_lists: Vec<String>,

    #[serde(default = "default_sub_engine")]
    pub subscription_engine: String,
    #[serde(default = "default_true")]
    pub list_update_enabled: bool,
    #[serde(default)]
    pub update_interval: String,
    #[serde(default)]
    pub download_all_presets: bool,
    #[serde(default)]
    pub download_lists_via_proxy: bool,
    #[serde(default)]
    pub download_lists_via_proxy_section: String,
    #[serde(default)]
    pub download_components_via_proxy: bool,
    #[serde(default)]
    pub download_components_via_proxy_section: String,
    #[serde(default = "default_update_channel")]
    pub component_update_channel: String,
    #[serde(default = "default_true")]
    pub component_update_check_enabled: bool,
    #[serde(default = "default_comp_check_int")]
    pub component_update_check_interval: String,
    #[serde(default)]
    pub component_auto_update_enabled: bool,
    #[serde(default = "default_auto_upd_mode")]
    pub component_auto_update_mode: String,
    #[serde(default = "default_auto_upd_time")]
    pub component_auto_update_time: String,
    #[serde(default)]
    pub component_auto_update_window_start: String,
    #[serde(default)]
    pub component_auto_update_window_end: String,
    #[serde(default)]
    pub component_auto_update_max_connections: u32,
    #[serde(default)]
    pub component_auto_update_max_clients: u32,
    #[serde(default)]
    pub component_auto_update_targets: Vec<String>,
    #[serde(default)]
    pub component_backup_enabled: bool,
    #[serde(default)]
    pub safe_update_enabled: bool,
    #[serde(default = "default_safe_update_confirm_mins")]
    pub safe_update_confirm_mins: u16,
    #[serde(default = "default_latency_url")]
    pub latency_test_url: String,
    #[serde(default = "default_latency_mode")]
    pub latency_test_mode: String,
    #[serde(default = "default_engine_variant")]
    pub engine_variant: String,

    #[serde(default = "default_true")]
    pub server_subscription_enabled: bool,
    #[serde(default)]
    pub server_subscription_token: String,
    #[serde(default)]
    pub server_subscription_host: String,
    #[serde(default = "default_sub_format")]
    pub server_subscription_format: String,
    #[serde(default = "default_sub_title")]
    pub server_subscription_title: String,
    #[serde(default = "default_sub_mode")]
    pub server_subscription_mode: String,
    #[serde(default)]
    pub server_subscription_servers: Vec<String>,
    #[serde(default = "default_sub_scheme")]
    pub server_subscription_scheme: String,
    #[serde(default)]
    pub server_subscription_port: u16,

    #[serde(default)]
    pub server_sub_wan_enabled: bool,
    #[serde(default = "default_sub_wan_port")]
    pub server_sub_wan_port: u16,
    #[serde(default)]
    pub server_sub_wan_domain: String,
    #[serde(default)]
    pub server_sub_wan_cert: String,
    #[serde(default)]
    pub server_sub_wan_key: String,

    #[serde(default)]
    pub adaptive_checkpoint_enabled: bool,
    #[serde(default)]
    pub adaptive_checkpoint_dir: String,
    #[serde(default = "default_adaptive_checkpoint_interval_secs")]
    pub adaptive_checkpoint_interval_secs: u64,

    #[serde(default = "default_true")]
    pub honeypot_enabled: bool,
    #[serde(default)]
    pub decoy_mode: String,
    #[serde(default)]
    pub auto_heal_enabled: bool,
    #[serde(default)]
    pub auto_heal_interval_mins: u32,

    #[serde(default)]
    pub enable_ai_doctor: bool,
    #[serde(default = "default_true")]
    pub enable_rag: bool,
    #[serde(default)]
    pub ai_doctor_provider: String,
    #[serde(default)]
    pub ai_doctor_model: String,
    #[serde(default)]
    pub ai_doctor_api_key: String,
    #[serde(default)]
    pub ai_doctor_custom_url: String,
    #[serde(default)]
    pub ai_doctor_lang: String,
    #[serde(default = "default_true")]
    pub ai_proxy_health_enabled: bool,
    #[serde(default = "default_interval_60")]
    pub ai_proxy_health_interval: u32,
    #[serde(default = "default_threshold_3")]
    pub ai_proxy_health_fail_threshold: u32,
    #[serde(default = "default_latency_url")]
    pub ai_proxy_health_url: String,
    #[serde(default = "default_true")]
    pub ai_dns_continuous_enabled: bool,
    #[serde(default = "default_interval_180")]
    pub ai_dns_interval: u32,
    #[serde(default = "default_true")]
    pub ai_reload_dedup_enabled: bool,
    #[serde(default = "default_true")]
    pub ai_metrics_enabled: bool,
    #[serde(default = "default_retention_24")]
    pub ai_metrics_retention_hours: u32,
    #[serde(default = "default_true")]
    pub ai_smart_cooldowns_enabled: bool,
    #[serde(default = "default_true")]
    pub ai_config_validation_enabled: bool,
    #[serde(default = "default_true")]
    pub ai_graceful_degradation_enabled: bool,
    #[serde(default = "default_true")]
    pub ai_persistent_smart_detect: bool,
    #[serde(default)]
    pub ai_adaptive_intervals_enabled: bool,
    #[serde(default)]
    pub ai_anomaly_detection_enabled: bool,
    #[serde(default = "default_threshold_5")]
    pub ai_anomaly_reconnect_threshold: u32,

    #[serde(default = "default_true")]
    pub section_failover_enabled: bool,
    #[serde(default = "default_threshold_3")]
    pub section_failover_threshold: u32,
    #[serde(default)]
    pub dns_doq_ech: bool,
    #[serde(default = "default_qos_engine")]
    pub qos_priority_engine: String,
    #[serde(default)]
    pub warp_proxy_section: String,
    #[serde(default = "default_true", alias = "snapshot_enable")]
    pub snapshot_enabled: bool,
    #[serde(default = "default_snapshot_max", alias = "snapshot_max")]
    pub snapshot_max_count: u32,
    #[serde(default)]
    pub cors_origins: Vec<String>,
    #[serde(default = "default_session_ttl")]
    pub session_ttl_secs: u32,
    #[serde(default = "default_ai_temp")]
    pub ai_temperature: f32,
    #[serde(default = "default_ai_max_tokens")]
    pub ai_max_tokens: u32,
    #[serde(default = "default_ai_doctor_timeout")]
    pub ai_doctor_timeout: u64,
    #[serde(default)]
    pub dns_fastest_ip: bool,
    #[serde(default = "default_dns_fastest_ip_timeout_ms")]
    pub dns_fastest_ip_timeout_ms: u64,
    #[serde(default = "default_true")]
    pub dns_reverse_mapping: bool,
    #[serde(default)]
    pub sniff_ips_excluded: Vec<String>,
    #[serde(default)]
    pub sniff_domains_excluded: Vec<String>,
    #[serde(default)]
    pub desync_addr_health: bool,
    #[serde(default = "default_desync_addr_fail_threshold")]
    pub desync_addr_fail_threshold: u32,
    #[serde(default = "default_desync_addr_quarantine_secs")]
    pub desync_addr_quarantine_secs: u64,
    #[serde(default = "default_true")]
    pub desync_addr_probe_attribution: bool,
    #[serde(default)]
    pub priority_desync_degradation_failover: bool,
    #[serde(default)]
    pub desync_extra: String,
    #[serde(default = "default_entware_dns_mode")]
    pub entware_dns_mode: String,
    #[serde(default = "default_entware_dns_port")]
    pub entware_dns_port: u16,
    #[serde(default)]
    pub preferred_edition: String,
    #[serde(default)]
    pub preferred_core_edition: String,
    #[serde(default = "default_off_str")]
    pub service_health_mode: String,
    #[serde(default = "default_self_heal_mode")]
    pub self_heal_mode: String,
    #[serde(default)]
    pub adaptive_probes_enabled: bool,
    #[serde(default)]
    pub mwan3_compat: bool,
    #[serde(default)]
    pub stream_enabled: bool,
    #[serde(default = "default_stream_port")]
    pub stream_port: u16,
    #[serde(default = "default_true")]
    pub dns_optimistic: bool,
    #[serde(default)]
    pub dns_optimistic_timeout: String,
    #[serde(default = "default_true")]
    pub dns_serve_stale: bool,
    #[serde(default)]
    pub dns_serve_stale_timeout: String,
    #[serde(default = "default_true")]
    pub store_rdrc: bool,
    #[serde(default = "default_true")]
    pub dns_mdns_enabled: bool,
    #[serde(default = "default_true")]
    pub dns_dhcp_fallback: bool,
    #[serde(default = "default_true")]
    pub dns_response_guard: bool,
    #[serde(default = "default_dns_spoof_rcodes")]
    pub dns_response_spoof_rcodes: Vec<String>,
    #[serde(default)]
    pub dns_response_spoof_answers: Vec<String>,
    #[serde(default)]
    pub core_overlay_path: String,
    #[serde(default = "default_clash_mode")]
    pub clash_mode: String,
    #[serde(default)]
    pub routing_profiles: Vec<RoutingProfile>,
    #[serde(default = "default_routing_profile_mode")]
    pub routing_profile_mode: String,
    #[serde(default)]
    pub active_routing_profile: String,
}

impl Default for GlobalSettings {
    fn default() -> Self {
        #[cfg(target_os = "linux")]
        let (default_core_bin, default_core_cfg, default_rulesets, default_lan) = {
            let p = crate::platform::paths();
            (
                p.bin_dir
                    .join("tachyon-core")
                    .to_string_lossy()
                    .into_owned(),
                p.core_config_dir
                    .join("config.json")
                    .to_string_lossy()
                    .into_owned(),
                p.rulesets_dir.to_string_lossy().into_owned(),
                crate::platform::detect_default_lan_iface(),
            )
        };
        #[cfg(not(target_os = "linux"))]
        let (default_core_bin, default_core_cfg, default_rulesets, default_lan) = (
            "/usr/bin/tachyon-core".to_string(),
            "/etc/tachyon-core/config.json".to_string(),
            "/etc/tachyon/rulesets".to_string(),
            "br-lan".to_string(),
        );
        let mut settings = Self {
            config_version: "2.0.0".to_string(),
            listen_addr: "0.0.0.0".to_string(),
            listen_port: 1680,
            web_base_path: "/".to_string(),
            luci_launcher_url: String::new(),
            luci_launcher_auto_open: false,
            admin_user: "admin".to_string(),
            admin_pass_hash: String::new(),
            admin_pass_salt: String::new(),
            session_secret: crypto_gen::generate_hex(32),
            panel_auth_enabled: true,
            panel_auth_mode: "luci".to_string(),
            ui_mode: "simple".to_string(),
            lite_mode: false,
            sidebar_pos: "left".to_string(),
            sidebar_collapsed: false,
            accent_theme: "blue".to_string(),
            lang: "ru".to_string(),
            default_tab: "dashboard".to_string(),
            dashboard_preset: "standard".to_string(),
            dashboard_widgets_json: String::new(),
            studio_views_json: r#"{"sections":"cards","outbounds":"cards","conditions":"pipeline","balancers":"cards"}"#.to_string(),
            tab_order: vec![
                "dashboard".to_string(),
                "section".to_string(),
                "server".to_string(),
                "profile".to_string(),
                "schedule".to_string(),
                "guest_mode".to_string(),
                "local_devices".to_string(),
                "monitoring".to_string(),
                "diagnostic".to_string(),
                "updates".to_string(),
                "telegram".to_string(),
                "settings".to_string(),
            ],
            hidden_tabs: Vec::new(),
            show_tab_dashboard: true,
            show_tab_section: true,
            show_tab_server: true,
            show_tab_profile: true,
            show_tab_schedule: true,
            show_tab_guest_mode: true,
            show_tab_local_devices: true,
            show_tab_monitoring: true,
            show_tab_diagnostic: true,
            show_tab_updates: true,
            show_tab_telegram: true,
            show_tab_outbounds: true,
            show_tab_conditions: true,
            show_tab_balancers: true,
            show_tab_settings_dns: true,
            show_tab_settings_network: true,
            show_tab_settings_services: true,
            show_tab_settings_advanced: true,
            show_tab_settings_ai: true,
            show_tab_settings_updates: true,
            core_bin_path: default_core_bin,
            core_config_path: default_core_cfg,
            cache_path: "/tmp/tachyon-core/cache.db".to_string(),
            rulesets_dir: default_rulesets,
            clash_api_addr: "127.0.0.1:9090".to_string(),
            clash_api_secret: crypto_gen::generate_alnum(24),
            agent_api_token: crypto_gen::generate_alnum(32),
            routing_strategy: "split".to_string(),
            default_tunnel_section: "Main".to_string(),
            proxy_mode: "tproxy".to_string(),
            selective_tproxy: true,
            ebpf_interfaces: Vec::new(),
            ebpf_auto_fallback_tproxy: true,
            ebpf_stats_enabled: true,
            ebpf_dscp_enabled: false,
            ebpf_default_dscp: String::new(),
            ebpf_dscp_rules: Vec::new(),
            tun_interface: "tun0".to_string(),
            tun_stack: "mixed".to_string(),
            tun_auto_route: true,
            tun_mtu: 1400,
            tun_inet4: "172.19.0.1/30".to_string(),
            tun_inet6: String::new(),
            tun_gso: false,
            tun_endpoint_independent_nat: true,
            tun_udp_timeout: "5m".to_string(),
            tun_kill_switch: true,
            smart_queue: false,
            sqm_download_kbps: 0,
            sqm_upload_kbps: 0,
            sqm_interface: "wan".to_string(),
            qos_cake_diffserv: false,
            qos_inbound_limit_kbps: 0,
            tcp_profile: "default".to_string(),
            tcp_bbr: true,
            selector_auto_failover: true,
            source_network_interfaces: vec![default_lan],
            keenetic_policy_mode:crate::keenetic_policy::default_mode(),
            keenetic_policy_ids: Vec::new(),
            keenetic_scope:None,
            enable_output_network_interface: false,
            excluded_ips: Vec::new(),
            output_network_interface: String::new(),
            enable_badwan_interface_monitoring: false,
            show_router_connections: false,
            badwan_monitored_interfaces: Vec::new(),
            badwan_reload_delay: 2000,
            ipv6_mode: "auto".to_string(),
            ipv6_leak_guard: true,
            enable_ipv6: false,
            enable_yacd: true,
            enable_yacd_wan_access: false,
            yacd_secret_key: String::new(),
            disable_quic: false,
            disable_quic_mode: "off".to_string(),
            block_doh: false,
            dns_intercept_all: false,
            dns_intercept_all_mode: "auto".to_string(),
            webrtc_leak_protect: false,
            webrtc_leak_protect_mode: "auto".to_string(),
            webrtc_stun_exceptions: Vec::new(),
            route_router_traffic: false,
            route_router_traffic_section: String::new(),
            wifi_calling_direct: false,
            corporate_vpn_direct: false,
            corporate_vpn_gateways: Vec::new(),
            isolate_p2p: false,
            bittorrent_policy: "off".to_string(),
            p2p_ports: "tcp:6881,udp:6881-6889".to_string(),
            direct_bypass_enabled: false,
            direct_bypass_port: 2080,
            game_console_optimizer: false,
            game_console_ips: Vec::new(),
            exclude_ntp: false,
            dont_touch_dhcp: false,
            torrserver_direct_enabled: false,
            torrserver_ports: vec![8090],
            tailscale_enabled: false,
            tailscale_web_access: "auto".to_string(),
            dns_type: "udp".to_string(),
            dns_servers: vec!["77.88.8.8".to_string(), "77.88.8.1".to_string(), "9.9.9.9".to_string()],
            bootstrap_dns_servers: vec!["77.88.8.8".to_string(), "1.1.1.1".to_string()],
            fallback_dns_server: "1.0.0.1".to_string(),
            dns_fallback_servers: vec!["1.0.0.1".to_string(), "77.88.8.1".to_string()],
            fallback_wan_main: false,
            fallback_wan_bootstrap: false,
            dns_check_interval: "30s".to_string(),
            dns_recovery_check_interval: "60s".to_string(),
            dns_check_timeout: "5s".to_string(),
            dns_failure_threshold: 3,
            dns_recovery_threshold: 2,
            dns_upstream_mode: "parallel".to_string(),
            dns_rewrite_ttl: 60,
            dns_strategy: "prefer_ipv4".to_string(),
            dns_detour_enabled: false,
            dns_detour_section: String::new(),
            dns_local_cache: true,
            dns_turbo_cache: true,
            dns_cache_size: 10000,
            dns_strip_svcb_hints: true,
            dns_desync_doh_dot: false,
            fakeip_enabled: true,
            fakeip_inet4_range: "198.18.0.0/15".to_string(),
            fakeip_inet6_range: DEFAULT_FAKEIP_V6.to_string(),
            fakeip_exclude: default_fakeip_exclude(),
            hosts_enabled: false,
            hosts_list_urls: Vec::new(),
            hosts_list_auto_update: false,
            hosts_list_update_interval: "24h".to_string(),
            static_hosts: Vec::new(),
            github_mirror: String::new(),
            github_token: String::new(),
            enable_watchdog: true,
            emergency_direct_bypass: true,
            wan_failover_enabled: false,
            wan_failover_primary: "wan".to_string(),
            wan_failover_backup: "wan2".to_string(),
            wan_failover_probe_hosts: vec!["77.88.8.8".to_string(), "1.1.1.1".to_string()],
            wan_failover_failure_threshold: 3,
            wan_failover_recovery_threshold: 3,
            recovery_bypass: false,
            router_name: String::new(),
            memory_limit_mb: 0,
            log_level: "warn".to_string(),
            smart_detect: false,
            smart_detect_mode: "default".to_string(),
            smart_detect_expand_to_root: true,
            smart_detect_sections: Vec::new(),
            smart_detect_section: String::new(),
            smart_detect_exclude: Vec::new(),
            smart_detect_exclude_lists: Vec::new(),
            subscription_engine: "core".to_string(),
            list_update_enabled: true,
            update_interval: "3h".to_string(),
            download_all_presets: false,
            download_lists_via_proxy: false,
            download_lists_via_proxy_section: String::new(),
            download_components_via_proxy: false,
            download_components_via_proxy_section: "Main".to_string(),
            component_update_channel: "auto".to_string(),
            component_update_check_enabled: true,
            component_update_check_interval: "12h".to_string(),
            component_auto_update_enabled: false,
            component_auto_update_mode: "immediate".to_string(),
            component_auto_update_time: "04:00".to_string(),
            component_auto_update_window_start: String::new(),
            component_auto_update_window_end: String::new(),
            component_auto_update_max_connections: 0,
            component_auto_update_max_clients: 0,
            component_auto_update_targets: Vec::new(),
            component_backup_enabled: false,
            safe_update_enabled: false,
            safe_update_confirm_mins: 10,
            latency_test_url: "https://www.gstatic.com/generate_204".to_string(),
            latency_test_mode: "standard".to_string(),
            engine_variant: "tachyon-core".to_string(),
            server_subscription_enabled: true,
            server_subscription_token: crypto_gen::generate_hex(24),
            server_subscription_host: String::new(),
            server_subscription_format: "base64".to_string(),
            server_subscription_title: "Tachyon Router".to_string(),
            server_subscription_mode: "all".to_string(),
            server_subscription_servers: Vec::new(),
            server_subscription_scheme: "https".to_string(),
            server_subscription_port: 0,
            server_sub_wan_enabled: false,
            server_sub_wan_port: default_sub_wan_port(),
            server_sub_wan_domain: String::new(),
            server_sub_wan_cert: String::new(),
            server_sub_wan_key: String::new(),
            adaptive_checkpoint_enabled: false,
            adaptive_checkpoint_dir: String::new(),
            adaptive_checkpoint_interval_secs: default_adaptive_checkpoint_interval_secs(),
            honeypot_enabled: true,
            decoy_mode: "none".to_string(),
            auto_heal_enabled: false,
            auto_heal_interval_mins: 30,
            enable_ai_doctor: true,
            enable_rag: true,
            ai_doctor_provider: "deepseek".to_string(),
            ai_doctor_model: "deepseek-chat".to_string(),
            ai_doctor_api_key: String::new(),
            ai_doctor_custom_url: String::new(),
            ai_doctor_lang: "ru".to_string(),
            ai_proxy_health_enabled: true,
            ai_proxy_health_interval: 60,
            ai_proxy_health_fail_threshold: 3,
            ai_proxy_health_url: "https://www.gstatic.com/generate_204".to_string(),
            ai_dns_continuous_enabled: true,
            ai_dns_interval: 180,
            ai_reload_dedup_enabled: true,
            ai_metrics_enabled: true,
            ai_metrics_retention_hours: 24,
            ai_smart_cooldowns_enabled: true,
            ai_config_validation_enabled: true,
            ai_graceful_degradation_enabled: true,
            ai_persistent_smart_detect: true,
            ai_adaptive_intervals_enabled: false,
            ai_anomaly_detection_enabled: false,
            ai_anomaly_reconnect_threshold: 5,
            section_failover_enabled: true,
            section_failover_threshold: 3,
            dns_doq_ech: false,
            qos_priority_engine: "auto".to_string(),
            warp_proxy_section: String::new(),
            snapshot_enabled: true,
            snapshot_max_count: 10,
            cors_origins: Vec::new(),
            session_ttl_secs: 86_400,
            ai_temperature: 0.3,
            ai_max_tokens: 2048,
            ai_doctor_timeout: 30,
            dns_fastest_ip: false,
            dns_fastest_ip_timeout_ms: 200,
            dns_reverse_mapping: true,
            sniff_ips_excluded: Vec::new(),
            sniff_domains_excluded: Vec::new(),
            desync_addr_health: false,
            desync_addr_fail_threshold: 3,
            desync_addr_quarantine_secs: 600,
            desync_addr_probe_attribution: true,
            priority_desync_degradation_failover: false,
            desync_extra: String::new(),
            entware_dns_mode: default_entware_dns_mode(),
            entware_dns_port: default_entware_dns_port(),
            preferred_edition: String::new(),
            preferred_core_edition: String::new(),
            service_health_mode: default_off_str(),
            self_heal_mode: default_self_heal_mode(),
            adaptive_probes_enabled: false,
            mwan3_compat: false,
            stream_enabled: false,
            stream_port: default_stream_port(),
            dns_optimistic: true,
            dns_optimistic_timeout: String::new(),
            dns_serve_stale: true,
            dns_serve_stale_timeout: String::new(),
            store_rdrc: true,
            dns_mdns_enabled: true,
            dns_dhcp_fallback: true,
            dns_response_guard: true,
            dns_response_spoof_rcodes: default_dns_spoof_rcodes(),
            dns_response_spoof_answers: Vec::new(),
            core_overlay_path: String::new(),
            clash_mode: default_clash_mode(),
            routing_profiles: Vec::new(),
            routing_profile_mode: default_routing_profile_mode(),
            active_routing_profile: String::new(),
        };
        ensure_entware_default_panel_auth(&mut settings);
        settings
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RoutingSection {
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, alias = "name")]
    pub label: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub icon_domain: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub prefix_text: String,
    #[serde(default)]
    pub prefix_bg: String,
    #[serde(default)]
    pub prefix_color: String,
    #[serde(default)]
    pub dashboard_filter_mode: String,
    #[serde(default)]
    pub dashboard_detect_server_country: String,
    #[serde(default)]
    pub dashboard_include_countries: Vec<String>,
    #[serde(default)]
    pub dashboard_include_outbounds: Vec<String>,
    #[serde(default)]
    pub dashboard_include_regex: Vec<String>,
    #[serde(default)]
    pub dashboard_include_groups: Vec<String>,
    #[serde(default)]
    pub dashboard_include_proxy_parameters: bool,
    #[serde(default)]
    pub dashboard_include_protocols: Vec<String>,
    #[serde(default)]
    pub dashboard_include_transports: Vec<String>,
    #[serde(default)]
    pub dashboard_include_securities: Vec<String>,
    #[serde(default)]
    pub dashboard_include_ports: Vec<String>,
    #[serde(default)]
    pub dashboard_exclude_countries: Vec<String>,
    #[serde(default)]
    pub dashboard_exclude_outbounds: Vec<String>,
    #[serde(default)]
    pub dashboard_exclude_regex: Vec<String>,
    #[serde(default)]
    pub dashboard_exclude_groups: Vec<String>,
    #[serde(default)]
    pub dashboard_exclude_proxy_parameters: bool,
    #[serde(default)]
    pub dashboard_exclude_protocols: Vec<String>,
    #[serde(default)]
    pub dashboard_exclude_transports: Vec<String>,
    #[serde(default)]
    pub dashboard_exclude_securities: Vec<String>,
    #[serde(default)]
    pub dashboard_exclude_ports: Vec<String>,
    /// `proxy`, `desync`, `zapret2`, `zapret`, `byedpi`, `wdtt`, `olcrtc`, `fptn`, `awg`, `warp`, `tailscale`, `openvpn`, `openconnect`, `tewfai`, `direct`, `block`, `hosts`, `dns`
    #[serde(default, alias = "action_mode")]
    pub connection_type: String,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub condition_refs: Vec<String>,
    #[serde(default)]
    pub condition_operator: String,
    #[serde(default)]
    pub condition_expression: String,
    #[serde(default)]
    pub match_all: bool,
    #[serde(default, alias = "source_refs")]
    pub outbound_source_refs: Vec<String>,
    #[serde(default)]
    pub section_refs: Vec<String>,
    #[serde(default)]
    pub balancer_refs: Vec<String>,
    #[serde(default)]
    pub outbound_group_ref: String,
    #[serde(default)]
    pub outbound_group_refs: Vec<String>,
    #[serde(default)]
    pub outbound_group_levels: Vec<String>,
    #[serde(default)]
    pub section_selection_mode: String,
    #[serde(default)]
    pub selector_auto_failover: bool,
    #[serde(default)]
    pub section_health_url: String,
    #[serde(default)]
    pub interfaces: Vec<String>,
    #[serde(default)]
    pub output_interface: String,
    #[serde(default)]
    pub server_domain_rules: Vec<String>,
    #[serde(default)]
    pub anycast_ip_overrides: Vec<String>,

    // Section-level server pool narrowing & dashboard filter
    #[serde(default)]
    pub balancer_settings: String,
    #[serde(default)]
    pub section_filter_mode: String,
    #[serde(default)]
    pub section_include_prefixes: Vec<String>,
    #[serde(default)]
    pub section_exclude_prefixes: Vec<String>,
    #[serde(default)]
    pub section_include_countries: Vec<String>,
    #[serde(default)]
    pub section_exclude_countries: Vec<String>,
    #[serde(default)]
    pub section_include_regex: Vec<String>,
    #[serde(default)]
    pub section_exclude_regex: Vec<String>,
    #[serde(default)]
    pub section_include_outbounds: Vec<String>,
    #[serde(default)]
    pub section_exclude_outbounds: Vec<String>,
    #[serde(default)]
    pub include_countries: Vec<String>,
    #[serde(default)]
    pub exclude_countries: Vec<String>,
    #[serde(default)]
    pub include_prefixes: Vec<String>,
    #[serde(default)]
    pub exclude_prefixes: Vec<String>,
    #[serde(default)]
    pub node_filter_allow: String,
    #[serde(default)]
    pub node_filter_deny: String,
    #[serde(default)]
    pub subscription_filter_include_keywords: Vec<String>,
    #[serde(default)]
    pub subscription_filter_exclude_keywords: Vec<String>,
    #[serde(default)]
    pub include_protocols: Vec<String>,
    #[serde(default)]
    pub exclude_protocols: Vec<String>,
    #[serde(default)]
    pub include_transports: Vec<String>,
    #[serde(default)]
    pub exclude_transports: Vec<String>,
    #[serde(default)]
    pub include_securities: Vec<String>,
    #[serde(default)]
    pub exclude_securities: Vec<String>,
    #[serde(default)]
    pub section_detect_server_country: String,
    #[serde(default)]
    pub section_include_proxy_parameters: bool,
    #[serde(default)]
    pub section_include_protocols: Vec<String>,
    #[serde(default)]
    pub section_include_transports: Vec<String>,
    #[serde(default)]
    pub section_include_securities: Vec<String>,
    #[serde(default)]
    pub section_include_ports: Vec<String>,
    #[serde(default)]
    pub section_exclude_proxy_parameters: bool,
    #[serde(default)]
    pub section_exclude_protocols: Vec<String>,
    #[serde(default)]
    pub section_exclude_transports: Vec<String>,
    #[serde(default)]
    pub section_exclude_securities: Vec<String>,
    #[serde(default)]
    pub section_exclude_ports: Vec<String>,
    #[serde(default)]
    pub dashboard_hide_na_servers: bool,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub subscription_url_settings: Vec<String>,

    // Traffic filters (Domains, Lists, Subnets, GeoIP, LAN devices, Ports, Protocols, DSCP)
    #[serde(default)]
    pub community_lists: Vec<String>,
    #[serde(default = "default_true")]
    pub community_subnets: bool,
    #[serde(default)]
    pub rule_set_urls: Vec<String>,
    #[serde(default)]
    pub rule_set_with_subnets: Vec<String>,
    #[serde(default)]
    pub domain_ip_lists: Vec<String>,
    #[serde(default)]
    pub domains: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domains_raw: Option<String>,
    #[serde(default)]
    pub user_domains: Vec<String>,
    #[serde(default, alias = "excluded_domains")]
    pub exclude_domains: Vec<String>,
    #[serde(default)]
    pub user_subnets: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_subnets_raw: Option<String>,
    #[serde(default)]
    pub exclude_subnets: Vec<String>,
    #[serde(default)]
    pub asn_list: Vec<String>,
    #[serde(default)]
    pub geoip_codes: Vec<String>,
    #[serde(default)]
    pub geoip_mode: String,
    #[serde(default)]
    pub geosite_codes: Vec<String>,
    #[serde(default)]
    pub global_rules: Vec<String>,
    #[serde(default)]
    pub source_ip_cidr: Vec<String>,
    #[serde(default, alias = "client_ips")]
    pub fully_routed_ips: Vec<String>,
    #[serde(default)]
    pub excluded_ips: Vec<String>,
    #[serde(default)]
    pub source_inbounds: Vec<String>,
    #[serde(default)]
    pub default_interface_address: Vec<String>,
    #[serde(default)]
    pub interface_address: Vec<String>,
    #[serde(default)]
    pub ports: Vec<String>,
    #[serde(default)]
    pub source_ports: Vec<String>,
    #[serde(default)]
    pub exclude_ports: Vec<String>,
    #[serde(default)]
    pub protocol: Vec<String>,
    #[serde(default)]
    pub excluded_protocol: Vec<String>,
    #[serde(default)]
    pub dscp: Vec<String>,

    // Cascade Detour, Fail Policy, Packet Encoding, Local Mixed Proxy & Routed DNS
    #[serde(default)]
    pub outbound_detour_enabled: bool,
    #[serde(default)]
    pub outbound_detour_section: String,
    #[serde(default)]
    pub sort_by_latency: bool,
    #[serde(default)]
    pub packet_encoding: String,
    #[serde(default)]
    pub resolve_real_ip_for_routing: bool,
    #[serde(default)]
    pub fail_policy: String,
    #[serde(default)]
    pub fail_policy_urls: Vec<String>,
    #[serde(default)]
    pub fail_policy_timeout: u32,
    #[serde(default)]
    pub fail_policy_threshold: u32,
    #[serde(default)]
    pub fail_policy_recover_threshold: u32,
    #[serde(default)]
    pub fail_policy_cooldown: u32,
    #[serde(default = "default_true")]
    pub fail_policy_check_direct: bool,
    #[serde(default)]
    pub fail_policy_check_interval: u32,
    #[serde(default)]
    pub fail_policy_recover_interval: u32,
    #[serde(default)]
    pub fail_policy_expected_status: String,
    #[serde(default)]
    pub mixed_proxy_enabled: bool,
    #[serde(default)]
    pub mixed_proxy_port: u16,
    #[serde(default)]
    pub mixed_proxy_auth_enabled: bool,
    #[serde(default)]
    pub mixed_proxy_username: String,
    #[serde(default)]
    pub mixed_proxy_password: String,
    #[serde(default)]
    pub dns_type: String,
    #[serde(default, alias = "dns_query_mode")]
    pub dns_upstream_mode: String,
    #[serde(default)]
    pub routed_dns_enabled: bool,
    #[serde(default)]
    pub routed_dns_use_global: bool,
    #[serde(default)]
    pub routed_dns_type: String,
    #[serde(default, alias = "routed_dns_server")]
    pub routed_dns_servers: Vec<String>,
    #[serde(default)]
    pub dns_servers: Vec<String>,
    #[serde(default)]
    pub dns_use_wan: bool,
    #[serde(default)]
    pub disable_fakeip: bool,
    #[serde(default)]
    pub dns_detour_enabled: bool,
    #[serde(default)]
    pub dns_detour_section: String,
    #[serde(default, alias = "selected_node_tag")]
    pub active_selected_tag: String,

    #[serde(default)]
    pub bind_interface: String,
    #[serde(default)]
    pub tailscale_mode: String,
    #[serde(default)]
    pub tailscale_auth_key: String,
    #[serde(default)]
    pub tailscale_control_url: String,
    #[serde(default)]
    pub tailscale_hostname: String,
    #[serde(default, alias = "tailscale_exit_node")]
    pub tailscale_use_exit_node: String,
    #[serde(default)]
    pub tailscale_ephemeral: bool,
    #[serde(default)]
    pub tailscale_exit_node_allow_lan_access: bool,
    #[serde(default = "default_true")]
    pub tailscale_accept_routes: bool,
    #[serde(default)]
    pub tailscale_advertise_routes: Vec<String>,
    #[serde(default)]
    pub tailscale_advertise_exit_node: bool,
    #[serde(default = "default_true")]
    pub tailscale_accept_dns: bool,
    #[serde(default = "default_true")]
    pub tailscale_accept_default_resolvers: bool,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub tailscale_relay_server_port: String,
    #[serde(default)]
    pub tailscale_relay_server_static_endpoints: Vec<String>,
    #[serde(default)]
    pub tailscale_system_interface: bool,
    #[serde(default)]
    pub tailscale_system_interface_name: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub tailscale_system_interface_mtu: String,
    #[serde(default)]
    pub tailscale_udp_timeout: String,

    // Provider-specific inline configuration (Desync 2.0, Zapret2, Zapret, ByeDPI, WDTT, OlcRTC, FPTN, AWG, Hosts)
    #[serde(default)]
    pub desync_preset: String,
    #[serde(default)]
    pub desync_mode: String,
    #[serde(default)]
    pub desync_fooling: String,
    #[serde(default = "default_true")]
    pub desync_auto_tune: bool,
    #[serde(default)]
    pub desync_split_pos: String,
    #[serde(default)]
    pub desync_fake_ttl: u8,
    #[serde(default)]
    pub desync_fake_sni: String,
    #[serde(default)]
    pub desync_repeats: u8,
    #[serde(default)]
    pub desync_split_delay_ms: u32,
    #[serde(default)]
    pub desync_tlsrec_first: bool,
    #[serde(default)]
    pub desync_seqovl: u16,
    #[serde(default)]
    pub desync_syndata: bool,
    #[serde(default)]
    pub desync_wsize: u32,
    #[serde(default)]
    pub desync_ipfrag: bool,
    #[serde(default = "default_true")]
    pub desync_udp_fake: bool,
    #[serde(default)]
    pub desync_udp_repeats: u8,
    #[serde(default)]
    pub desync_udp_fake_ttl: u8,
    #[serde(default)]
    pub desync_udp_fake_payload: String,
    #[serde(default)]
    pub desync_udp_out_range: String,
    #[serde(default)]
    pub desync_udp_keep_socket: String,
    #[serde(default)]
    pub desync_udplen: u16,
    #[serde(default)]
    pub desync_host_fake: bool,
    #[serde(default)]
    pub desync_wscale: Option<u8>,
    #[serde(default)]
    pub desync_sni_pool: Vec<String>,
    #[serde(default)]
    pub desync_fake_payload: String,
    #[serde(default)]
    pub desync_fake_tls: String,
    #[serde(default)]
    pub desync_opts: String,
    #[serde(default)]
    pub nfqws2_opt: String,
    #[serde(default)]
    pub nfqws_opt: String,
    #[serde(default)]
    pub byedpi_cmd_opts: String,
    #[serde(default)]
    pub warp_flow_uri: String,
    #[serde(default)]
    pub warp_flow_mode: String,
    #[serde(default)]
    pub warp_flow_workers: String,
    #[serde(default)]
    pub warp_flow_mtu: String,
    #[serde(default)]
    pub warp_flow_subscription_links: Vec<String>,
    #[serde(default)]
    pub olcrtc_provider: String,
    #[serde(default)]
    pub olcrtc_transport: String,
    #[serde(default)]
    pub olcrtc_room_id: String,
    #[serde(default)]
    pub olcrtc_crypto_key: String,
    #[serde(default)]
    pub olcrtc_socks_port: String,
    #[serde(default)]
    pub olcrtc_subscription_links: Vec<String>,
    #[serde(default)]
    pub fptn_access_token: String,
    #[serde(default)]
    pub fptn_sni: String,
    #[serde(default)]
    pub fptn_bypass_method: String,
    #[serde(default)]
    pub fptn_preferred_server: String,
    #[serde(default)]
    pub dns_hosts: String,
    #[serde(default)]
    pub hosts_list_urls: Vec<String>,
    #[serde(default)]
    pub hosts_list_disabled: Vec<String>,
    /// CSQTT / WDTT v3
    #[serde(default)]
    pub warp_flow_device_id: String,
    #[serde(default)]
    pub wdtt_native: bool,
    #[serde(default)]
    pub wdtt_workers: u16,
    #[serde(default)]
    pub wdtt_mtu: u16,
    #[serde(default)]
    pub csqtt_server: String,
    #[serde(default)]
    pub csqtt_server_port: u16,
    #[serde(default)]
    pub csqtt_password: String,
    #[serde(default)]
    pub csqtt_mode: String,
    #[serde(default)]
    pub csqtt_obfs: String,
    #[serde(default)]
    pub csqtt_raw_port: u16,
    #[serde(default)]
    pub csqtt_wg_port: u16,
    #[serde(default)]
    pub csqtt_local_port: u16,
    #[serde(default)]
    pub csqtt_hashes: Vec<String>,
    #[serde(default)]
    pub csqtt_workers: u16,
    #[serde(default)]
    pub csqtt_turn_transport: String,
    #[serde(default)]
    pub csqtt_turn_server: String,
    #[serde(default)]
    pub csqtt_turn_urls: Vec<String>,
    #[serde(default)]
    pub csqtt_turn_username: String,
    #[serde(default)]
    pub csqtt_turn_password: String,
    #[serde(default)]
    pub csqtt_vk_auth_mode: String,
    #[serde(default)]
    pub csqtt_vk_cookie: String,
    #[serde(default)]
    pub csqtt_vk_client_ids: Vec<String>,
    #[serde(default)]
    pub csqtt_mtu: u16,
    #[serde(default)]
    pub csqtt_device_id: String,
    #[serde(default)]
    pub csqtt_uri: String,
    #[serde(default)]
    pub csqtt_chunk1: bool,
    #[serde(default)]
    pub csqtt_wg_private_key: String,
    #[serde(default)]
    pub csqtt_wg_peer_public_key: String,
    #[serde(default)]
    pub csqtt_wg_address: String,
    #[serde(default)]
    pub hosts_list_auto_update: bool,
    #[serde(default)]
    pub hosts_list_update_interval: String,
    /// Section IPv6 handling: `""` / `"auto"` / `"true"` / `"false"` (or `"1"` / `"0"`).
    #[serde(default)]
    pub ipv6_support: String,
    #[serde(default)]
    pub source_macs: Vec<String>,
    #[serde(default)]
    pub source_policies: Vec<String>,
    #[allow(dead_code)]
    #[serde(default, skip)]
    pub resolved_policy_macs: Vec<String>,
    #[allow(dead_code)]
    #[serde(default, skip)]
    pub unresolved_source_policies: Vec<String>,
    #[serde(default)]
    pub source_hostnames: Vec<String>,
    #[serde(default)]
    pub override_address: String,
    #[serde(default)]
    pub override_port: u16,
    #[serde(default)]
    pub udp_timeout: String,
    #[serde(default)]
    pub clash_modes: Vec<String>,
    #[serde(default)]
    pub dns_domains: Vec<String>,
    #[serde(default)]
    pub mode_overrides: Vec<SectionModeOverride>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TrafficCondition {
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, alias = "label")]
    pub name: String,
    /// `atomic`, `all`, `any`, or `not`
    #[serde(default, alias = "operator")]
    pub condition_type: String,
    #[serde(default, alias = "members")]
    pub children: Vec<String>,
    #[serde(default)]
    pub community_lists: Vec<String>,
    #[serde(default = "default_true")]
    pub community_subnets: bool,
    #[serde(default)]
    pub domains: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domains_raw: Option<String>,
    #[serde(default)]
    pub user_domains: Vec<String>,
    #[serde(default, alias = "excluded_domains")]
    pub exclude_domains: Vec<String>,
    #[serde(default, alias = "ip_cidrs")]
    pub user_subnets: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_subnets_raw: Option<String>,
    #[serde(default)]
    pub exclude_subnets: Vec<String>,
    #[serde(default)]
    pub asn_list: Vec<String>,
    #[serde(default)]
    pub remote_domain_lists: Vec<String>,
    #[serde(default)]
    pub remote_subnet_lists: Vec<String>,
    #[serde(default)]
    pub geoip_codes: Vec<String>,
    #[serde(default)]
    pub geoip_mode: String,
    #[serde(default)]
    pub geosite_codes: Vec<String>,
    #[serde(default)]
    pub client_ips: Vec<String>,
    #[serde(default)]
    pub exclude_client_ips: Vec<String>,
    #[serde(default)]
    pub ports: Vec<String>,
    #[serde(default)]
    pub source_ports: Vec<String>,
    #[serde(default)]
    pub exclude_ports: Vec<String>,
    #[serde(default)]
    pub l4_proto: String,
    #[serde(default)]
    pub protocol: Vec<String>,
    #[serde(default)]
    pub excluded_protocol: Vec<String>,
    #[serde(default)]
    pub dscp: Vec<String>,
    /// Optional `time_window` schedule (e.g. `22:00-08:00` or `mon,tue,wed,thu,fri 09:00-18:00`).
    #[serde(default)]
    pub time_window: String,
    #[serde(default)]
    pub expression: String,
    #[serde(default)]
    pub invert: bool,
    #[serde(default)]
    pub rule_set: Vec<String>,
    #[serde(default)]
    pub rule_set_with_subnets: Vec<String>,
    #[serde(default)]
    pub domain_ip_lists: Vec<String>,
    #[serde(default)]
    pub fully_routed_ips: Vec<String>,
    #[serde(default)]
    pub source_macs: Vec<String>,
    #[serde(default)]
    pub source_policies: Vec<String>,
    #[allow(dead_code)]
    #[serde(default, skip)]
    pub resolved_policy_macs: Vec<String>,
    #[allow(dead_code)]
    #[serde(default, skip)]
    pub unresolved_source_policies: Vec<String>,
    #[serde(default)]
    pub source_hostnames: Vec<String>,
    #[serde(default)]
    pub source_inbounds: Vec<String>,
    #[serde(default)]
    pub override_address: String,
    #[serde(default)]
    pub override_port: u16,
    #[serde(default)]
    pub udp_timeout: String,
    #[serde(default)]
    pub clash_modes: Vec<String>,
    #[serde(default)]
    pub use_inline_ruleset: bool,
}

impl TrafficCondition {
    /// Returns `true` when this condition combines other conditions (`all` / `any` / `not` /
    /// legacy `composite`, or has non-empty `children` / `expression`) rather than being a plain
    /// atomic predicate.
    pub fn is_composite(&self) -> bool {
        let ctype = self.condition_type.trim().to_ascii_lowercase();
        matches!(
            ctype.as_str(),
            "all" | "any" | "not" | "composite" | "and" | "or"
        ) || self.children.iter().any(|c| !c.trim().is_empty())
            || !self.expression.trim().is_empty()
    }

    /// Union of `source_macs` and `resolved_policy_macs`, normalized to lowercase and
    /// deduplicated (invalid/bogus entries dropped).
    #[allow(dead_code)]
    pub fn effective_source_macs(&self) -> Vec<String> {
        collect_normalized_lladdrs(
            self.source_macs
                .iter()
                .chain(self.resolved_policy_macs.iter()),
        )
    }

    /// Fail-closed: source policies were requested but none resolved to MACs, or some remain
    /// unresolved.
    #[allow(dead_code)]
    pub fn source_scope_failed_closed(&self) -> bool {
        !self.source_policies.is_empty()
            && (self.resolved_policy_macs.is_empty() || !self.unresolved_source_policies.is_empty())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ParsedProxyNode {
    pub tag: String,
    pub protocol: String,
    pub server: String,
    pub server_port: u16,
    #[serde(default)]
    pub country: String,
    #[serde(default)]
    pub raw_uri: String,
    pub outbound_json: Value,
}

fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}

fn is_false_bool(v: &bool) -> bool {
    !*v
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AmneziaPremiumLocation {
    #[serde(default)]
    pub country_code: String,
    #[serde(default)]
    pub country_name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protocols: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AmneziaPremiumMeta {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub api_endpoint: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub service_type: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub subscription_status: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub end_date: String,
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub expire_unix: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_device_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_device_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locations: Vec<AmneziaPremiumLocation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub active_countries: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_error: String,
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub last_sync_unix: i64,
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub rate_limited_until_unix: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OutboundSource {
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub name: String,
    /// `subscription`, `proxy_links`, `amnezia_config`, `amnezia_premium`, `awg`, `wireguard`, `warp`, `warp_auto`, `fptn`,
    /// `openvpn`, `anytls`, `naive`, `mieru`, `snell`, `masque`, `openconnect`,
    /// `shadowtls`, `trusttunnel`, `tewfai`, `desync`, `zapret2`, `zapret`, `byedpi`,
    /// `tor`, `tailscale`, `interface`, `custom_json`, `mtproto`
    pub source_type: String,
    #[serde(default)]
    pub subscription_urls: Vec<String>,
    #[serde(default)]
    pub merged_subscription_ids: Vec<String>,
    #[serde(default)]
    pub subscription_update_interval: String,
    #[serde(default)]
    pub subscription_update_jitter: String,
    #[serde(default)]
    pub subscription_engine: String,
    #[serde(default)]
    pub subscription_insecure: bool,
    #[serde(default)]
    pub sub_title: String,
    #[serde(default)]
    pub sub_support_url: String,
    #[serde(default)]
    pub sub_web_page_url: String,
    #[serde(default)]
    pub sub_announce: String,
    #[serde(default)]
    pub proxy_links: Vec<String>,
    #[serde(default)]
    pub outbound_jsons: Vec<String>,
    #[serde(default)]
    pub custom_json: String,
    #[serde(default)]
    pub interface_name: String,

    /// Shared direct protocol endpoint fields
    #[serde(default)]
    pub server: String,
    #[serde(default)]
    pub server_port: u16,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub psk: String,
    #[serde(default)]
    pub uuid: String,
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub flow: String,
    #[serde(default)]
    pub transport: String,
    #[serde(default)]
    pub transport_path: String,
    #[serde(default)]
    pub transport_host: String,
    #[serde(default)]
    pub plugin: String,
    #[serde(default)]
    pub plugin_opts: String,
    #[serde(default)]
    pub kcp_header_type: String,
    #[serde(default)]
    pub kcp_seed: String,
    #[serde(default)]
    pub kcp_mtu: u16,
    #[serde(default)]
    pub kcp_tti: u16,
    #[serde(default)]
    pub kcp_uplink_capacity: u32,
    #[serde(default)]
    pub kcp_downlink_capacity: u32,
    #[serde(default)]
    pub kcp_congestion: bool,
    #[serde(default)]
    pub kcp_read_buffer_size: u16,
    #[serde(default)]
    pub kcp_write_buffer_size: u16,
    #[serde(default)]
    pub kcp_raw: bool,
    #[serde(default)]
    pub reality_public_key: String,
    #[serde(default)]
    pub reality_short_id: String,
    #[serde(default)]
    pub tcp_fast_open: bool,
    #[serde(default)]
    pub multiplex_enabled: bool,
    #[serde(default)]
    pub multiplex_protocol: String,
    #[serde(default)]
    pub multiplex_max_connections: u16,
    #[serde(default)]
    pub multiplex_padding: bool,
    #[serde(default)]
    pub sni: String,
    #[serde(default)]
    pub tls_sni: String,
    #[serde(default)]
    pub insecure: bool,
    #[serde(default)]
    pub tls_insecure: bool,

    /// Amnezia .conf
    #[serde(default)]
    pub amnezia_configs: Vec<String>,
    #[serde(default)]
    pub amnezia_conf_text: String,

    /// Native `tachyon-core` Desync settings (`adaptive`, `auto`, `tls_split`, `multisplit`, `disorder`, `fake_split`, `custom`).
    #[serde(default)]
    pub desync_preset: String,
    /// `auto_tune` is enabled only when `desync_preset` is `adaptive`/`auto` or explicitly requested.
    #[serde(default)]
    pub desync_auto_tune: bool,
    #[serde(default)]
    pub desync_fake_sni: String,
    #[serde(default)]
    pub desync_sni_pool: Vec<String>,
    #[serde(default)]
    pub desync_split_pos: String,
    #[serde(default)]
    pub desync_ttl: u8,
    #[serde(default)]
    pub desync_fooling: String,
    #[serde(default)]
    pub desync_quic_fake: bool,
    #[serde(default)]
    pub desync_mode: String,
    #[serde(default)]
    pub desync_repeats: u8,
    #[serde(default)]
    pub desync_split_delay_ms: u16,
    #[serde(default)]
    pub desync_tlsrec_first: bool,
    #[serde(default)]
    pub desync_seqovl: u16,
    #[serde(default)]
    pub desync_syndata: bool,
    #[serde(default)]
    pub desync_wsize: u16,
    #[serde(default)]
    pub desync_ipfrag: bool,
    #[serde(default)]
    pub desync_udplen: u16,
    #[serde(default)]
    pub desync_udp_repeats: u8,
    #[serde(default)]
    pub desync_udp_fake_ttl: u8,
    #[serde(default)]
    pub desync_udp_fake_payload: String,
    #[serde(default)]
    pub desync_udp_out_range: String,
    #[serde(default)]
    pub desync_udp_keep_socket: String,
    #[serde(default)]
    pub desync_host_fake: bool,
    #[serde(default)]
    pub desync_wscale: Option<u8>,
    #[serde(default)]
    pub desync_fake_payload: String,
    #[serde(default)]
    pub desync_fake_tls: String,
    #[serde(default)]
    pub desync_opts: String,

    /// WireGuard / AmneziaWG client & UDP port hopping parameters.
    #[serde(default)]
    pub wg_endpoint: String,
    #[serde(default)]
    pub wg_private_key: String,
    #[serde(default)]
    pub wg_peer_public_key: String,
    #[serde(default)]
    pub wg_preshared_key: String,
    #[serde(default, deserialize_with = "deserialize_string_or_string_list")]
    pub wg_local_address: String,
    #[serde(default, alias = "awg_reserved")]
    pub wg_reserved: String,
    #[serde(default)]
    pub wg_mtu: u16,
    #[serde(default)]
    pub awg_version: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_keepalive: String,
    #[serde(default)]
    pub awg_jc: u16,
    #[serde(default)]
    pub awg_jmin: u16,
    #[serde(default)]
    pub awg_jmax: u16,
    #[serde(default)]
    pub awg_s1: u16,
    #[serde(default)]
    pub awg_s2: u16,
    #[serde(default)]
    pub awg_s3: u16,
    #[serde(default)]
    pub awg_s4: u16,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_h1: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_h2: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_h3: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_h4: String,
    #[serde(default)]
    pub awg_i1: String,
    #[serde(default)]
    pub awg_i2: String,
    #[serde(default)]
    pub awg_i3: String,
    #[serde(default)]
    pub awg_i4: String,
    #[serde(default)]
    pub awg_i5: String,
    #[serde(default)]
    pub awg_j1: String,
    #[serde(default)]
    pub awg_j2: String,
    #[serde(default)]
    pub awg_j3: String,
    #[serde(default)]
    pub awg_itime: u32,
    #[serde(default)]
    pub awg_header_protection_key: String,
    #[serde(default)]
    pub awg_content_padding_addition: String,
    #[serde(default)]
    pub awg_random_trailers: bool,
    #[serde(default)]
    pub awg_disable_cookies: bool,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_rekey_after_time: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_rekey_timeout: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_reject_after_time: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_keepalive_timeout: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_max_handshake_attempts: String,
    #[serde(default)]
    pub server_ports: Vec<String>,
    #[serde(default)]
    pub hop_interval: String,
    #[serde(default)]
    pub hop_interval_max: String,

    /// Cloudflare WARP / MASQUE parameters.
    #[serde(default)]
    pub warp_device_id: String,
    #[serde(default)]
    pub warp_access_token: String,
    #[serde(
        default,
        skip_serializing_if = "String::is_empty",
        deserialize_with = "deserialize_string_or_string_list"
    )]
    pub warp_local_address: String,
    #[serde(default)]
    pub warp_ipv4: String,
    #[serde(default)]
    pub warp_ipv6: String,
    #[serde(default)]
    pub warp_private_key: String,
    #[serde(default)]
    pub warp_peer_public_key: String,
    #[serde(default)]
    pub warp_server: String,
    #[serde(default)]
    pub warp_server_port: u16,
    #[serde(default)]
    pub warp_reserved: String,
    #[serde(default)]
    pub warp_mtu: u16,
    #[serde(default)]
    pub warp_fake_packets: String,
    #[serde(default)]
    pub warp_fake_packets_size: String,
    #[serde(default)]
    pub warp_fake_packets_delay: String,
    #[serde(default)]
    pub warp_fake_packets_mode: String,

    /// Managed WARP Auto pool & verification parameters.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub warp_auto_protocol: String,
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub warp_auto_count: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warp_auto_interval_mins: Option<u32>,
    #[serde(default, skip_serializing_if = "is_false_bool")]
    pub warp_auto_replace_degraded: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub warp_auto_scanner: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_sni: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_u16_from_str_or_num"
    )]
    pub warp_auto_awg_jc: Option<u16>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_u16_from_str_or_num"
    )]
    pub warp_auto_awg_jmin: Option<u16>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_u16_from_str_or_num"
    )]
    pub warp_auto_awg_jmax: Option<u16>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_u16_from_str_or_num"
    )]
    pub warp_auto_awg_s1: Option<u16>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_u16_from_str_or_num"
    )]
    pub warp_auto_awg_s2: Option<u16>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_u16_from_str_or_num"
    )]
    pub warp_auto_awg_s3: Option<u16>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_u16_from_str_or_num"
    )]
    pub warp_auto_awg_s4: Option<u16>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_awg_h1: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_awg_h2: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_awg_h3: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_awg_h4: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_u16_from_str_or_num"
    )]
    pub warp_auto_awg_mtu: Option<u16>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_awg_j1: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_awg_j2: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_awg_j3: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_awg_i1: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_awg_i2: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_awg_i3: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_awg_i4: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_awg_i5: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warp_auto_custom_targets: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warp_auto_conservative: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warp_auto_pinned_slots: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warp_auto_include_colos: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warp_auto_exclude_colos: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warp_auto_include_colo_countries: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warp_auto_exclude_colo_countries: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warp_auto_include_exit_countries: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warp_auto_exclude_exit_countries: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub warp_auto_min_data_kb: u32,
    #[serde(default, skip_serializing_if = "is_false_bool")]
    pub warp_auto_check_youtube: bool,
    #[serde(default, skip_serializing_if = "is_false_bool")]
    pub warp_auto_check_discord: bool,
    #[serde(default, skip_serializing_if = "is_false_bool")]
    pub warp_auto_check_telegram: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub warp_auto_check_custom_url: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warp_auto_services: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub warp_auto_match_mode: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub warp_auto_resource_tier: String,

    /// FPTN
    #[serde(default)]
    pub fptn_access_token: String,
    #[serde(default)]
    pub fptn_sni: String,
    #[serde(default)]
    pub fptn_bypass_method: String,
    #[serde(default)]
    pub fptn_preferred_server: String,

    /// OpenVPN (15 fields)
    #[serde(default)]
    pub openvpn_proto: String,
    #[serde(default)]
    pub openvpn_cipher: String,
    #[serde(default)]
    pub openvpn_auth: String,
    #[serde(default)]
    pub openvpn_mtu: u16,
    #[serde(default)]
    pub openvpn_ca: String,
    #[serde(default)]
    pub openvpn_cert: String,
    #[serde(default)]
    pub openvpn_key: String,
    #[serde(default)]
    pub openvpn_tls_auth: String,
    #[serde(default)]
    pub openvpn_tls_crypt: String,
    #[serde(default)]
    pub openvpn_key_direction: String,
    #[serde(default)]
    pub openvpn_config: String,

    /// AnyTLS
    #[serde(default)]
    pub anytls_alpn: Vec<String>,
    #[serde(default)]
    pub anytls_idle_session_check_interval: String,
    #[serde(default)]
    pub anytls_idle_session_timeout: String,
    #[serde(default)]
    pub anytls_min_idle_session: u32,

    /// Snell
    #[serde(default)]
    pub snell_version: u8,
    #[serde(default)]
    pub snell_obfs: String,
    #[serde(default)]
    pub snell_obfs_host: String,
    #[serde(default)]
    pub snell_uot: bool,

    /// Mieru
    #[serde(default)]
    pub mieru_transport: String,
    #[serde(default)]
    pub mieru_multiplexing: String,
    #[serde(default)]
    pub mieru_handshake_mode: String,
    #[serde(default)]
    pub mieru_traffic_pattern: String,

    /// NaiveProxy
    #[serde(default)]
    pub naive_quic: bool,
    #[serde(default)]
    pub naive_quic_congestion_control: String,
    #[serde(default)]
    pub naive_insecure_concurrency: u32,
    #[serde(default)]
    pub naive_udp_over_tcp: bool,
    #[serde(default)]
    pub naive_extra_headers: String,

    /// MASQUE
    #[serde(default)]
    pub masque_vhttp: bool,
    #[serde(default)]
    pub masque_vhttp_mode: String,
    #[serde(default)]
    pub masque_profile: String,
    #[serde(default)]
    pub masque_private_key: String,
    #[serde(default)]
    pub masque_public_key: String,
    #[serde(default)]
    pub masque_local_address: String,
    #[serde(default)]
    pub masque_ipv6: String,
    #[serde(default)]
    pub masque_uri: String,
    #[serde(default)]
    pub masque_mtu: u16,
    #[serde(default)]
    pub masque_sni: String,
    #[serde(default)]
    pub masque_configs: Vec<String>,

    /// OpenConnect
    #[serde(default)]
    pub openconnect_protocol: String,
    #[serde(default)]
    pub openconnect_authgroup: String,
    #[serde(default)]
    pub openconnect_servercert: String,
    #[serde(default)]
    pub openconnect_no_dtls: bool,
    #[serde(default)]
    pub openconnect_hip_report: bool,
    /// OpenVPN / OpenConnect split-DNS corporate domains.
    #[serde(default)]
    pub vpn_dns_domains: Vec<String>,
    #[serde(default)]
    pub vpn_disable_default_resolvers: bool,

    /// ShadowTLS
    #[serde(default)]
    pub shadowtls_version: u8,

    /// TrustTunnel
    #[serde(default)]
    pub trusttunnel_quic: bool,
    #[serde(default)]
    pub trusttunnel_health_check: bool,

    /// TewFai
    #[serde(default)]
    pub tewfai_transport: String,
    #[serde(default)]
    pub tewfai_inner_cipher: String,
    #[serde(default)]
    pub tewfai_morph_profile: String,
    #[serde(default)]
    pub tewfai_desync_enabled: bool,

    /// CSQTT / WDTT v3
    #[serde(default)]
    pub csqtt_server: String,
    #[serde(default)]
    pub csqtt_server_port: u16,
    #[serde(default)]
    pub csqtt_password: String,
    #[serde(default)]
    pub csqtt_mode: String,
    #[serde(default)]
    pub csqtt_obfs: String,
    #[serde(default)]
    pub csqtt_raw_port: u16,
    #[serde(default)]
    pub csqtt_wg_port: u16,
    #[serde(default)]
    pub csqtt_local_port: u16,
    #[serde(default)]
    pub csqtt_hashes: Vec<String>,
    #[serde(default)]
    pub csqtt_workers: u16,
    #[serde(default)]
    pub csqtt_turn_transport: String,
    #[serde(default)]
    pub csqtt_turn_server: String,
    #[serde(default)]
    pub csqtt_turn_urls: Vec<String>,
    #[serde(default)]
    pub csqtt_turn_username: String,
    #[serde(default)]
    pub csqtt_turn_password: String,
    #[serde(default)]
    pub csqtt_vk_auth_mode: String,
    #[serde(default)]
    pub csqtt_vk_cookie: String,
    #[serde(default)]
    pub csqtt_vk_client_ids: Vec<String>,
    #[serde(default)]
    pub csqtt_mtu: u16,
    #[serde(default)]
    pub csqtt_device_id: String,
    #[serde(default)]
    pub csqtt_uri: String,
    #[serde(default)]
    pub csqtt_chunk1: bool,
    #[serde(default)]
    pub csqtt_wg_private_key: String,
    #[serde(default)]
    pub csqtt_wg_peer_public_key: String,
    #[serde(default)]
    pub csqtt_wg_address: String,

    /// Tor
    #[serde(default)]
    pub tor_socks_port: u16,
    #[serde(default)]
    pub tor_bridges: Vec<String>,

    /// MTProto `telegram-ws` / `kws` mode.
    #[serde(default)]
    pub mtproto_telegram_ws: bool,
    #[serde(default)]
    pub mtproto_ws_path: String,
    #[serde(default)]
    pub mtproto_ws_fallback: String,
    #[serde(default)]
    pub mtproto_ws_dc_ips: String,
    #[serde(default)]
    pub mtproto_transport: String,

    /// Tailscale native or embedded outbound config.
    #[serde(default)]
    pub tailscale_mode: String,
    #[serde(default)]
    pub tailscale_auth_key: String,
    #[serde(default)]
    pub tailscale_control_url: String,
    #[serde(default)]
    pub tailscale_hostname: String,
    #[serde(default, alias = "tailscale_exit_node")]
    pub tailscale_use_exit_node: String,
    #[serde(default)]
    pub tailscale_ephemeral: bool,
    #[serde(default)]
    pub tailscale_exit_node_allow_lan_access: bool,
    #[serde(default = "default_true")]
    pub tailscale_accept_routes: bool,
    #[serde(default)]
    pub tailscale_advertise_routes: Vec<String>,
    #[serde(default)]
    pub tailscale_advertise_exit_node: bool,
    #[serde(default = "default_true")]
    pub tailscale_accept_dns: bool,
    #[serde(default = "default_true")]
    pub tailscale_accept_default_resolvers: bool,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub tailscale_relay_server_port: String,
    #[serde(default)]
    pub tailscale_relay_server_static_endpoints: Vec<String>,
    #[serde(default)]
    pub tailscale_system_interface: bool,
    #[serde(default)]
    pub tailscale_system_interface_name: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub tailscale_system_interface_mtu: String,
    #[serde(default)]
    pub tailscale_udp_timeout: String,
    #[serde(default)]
    pub fail_policy: String,

    #[serde(default)]
    pub filter_allow_regex: String,
    #[serde(default)]
    pub filter_deny_regex: String,
    #[serde(default)]
    pub subscription_filter_include_keywords: Vec<String>,
    #[serde(default)]
    pub subscription_filter_exclude_keywords: Vec<String>,
    #[serde(default)]
    pub include_countries: Vec<String>,
    #[serde(default)]
    pub exclude_countries: Vec<String>,
    #[serde(default)]
    pub include_protocols: Vec<String>,
    #[serde(default)]
    pub exclude_protocols: Vec<String>,
    #[serde(default = "default_true")]
    pub subscription_update_enabled: bool,
    #[serde(default)]
    pub download_via_proxy_enabled: bool,
    #[serde(default)]
    pub download_via_proxy_section: String,
    #[serde(default = "default_true")]
    pub auto_user_agent: bool,
    #[serde(default)]
    pub user_agent: String,
    #[serde(default = "default_true")]
    pub auto_hwid: bool,
    #[serde(default)]
    pub hwid: String,
    #[serde(default)]
    pub custom_device_headers: bool,
    #[serde(default)]
    pub device_os: String,
    #[serde(default)]
    pub ver_os: String,
    #[serde(default)]
    pub device_model: String,
    #[serde(default)]
    pub device_locale: String,
    #[serde(default)]
    pub app_version: String,
    #[serde(default)]
    pub accept_language: String,
    #[serde(default)]
    pub sub_preferred_user_agent: String,
    #[serde(default)]
    pub show_dashboard_metadata: bool,
    #[serde(default = "default_true")]
    pub include_urltest_groups: bool,
    #[serde(default = "default_true")]
    pub hide_urltest_group_outbounds: bool,
    #[serde(default)]
    pub urltest_idle_timeout: String,
    #[serde(default)]
    pub hide_detour_outbounds: bool,
    #[serde(default)]
    pub tls_fingerprint: String,
    #[serde(default)]
    pub tls_fragment_mode: String,
    #[serde(default)]
    pub tcp_fragment_length: String,
    #[serde(default)]
    pub tcp_fragment_delay: String,
    #[serde(default)]
    pub outbound_detour_enabled: bool,
    #[serde(default)]
    pub outbound_detour_section: String,
    #[serde(default)]
    pub bind_interface: String,
    #[serde(default)]
    pub server_interfaces: Vec<String>,
    #[serde(default)]
    pub domain_resolver_enabled: bool,
    #[serde(default)]
    pub domain_resolver_dns_type: String,
    #[serde(default)]
    pub domain_resolver_dns_server: String,
    #[serde(default)]
    pub prefix_nodes: bool,
    #[serde(default)]
    pub node_prefix: String,
    #[serde(default)]
    pub node_prefix_bg: String,
    #[serde(default)]
    pub node_prefix_color: String,
    #[serde(default)]
    pub nfqws2_opt: String,
    #[serde(default)]
    pub nfqws_opt: String,
    #[serde(default)]
    pub byedpi_cmd_opts: String,
    #[serde(default)]
    pub sub_upload_bytes: u64,
    #[serde(default)]
    pub sub_download_bytes: u64,
    #[serde(default)]
    pub sub_total_bytes: u64,
    #[serde(default)]
    pub sub_expire_unix: i64,
    #[serde(default)]
    pub sub_last_error: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sub_guard_status: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sub_guard_reason: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sub_impacted_sections: Vec<String>,
    #[serde(default)]
    pub cached_nodes: Vec<ParsedProxyNode>,
    #[serde(default)]
    pub last_updated_unix: i64,
    #[serde(default)]
    pub hidden: bool,

    /// Amnezia Premium Gateway subscription parameters & device credentials.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub amnezia_premium_key: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub amnezia_premium_endpoint: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub amnezia_premium_public_key: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub amnezia_premium_protocol: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub amnezia_premium_countries: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub amnezia_device_uuid: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub amnezia_wg_privkey: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub amnezia_xray_uuid: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amnezia_premium_meta: Option<Box<AmneziaPremiumMeta>>,
}

pub(crate) fn subscription_fetch_settings_changed(
    prev: &OutboundSource,
    cur: &OutboundSource,
) -> bool {
    fn norm_urls(src: &OutboundSource) -> impl Iterator<Item = &str> {
        src.subscription_urls
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
    }
    norm_urls(prev).ne(norm_urls(cur))
        || prev.subscription_insecure != cur.subscription_insecure
        || prev.download_via_proxy_enabled != cur.download_via_proxy_enabled
        || prev.download_via_proxy_section.trim() != cur.download_via_proxy_section.trim()
        || prev.auto_user_agent != cur.auto_user_agent
        || prev.user_agent.trim() != cur.user_agent.trim()
        || prev.auto_hwid != cur.auto_hwid
        || prev.hwid.trim() != cur.hwid.trim()
        || prev.custom_device_headers != cur.custom_device_headers
        || prev.device_os.trim() != cur.device_os.trim()
        || prev.ver_os.trim() != cur.ver_os.trim()
        || prev.device_model.trim() != cur.device_model.trim()
        || prev.device_locale.trim() != cur.device_locale.trim()
        || prev.app_version.trim() != cur.app_version.trim()
        || prev.accept_language.trim() != cur.accept_language.trim()
        || prev.amnezia_premium_protocol.trim() != cur.amnezia_premium_protocol.trim()
        || prev.amnezia_premium_countries != cur.amnezia_premium_countries
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PriorityLevelConfig {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub direct: bool,
    /// `include`, `exclude`, `mixed`, or `all_remaining`
    #[serde(default)]
    pub filter_mode: String,
    #[serde(default)]
    pub include_countries: Vec<String>,
    #[serde(default)]
    pub exclude_countries: Vec<String>,
    #[serde(default)]
    pub include_servers: Vec<String>,
    #[serde(default)]
    pub exclude_servers: Vec<String>,
    #[serde(default)]
    pub include_regex: String,
    #[serde(default)]
    pub exclude_regex: String,
}

fn default_balancer_interrupt_exist_connections(balancer_type: &str, mode: &str) -> bool {
    let btype = balancer_type.trim();
    if btype.eq_ignore_ascii_case("urltest") {
        let bmode = mode.trim().to_ascii_lowercase();
        !matches!(
            bmode.as_str(),
            "stability"
                | "sticky"
                | "least_load"
                | "weighted"
                | "hedged"
                | "throughput"
                | "round_robin"
        )
    } else {
        true
    }
}

/// Policy-only balancer configuration.
/// Per architectural invariant, candidate outbounds/subscriptions/groups are NEVER stored in the
/// balancer itself — they are always resolved from the `RoutingSection` referencing this balancer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BalancerConfig {
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, alias = "label")]
    pub name: String,
    /// `urltest` or `priority`
    #[serde(default)]
    pub balancer_type: String,
    /// `least_test`, `stability`, `sticky`, `round_robin`, `least_load`, `weighted`, `passive`, `priority`, `hedged`, `throughput`, `quota`, `failover`
    #[serde(default)]
    pub mode: String,
    #[serde(default = "default_latency_url", alias = "probe_url")]
    pub testing_url: String,
    #[serde(default)]
    pub testing_urls: Vec<String>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "deserialize_expected_status_by_url"
    )]
    pub expected_status_by_url: BTreeMap<String, Vec<u16>>,
    #[serde(default)]
    pub multi_url_strategy: String,
    /// Probe interval in seconds (default 180).
    #[serde(default, alias = "interval_secs")]
    pub check_interval: u32,
    #[serde(default)]
    pub check_interval_jitter: u32,
    #[serde(default)]
    pub urltest_active_check_interval: String,
    #[serde(default)]
    pub idle_timeout: String,
    /// Latency tolerance in ms (default 50 when omitted).
    #[serde(default = "default_balancer_tolerance", alias = "tolerance_ms")]
    pub tolerance: u32,
    #[serde(default, alias = "sticky_hash_field")]
    pub sticky_hash: String,
    #[serde(default)]
    pub quota_mib: u64,
    #[serde(default)]
    pub fallback_section: String,
    #[serde(default)]
    pub balancer_pool: Vec<String>,
    #[serde(default = "default_true")]
    pub passive_check: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_bool_from_str_or_bool"
    )]
    pub early_abort: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_u32_from_str_or_num")]
    pub early_abort_threshold: u32,
    #[serde(default)]
    pub early_abort_quarantine: String,
    #[serde(default)]
    pub interrupt_exist_connections: bool,
    #[serde(default)]
    pub health_urls: Vec<String>,
    #[serde(default)]
    pub active_check_interval: String,
    #[serde(default)]
    pub check_timeout: String,
    #[serde(default)]
    pub recovery_check_interval: String,
    #[serde(default)]
    pub pick_fastest: bool,
    #[serde(default)]
    pub switch_to_faster_same_priority: bool,
    #[serde(default)]
    pub fastest_check_interval: String,
    #[serde(default)]
    pub outbound_group_levels: Vec<String>,
    #[serde(default)]
    pub priority_levels: Vec<PriorityLevelConfig>,
    #[serde(default)]
    pub filter_mode: String,
    #[serde(
        default = "default_true",
        deserialize_with = "deserialize_bool_from_str_or_bool"
    )]
    pub detect_server_country: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detect_server_country_mode: String,
    #[serde(default)]
    pub pin_dashboard: bool,
    #[serde(default)]
    pub include_proxy_parameters: bool,
    #[serde(default)]
    pub exclude_proxy_parameters: bool,
    #[serde(default)]
    pub include_prefixes: Vec<String>,
    #[serde(default)]
    pub include_country_flags: Vec<String>,
    #[serde(default)]
    pub include_servers: Vec<String>,
    #[serde(default)]
    pub include_regex: Vec<String>,
    #[serde(default)]
    pub include_name_regex: String,
    #[serde(default)]
    pub include_protocols: Vec<String>,
    #[serde(default)]
    pub include_transports: Vec<String>,
    #[serde(default)]
    pub include_security_types: Vec<String>,
    #[serde(default)]
    pub include_ports: Vec<String>,
    #[serde(default)]
    pub exclude_prefixes: Vec<String>,
    #[serde(default)]
    pub exclude_country_flags: Vec<String>,
    #[serde(default)]
    pub exclude_servers: Vec<String>,
    #[serde(default)]
    pub exclude_regex: Vec<String>,
    #[serde(default)]
    pub exclude_name_regex: String,
    #[serde(default)]
    pub exclude_protocols: Vec<String>,
    #[serde(default)]
    pub exclude_transports: Vec<String>,
    #[serde(default)]
    pub exclude_security_types: Vec<String>,
    #[serde(default)]
    pub exclude_ports: Vec<String>,
}

impl BalancerConfig {
    pub fn effective_detect_server_country(&self) -> String {
        if !self.detect_server_country {
            "none".to_string()
        } else {
            self.detect_server_country_mode.trim().to_string()
        }
    }
}

impl Default for BalancerConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            enabled: false,
            name: String::new(),
            balancer_type: String::new(),
            mode: String::new(),
            testing_url: String::new(),
            testing_urls: Vec::new(),
            expected_status_by_url: BTreeMap::new(),
            multi_url_strategy: String::new(),
            check_interval: 0,
            check_interval_jitter: 0,
            urltest_active_check_interval: String::new(),
            idle_timeout: String::new(),
            tolerance: default_balancer_tolerance(),
            sticky_hash: String::new(),
            quota_mib: 0,
            fallback_section: String::new(),
            balancer_pool: Vec::new(),
            passive_check: true,
            early_abort: None,
            early_abort_threshold: 0,
            early_abort_quarantine: String::new(),
            interrupt_exist_connections: false,
            health_urls: Vec::new(),
            active_check_interval: String::new(),
            check_timeout: String::new(),
            recovery_check_interval: String::new(),
            pick_fastest: false,
            switch_to_faster_same_priority: false,
            fastest_check_interval: String::new(),
            outbound_group_levels: Vec::new(),
            priority_levels: Vec::new(),
            filter_mode: String::new(),
            detect_server_country: true,
            detect_server_country_mode: String::new(),
            pin_dashboard: false,
            include_proxy_parameters: false,
            exclude_proxy_parameters: false,
            include_prefixes: Vec::new(),
            include_country_flags: Vec::new(),
            include_servers: Vec::new(),
            include_regex: Vec::new(),
            include_name_regex: String::new(),
            include_protocols: Vec::new(),
            include_transports: Vec::new(),
            include_security_types: Vec::new(),
            include_ports: Vec::new(),
            exclude_prefixes: Vec::new(),
            exclude_country_flags: Vec::new(),
            exclude_servers: Vec::new(),
            exclude_regex: Vec::new(),
            exclude_name_regex: String::new(),
            exclude_protocols: Vec::new(),
            exclude_transports: Vec::new(),
            exclude_security_types: Vec::new(),
            exclude_ports: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboundGroup {
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, alias = "display_name")]
    pub name: String,
    #[serde(default)]
    pub primary_refs: Vec<String>,
    #[serde(default)]
    pub backup_refs: Vec<String>,
    /// `block`, `direct`, or `last_alive`
    #[serde(default)]
    pub fail_policy: String,
    /// Outbound group filter modal fields (22 fields)
    #[serde(default)]
    pub source_refs: Vec<String>,
    #[serde(default)]
    pub filter_mode: String,
    #[serde(
        default = "default_true",
        deserialize_with = "deserialize_bool_from_str_or_bool"
    )]
    pub detect_server_country: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detect_server_country_mode: String,
    #[serde(default)]
    pub include_proxy_parameters: bool,
    #[serde(default)]
    pub exclude_proxy_parameters: bool,
    #[serde(default)]
    pub include_prefixes: Vec<String>,
    #[serde(default)]
    pub include_country_flags: Vec<String>,
    #[serde(default)]
    pub include_servers: Vec<String>,
    #[serde(default)]
    pub include_regex: Vec<String>,
    #[serde(default)]
    pub include_name_regex: String,
    #[serde(default)]
    pub include_protocols: Vec<String>,
    #[serde(default)]
    pub include_transports: Vec<String>,
    #[serde(default)]
    pub include_security_types: Vec<String>,
    #[serde(default)]
    pub include_ports: Vec<String>,
    #[serde(default)]
    pub exclude_prefixes: Vec<String>,
    #[serde(default)]
    pub exclude_country_flags: Vec<String>,
    #[serde(default)]
    pub exclude_servers: Vec<String>,
    #[serde(default)]
    pub exclude_regex: Vec<String>,
    #[serde(default)]
    pub exclude_name_regex: String,
    #[serde(default)]
    pub exclude_protocols: Vec<String>,
    #[serde(default)]
    pub exclude_transports: Vec<String>,
    #[serde(default)]
    pub exclude_security_types: Vec<String>,
    #[serde(default)]
    pub exclude_ports: Vec<String>,
}

impl OutboundGroup {
    pub fn effective_detect_server_country(&self) -> String {
        if !self.detect_server_country {
            "none".to_string()
        } else {
            self.detect_server_country_mode.trim().to_string()
        }
    }
}

impl Default for OutboundGroup {
    fn default() -> Self {
        Self {
            id: String::new(),
            enabled: false,
            name: String::new(),
            primary_refs: Vec::new(),
            backup_refs: Vec::new(),
            fail_policy: String::new(),
            source_refs: Vec::new(),
            filter_mode: String::new(),
            detect_server_country: true,
            detect_server_country_mode: String::new(),
            include_proxy_parameters: false,
            exclude_proxy_parameters: false,
            include_prefixes: Vec::new(),
            include_country_flags: Vec::new(),
            include_servers: Vec::new(),
            include_regex: Vec::new(),
            include_name_regex: String::new(),
            include_protocols: Vec::new(),
            include_transports: Vec::new(),
            include_security_types: Vec::new(),
            include_ports: Vec::new(),
            exclude_prefixes: Vec::new(),
            exclude_country_flags: Vec::new(),
            exclude_servers: Vec::new(),
            exclude_regex: Vec::new(),
            exclude_name_regex: String::new(),
            exclude_protocols: Vec::new(),
            exclude_transports: Vec::new(),
            exclude_security_types: Vec::new(),
            exclude_ports: Vec::new(),
        }
    }
}

#[cfg(feature = "server-inbounds")]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InboundClient {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub uuid: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub flow: String,
    #[serde(default)]
    pub sub_id: String,
    #[serde(default)]
    pub up: u64,
    #[serde(default)]
    pub down: u64,
    #[serde(default)]
    pub total_limit_bytes: u64,
    #[serde(default)]
    pub expiry_time: i64,
    #[serde(default)]
    pub ip_limit: u32,
    #[serde(default)]
    pub wg_public_key: String,
    #[serde(default)]
    pub wg_private_key: String,
    #[serde(default)]
    pub wg_client_ip: String,
}

#[cfg(feature = "server-inbounds")]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InboundServer {
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, alias = "name")]
    pub label: String,
    #[serde(default, alias = "server_country")]
    pub country: String,
    /// `vless`, `vmess`, `shadowsocks`, `trojan`, `hysteria2`, `tuic`, `anytls`, `shadowtls`,
    /// `naive`, `mieru`, `snell`, `tewfai`, `masque`, `trusttunnel`, `mtproto`, `openconnect`,
    /// `fptn`, `wireguard`, `awg`, `tailscale`, `mixed`, `socks`, `http`, `json_inbound`
    #[serde(default)]
    pub protocol: String,
    #[serde(default)]
    pub listen: String,
    #[serde(default)]
    pub listen_port: u16,
    #[serde(default)]
    pub listen_port_range: String,
    #[serde(default)]
    pub public_host: String,
    #[serde(default, alias = "external_port")]
    pub public_port: u16,
    #[serde(default = "default_true")]
    pub open_firewall_port: bool,
    #[serde(default, alias = "reverse_proxy")]
    pub behind_reverse_proxy: bool,
    /// `rules`, `direct`, or `section`
    #[serde(default)]
    pub routing_mode: String,
    #[serde(default)]
    pub routing_section: String,
    #[serde(default)]
    pub security: String,
    #[serde(default, alias = "client_uuid")]
    pub server_uuid: String,
    #[serde(default)]
    pub server_username: String,
    #[serde(default, alias = "server_password")]
    pub password: String,
    #[serde(default, alias = "ss_method", alias = "shadowsocks_method")]
    pub method: String,
    #[serde(default)]
    pub vmess_alter_id: u16,
    #[serde(default)]
    pub socks_auth_enabled: bool,
    #[serde(default)]
    pub vless_flow: String,
    #[serde(default, alias = "tls_domain")]
    pub tls_server_name: String,
    #[serde(default)]
    pub tls_certificate_path: String,
    #[serde(default)]
    pub tls_key_path: String,
    #[serde(default)]
    pub tls_alpn: Vec<String>,
    #[serde(default)]
    pub client_fingerprint: String,
    #[serde(default, alias = "reality_sni")]
    pub reality_handshake_server: String,
    #[serde(default)]
    pub reality_handshake_server_port: u16,
    #[serde(default)]
    pub reality_private_key: String,
    #[serde(default)]
    pub reality_public_key: String,
    #[serde(default)]
    pub reality_short_id: String,
    #[serde(default)]
    pub reality_max_time_difference: String,
    #[serde(default)]
    pub transport: String,
    #[serde(default)]
    pub transport_path: String,
    #[serde(default)]
    pub transport_host: String,
    #[serde(default)]
    pub transport_xhttp_mode: String,
    #[serde(default)]
    pub transport_hosts: Vec<String>,
    #[serde(default)]
    pub transport_service_name: String,
    #[serde(default)]
    pub plugin: String,
    #[serde(default)]
    pub plugin_opts: String,
    #[serde(default)]
    pub kcp_header_type: String,
    #[serde(default)]
    pub kcp_seed: String,
    #[serde(default)]
    pub kcp_mtu: u16,
    #[serde(default)]
    pub kcp_tti: u16,
    #[serde(default)]
    pub kcp_uplink_capacity: u32,
    #[serde(default)]
    pub kcp_downlink_capacity: u32,
    #[serde(default)]
    pub kcp_congestion: bool,
    #[serde(default)]
    pub kcp_read_buffer_size: u16,
    #[serde(default)]
    pub kcp_write_buffer_size: u16,
    #[serde(default)]
    pub kcp_raw: bool,

    // Protocol-specific fields (TewFai, Hysteria2, TUIC, AnyTLS, ShadowTLS, Mieru, TrustTunnel, MASQUE, OpenConnect, MTProto, AmneziaWG, Tailscale)
    #[serde(default)]
    pub anytls_padding_scheme: String,
    #[serde(default)]
    pub tewfai_uuid: String,
    #[serde(default)]
    pub tewfai_password: String,
    #[serde(default)]
    pub tewfai_inbound_transport: String,
    #[serde(default)]
    pub tewfai_inner_cipher: String,
    #[serde(default)]
    pub tewfai_shaper_profile: String,
    #[serde(default)]
    pub tewfai_morph_profile: String,
    #[serde(default)]
    pub tewfai_pqc_enabled: bool,
    #[serde(default)]
    pub tewfai_handover_enabled: bool,
    #[serde(default)]
    pub tewfai_fec_enabled: bool,
    #[serde(default)]
    pub tewfai_shaper_enabled: bool,
    #[serde(default)]
    pub tewfai_mtu: u16,
    #[serde(default)]
    pub tewfai_max_streams: u32,
    #[serde(default)]
    pub wdtt_mode: String,
    #[serde(default)]
    pub wdtt_obfs: String,
    #[serde(default)]
    pub wdtt_raw_port: u16,
    #[serde(default)]
    pub wdtt_network: String,
    #[serde(default)]
    pub wdtt_ipv4_pool: String,
    #[serde(default)]
    pub wdtt_raw_ipv4_pool: String,
    #[serde(default)]
    pub wdtt_client_dns: String,
    #[serde(default)]
    pub wdtt_mtu: u16,
    #[serde(default)]
    pub hysteria2_obfs_type: String,
    #[serde(default)]
    pub hysteria2_obfs_password: String,
    #[serde(default)]
    pub hysteria2_up_mbps: u64,
    #[serde(default)]
    pub hysteria2_down_mbps: u64,
    #[serde(default)]
    pub tuic_congestion_control: String,
    #[serde(default)]
    pub shadowtls_handshake_server: String,
    #[serde(default)]
    pub shadowtls_handshake_server_port: u16,
    #[serde(default)]
    pub shadowtls_version: u8,
    #[serde(default)]
    pub shadowtls_detour: String,
    #[serde(default)]
    pub mieru_transport: String,
    #[serde(default)]
    pub trusttunnel_quic: bool,
    #[serde(default)]
    pub masque_ipv4_pool: String,
    #[serde(default)]
    pub masque_ipv6_pool: String,
    #[serde(default)]
    pub masque_mtu: u16,
    #[serde(default)]
    pub openconnect_cookie: String,
    #[serde(default)]
    pub openconnect_flavor: String,
    #[serde(default)]
    pub openconnect_user_agent: String,
    #[serde(default)]
    pub openconnect_local_hostname: String,
    #[serde(default)]
    pub openconnect_urlpath: String,
    #[serde(default)]
    pub openconnect_address: String,
    #[serde(default)]
    pub openconnect_mtu: u16,
    #[serde(default)]
    pub openconnect_ip: bool,
    #[serde(default)]
    pub openconnect_esp: bool,
    #[serde(default)]
    pub openconnect_dtls: bool,
    #[serde(default)]
    pub mtproto_secret: String,
    #[serde(default, alias = "adtag")]
    pub mtproto_adtag: String,
    #[serde(default)]
    pub mtproto_faketls: String,
    #[serde(default)]
    pub mtproto_telegram_ws: bool,
    #[serde(default)]
    pub mtproto_padding: bool,
    #[serde(default)]
    pub mtproto_concurrency: u32,
    #[serde(default)]
    pub mtproto_domain_fronting_port: u16,
    #[serde(default)]
    pub mtproto_domain_fronting_ip: String,
    #[serde(default)]
    pub mtproto_domain_fronting_proxy_protocol: bool,
    #[serde(default)]
    pub mtproto_prefer_ip: String,
    #[serde(default)]
    pub mtproto_auto_update: bool,
    #[serde(default)]
    pub mtproto_allow_fallback_on_unknown_dc: bool,
    #[serde(default)]
    pub mtproto_tolerate_time_skewness: bool,
    #[serde(default)]
    pub mtproto_idle_timeout: String,
    #[serde(default)]
    pub mtproto_handshake_timeout: String,
    #[serde(default)]
    pub awg_version: String,
    #[serde(default)]
    pub awg_mtu: u16,
    #[serde(default)]
    pub awg_local_address: String,
    #[serde(default)]
    pub awg_client_address: String,
    #[serde(default)]
    pub awg_dns: String,
    #[serde(default)]
    pub awg_jc: u16,
    #[serde(default)]
    pub awg_jmin: u16,
    #[serde(default)]
    pub awg_jmax: u16,
    #[serde(default)]
    pub awg_s1: u16,
    #[serde(default)]
    pub awg_s2: u16,
    #[serde(default)]
    pub awg_s3: u16,
    #[serde(default)]
    pub awg_s4: u16,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_h1: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_h2: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_h3: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_h4: String,
    #[serde(default)]
    pub awg_i1: String,
    #[serde(default)]
    pub awg_i2: String,
    #[serde(default)]
    pub awg_i3: String,
    #[serde(default)]
    pub awg_i4: String,
    #[serde(default)]
    pub awg_i5: String,
    #[serde(default)]
    pub awg_j1: String,
    #[serde(default)]
    pub awg_j2: String,
    #[serde(default)]
    pub awg_j3: String,
    #[serde(default)]
    pub awg_itime: u32,
    #[serde(default)]
    pub awg_header_protection_key: String,
    #[serde(default)]
    pub awg_content_padding_addition: String,
    #[serde(default)]
    pub awg_random_trailers: bool,
    #[serde(default)]
    pub awg_disable_cookies: bool,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_rekey_after_time: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_rekey_timeout: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_reject_after_time: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_keepalive_timeout: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_max_handshake_attempts: String,
    #[serde(default)]
    pub awg_keepalive: u16,
    #[serde(default)]
    pub awg_private_key: String,
    #[serde(default)]
    pub awg_server_public_key: String,
    #[serde(default)]
    pub awg_client_private_key: String,
    #[serde(default)]
    pub awg_peer_public_key: String,
    #[serde(default)]
    pub awg_preshared_key: String,
    #[serde(default)]
    pub tailscale_auth_key: String,
    #[serde(default)]
    pub tailscale_control_url: String,
    #[serde(default)]
    pub tailscale_hostname: String,
    #[serde(default)]
    pub tailscale_advertise_exit_node: bool,
    #[serde(default)]
    pub tailscale_advertise_routes: Vec<String>,
    #[serde(default)]
    pub tailscale_accept_routes: bool,
    #[serde(default)]
    pub tailscale_mode: String,
    #[serde(default)]
    pub tailscale_auto_firewall: bool,
    #[serde(default)]
    pub tailscale_masquerade: bool,
    #[serde(default, alias = "tailscale_exit_node")]
    pub tailscale_use_exit_node: String,
    #[serde(default)]
    pub tailscale_ephemeral: bool,
    #[serde(default)]
    pub tailscale_exit_node_allow_lan_access: bool,
    #[serde(default = "default_true")]
    pub tailscale_accept_dns: bool,
    #[serde(default = "default_true")]
    pub tailscale_accept_default_resolvers: bool,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub tailscale_relay_server_port: String,
    #[serde(default)]
    pub tailscale_relay_server_static_endpoints: Vec<String>,
    #[serde(default)]
    pub tailscale_system_interface: bool,
    #[serde(default)]
    pub tailscale_system_interface_name: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub tailscale_system_interface_mtu: String,
    #[serde(default)]
    pub tailscale_udp_timeout: String,
    #[serde(default)]
    pub isolate_lan_for_users: bool,
    #[serde(default)]
    pub isolated_users: Vec<String>,
    #[serde(default)]
    pub isolated_subnets: Vec<String>,
    #[serde(default)]
    pub clients_managed: bool,
    #[serde(default)]
    pub clients: Vec<InboundClient>,
    #[serde(default)]
    pub inbound_json: String,
}

#[cfg(feature = "parental")]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ParentalProfile {
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, alias = "name")]
    pub label: String,
    #[serde(default)]
    pub avatar: String,
    #[serde(default, alias = "device_macs", alias = "device_ip")]
    pub device_ips: Vec<String>,
    #[serde(default)]
    pub safe_search: bool,
    #[serde(default)]
    pub block_doh: bool,
    #[serde(default)]
    pub daily_quota_minutes: u32,
    #[serde(default)]
    pub used_minutes_today: u32,
    #[serde(default)]
    pub paused_until_unix: i64,
    #[serde(default)]
    pub blocked_categories: Vec<String>,
    #[serde(default, alias = "custom_blocked_domains")]
    pub blocked_domains: Vec<String>,
    #[serde(default, alias = "schedule_window")]
    pub schedule_ref: String,
    #[serde(default)]
    pub notify: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DeviceMeta {
    #[serde(default)]
    pub ip: String,
    #[serde(default)]
    pub mac: String,
    #[serde(default)]
    pub custom_name: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub static_lease: bool,
    #[serde(default)]
    pub limit_up_bps: u64,
    #[serde(default)]
    pub limit_down_bps: u64,
    #[serde(default)]
    pub qos_profile: String,
    #[serde(default)]
    pub qos_base_profile: String,
    #[serde(default)]
    pub qos_boost_until: i64,
    #[serde(default)]
    pub qos_boost_duration_mins: u32,
}

#[cfg(feature = "parental")]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScheduleRule {
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, alias = "name")]
    pub label: String,
    #[serde(default, alias = "profile")]
    pub profile_refs: Vec<String>,
    #[serde(default, alias = "device_ip")]
    pub device_ips: Vec<String>,
    #[serde(default, alias = "target_id")]
    pub target: String,
    #[serde(default)]
    pub sections: Vec<String>,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub time_mode: String,
    #[serde(default)]
    pub start_time: String,
    #[serde(default)]
    pub end_time: String,
    #[serde(default)]
    pub days: Vec<String>,
    #[serde(default)]
    pub daily_quota_minutes: u32,
    #[serde(default)]
    pub blocked_domains: Vec<String>,
    #[serde(default)]
    pub blocked_categories: Vec<String>,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub dns_level: String,
    #[serde(default)]
    pub notify: bool,
}

#[cfg(feature = "parental")]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuestModeConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub guest_devices: Vec<String>,
    #[serde(default)]
    pub trusted_devices: Vec<String>,
    #[serde(default = "default_true")]
    pub isolate_lan: bool,
    #[serde(default = "default_true")]
    pub block_router_admin: bool,
    #[serde(default = "default_true")]
    pub allow_proxy: bool,
    #[serde(default)]
    pub daily_time_limit: u32,
    #[serde(default)]
    pub daily_traffic_limit: u64,
    #[serde(default)]
    pub bandwidth_limit_mbps: u32,
    #[serde(default)]
    pub allowed_ports: Vec<u16>,
    #[serde(default)]
    pub allowed_domains: Vec<String>,
    #[serde(default)]
    pub landing_url: String,
    #[serde(default)]
    pub start_time: String,
    #[serde(default)]
    pub end_time: String,
    #[serde(default)]
    pub days: Vec<String>,
    #[serde(default)]
    pub notify: bool,
}

#[cfg(feature = "parental")]
impl Default for GuestModeConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: "selected".to_string(),
            guest_devices: Vec::new(),
            trusted_devices: Vec::new(),
            isolate_lan: true,
            block_router_admin: true,
            allow_proxy: true,
            daily_time_limit: 0,
            daily_traffic_limit: 0,
            bandwidth_limit_mbps: 0,
            allowed_ports: Vec::new(),
            allowed_domains: Vec::new(),
            landing_url: String::new(),
            start_time: String::new(),
            end_time: String::new(),
            days: Vec::new(),
            notify: false,
        }
    }
}

#[cfg(feature = "tg-bot")]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct ManagedRouter {
    pub id: String,
    pub name: String,
    pub url: String,
    pub api_token: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[cfg(feature = "tg-bot")]
fn default_daily_report_hour() -> u8 {
    9
}

#[cfg(feature = "tg-bot")]
fn default_alert_cooldown_secs() -> u32 {
    300
}

#[cfg(feature = "tg-bot")]
pub(crate) fn dedup_admin_ids(ids: impl IntoIterator<Item = i64>) -> Vec<i64> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for id in ids {
        if id != 0 && seen.insert(id) {
            out.push(id);
        }
    }
    out
}

#[cfg(feature = "tg-bot")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TgBotConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub bot_token: String,
    #[serde(default, alias = "allowed_chat_ids", alias = "admin_id")]
    pub admin_ids: Vec<i64>,
    #[serde(default)]
    pub router_name: String,
    #[serde(default, alias = "polling_interval")]
    pub poll_interval: u32,
    #[serde(
        default = "default_true",
        alias = "notify_on_core_restart",
        alias = "notify_core_crash"
    )]
    pub notify_crash: bool,
    #[serde(default = "default_true")]
    pub notify_restart: bool,
    #[serde(
        default = "default_true",
        alias = "notify_on_wan_drop",
        alias = "notify_wan_failover"
    )]
    pub notify_server_switch: bool,
    #[serde(default = "default_true")]
    pub notify_subscription: bool,
    #[serde(default = "default_true")]
    pub notify_dns_leak: bool,
    #[serde(default)]
    pub notify_cert: bool,
    #[serde(default)]
    pub notify_auto_update: bool,
    #[serde(default = "default_true")]
    pub notify_honeypot: bool,
    #[serde(default = "default_true")]
    pub notify_parental: bool,
    #[serde(default = "default_true")]
    pub notify_smart_detect: bool,
    #[serde(default = "default_true")]
    pub notify_failover: bool,
    #[serde(default = "default_true")]
    pub notify_wan: bool,
    #[serde(default = "default_true")]
    pub notify_update_available: bool,
    #[serde(default = "default_true")]
    pub notify_route_alert: bool,
    #[serde(default = "default_true")]
    pub notify_fleet: bool,
    #[serde(default)]
    pub bot_proxy_section: String,
    #[serde(default = "default_true")]
    pub bot_direct_fallback: bool,
    #[serde(default)]
    pub fallback_socks: String,
    #[serde(default)]
    pub daily_report_enabled: bool,
    #[serde(default = "default_daily_report_hour")]
    pub daily_report_hour: u8,
    #[serde(default = "default_alert_cooldown_secs")]
    pub alert_cooldown_secs: u32,
    #[serde(default = "default_true")]
    pub quiet_hours_critical_bypass: bool,
    #[serde(default)]
    pub language: String,
    /// Status markers in bot messages: "" / "text" = `[OK]`, `[!]`, `[ON]`;
    /// "emoji" = ✅, ⚠️, 🟢. See `tg_bot::markers`.
    #[serde(default)]
    pub marker_style: String,
    #[serde(default)]
    pub quiet_hours_enabled: bool,
    #[serde(default = "default_quiet_start")]
    pub quiet_hours_start: String,
    #[serde(default = "default_quiet_end")]
    pub quiet_hours_end: String,
    #[serde(default)]
    pub webhook_secret: String,
    #[serde(default)]
    pub managed_routers: Vec<ManagedRouter>,
}

#[cfg(feature = "tg-bot")]
impl Default for TgBotConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bot_token: String::new(),
            admin_ids: Vec::new(),
            router_name: "OpenWrt Tachyon".to_string(),
            poll_interval: 5,
            notify_crash: true,
            notify_restart: true,
            notify_server_switch: true,
            notify_subscription: true,
            notify_dns_leak: true,
            notify_cert: false,
            notify_auto_update: true,
            notify_honeypot: true,
            notify_parental: true,
            notify_smart_detect: true,
            notify_failover: true,
            notify_wan: true,
            notify_update_available: true,
            notify_route_alert: true,
            notify_fleet: true,
            bot_proxy_section: String::new(),
            bot_direct_fallback: true,
            fallback_socks: String::new(),
            daily_report_enabled: false,
            daily_report_hour: default_daily_report_hour(),
            alert_cooldown_secs: default_alert_cooldown_secs(),
            quiet_hours_critical_bypass: true,
            language: "ru".to_string(),
            marker_style: String::new(),
            quiet_hours_enabled: false,
            quiet_hours_start: default_quiet_start(),
            quiet_hours_end: default_quiet_end(),
            webhook_secret: String::new(),
            managed_routers: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouterStoreData {
    pub settings: GlobalSettings,
    #[serde(default)]
    pub sections: Vec<RoutingSection>,
    #[serde(default)]
    pub conditions: Vec<TrafficCondition>,
    #[serde(default)]
    pub outbound_sources: Vec<OutboundSource>,
    #[serde(default)]
    pub balancers: Vec<BalancerConfig>,
    #[serde(default)]
    pub outbound_groups: Vec<OutboundGroup>,
    #[cfg(feature = "server-inbounds")]
    #[serde(default)]
    pub servers: Vec<InboundServer>,
    #[cfg(not(feature = "server-inbounds"))]
    #[serde(default)]
    pub servers: Vec<Value>,
    #[cfg(feature = "parental")]
    #[serde(default)]
    pub profiles: Vec<ParentalProfile>,
    #[cfg(not(feature = "parental"))]
    #[serde(default)]
    pub profiles: Vec<Value>,
    #[cfg(feature = "parental")]
    #[serde(default)]
    pub schedules: Vec<ScheduleRule>,
    #[cfg(not(feature = "parental"))]
    #[serde(default)]
    pub schedules: Vec<Value>,
    #[cfg(feature = "parental")]
    #[serde(default)]
    pub guest_mode: GuestModeConfig,
    #[cfg(not(feature = "parental"))]
    #[serde(default)]
    pub guest_mode: Value,
    #[cfg(feature = "tg-bot")]
    #[serde(default)]
    pub telegram: TgBotConfig,
    #[cfg(not(feature = "tg-bot"))]
    #[serde(default)]
    pub telegram: Value,
    #[serde(default)]
    pub device_registry: HashMap<String, DeviceMeta>,
    #[serde(default)]
    pub applied_migrations: Vec<String>,
}

impl RouterStoreData {
    pub fn empty_base() -> Self {
        Self {
            settings: GlobalSettings::default(),
            sections: Vec::new(),
            conditions: Vec::new(),
            outbound_sources: Vec::new(),
            balancers: Vec::new(),
            outbound_groups: Vec::new(),
            servers: Vec::new(),
            profiles: Vec::new(),
            schedules: Vec::new(),
            #[cfg(feature = "parental")]
            guest_mode: GuestModeConfig::default(),
            #[cfg(not(feature = "parental"))]
            guest_mode: Value::Object(serde_json::Map::new()),
            #[cfg(feature = "tg-bot")]
            telegram: TgBotConfig::default(),
            #[cfg(not(feature = "tg-bot"))]
            telegram: Value::Object(serde_json::Map::new()),
            device_registry: HashMap::new(),
            applied_migrations: Vec::new(),
        }
    }

    pub fn preserved_servers_counts(&self) -> (usize, usize) {
        #[cfg(feature = "server-inbounds")]
        {
            (
                self.servers.len(),
                self.servers.iter().filter(|s| s.enabled).count(),
            )
        }
        #[cfg(not(feature = "server-inbounds"))]
        {
            let enabled = self
                .servers
                .iter()
                .filter(|s| s.get("enabled").and_then(Value::as_bool).unwrap_or(true))
                .count();
            (self.servers.len(), enabled)
        }
    }

    pub fn preserved_warp_auto_sources_counts(&self) -> (usize, usize) {
        let total = self
            .outbound_sources
            .iter()
            .filter(|s| s.source_type == "warp_auto")
            .count();
        let enabled = self
            .outbound_sources
            .iter()
            .filter(|s| s.source_type == "warp_auto" && s.enabled)
            .count();
        (total, enabled)
    }

    pub fn preserved_profiles_count(&self) -> usize {
        self.profiles.len()
    }

    pub fn preserved_enabled_profiles_count(&self) -> usize {
        #[cfg(feature = "parental")]
        {
            self.profiles.iter().filter(|p| p.enabled).count()
        }
        #[cfg(not(feature = "parental"))]
        {
            self.profiles
                .iter()
                .filter(|p| p.get("enabled").and_then(Value::as_bool).unwrap_or(true))
                .count()
        }
    }

    pub fn preserved_schedules_count(&self) -> usize {
        self.schedules.len()
    }

    pub fn preserved_enabled_schedules_count(&self) -> usize {
        #[cfg(feature = "parental")]
        {
            self.schedules.iter().filter(|s| s.enabled).count()
        }
        #[cfg(not(feature = "parental"))]
        {
            self.schedules
                .iter()
                .filter(|s| s.get("enabled").and_then(Value::as_bool).unwrap_or(true))
                .count()
        }
    }

    pub fn is_guest_mode_enabled(&self) -> bool {
        #[cfg(feature = "parental")]
        {
            self.guest_mode.enabled
        }
        #[cfg(not(feature = "parental"))]
        {
            self.guest_mode
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        }
    }

    pub fn is_telegram_enabled(&self) -> bool {
        #[cfg(feature = "tg-bot")]
        {
            self.telegram.enabled
        }
        #[cfg(not(feature = "tg-bot"))]
        {
            self.telegram
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        }
    }

    pub fn preserved_telegram_router_name(&self) -> String {
        #[cfg(feature = "tg-bot")]
        {
            self.telegram.router_name.trim().to_string()
        }
        #[cfg(not(feature = "tg-bot"))]
        {
            self.telegram
                .get("router_name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string()
        }
    }

    pub fn effective_custom_router_name(&self) -> String {
        let custom = self.settings.router_name.trim();
        if !custom.is_empty() {
            return custom.to_string();
        }
        let tg = self.preserved_telegram_router_name();
        if !tg.is_empty() && !tg.eq_ignore_ascii_case("OpenWrt Tachyon") {
            return tg;
        }
        String::new()
    }

    pub fn factory_defaults() -> Self {
        let mut s = Self::empty_base();
        s.seed_defaults();
        s.apply_relax_probe_intervals_v1();
        s.apply_fail_closed_auto_defaults();
        s.apply_selective_tproxy_default_v1();
        s.apply_disable_luci_launcher_auto_open_v1();
        s.apply_ai_lists_1_8();
        s.apply_strip_redundant_composite_parent_domains_v1();
        s.apply_separate_condition_domains_v1(None);
        s.apply_section_condition_operator_default_or_v1();
        s
    }
}

impl Default for RouterStoreData {
    fn default() -> Self {
        let mut s = Self::empty_base();
        if s.import_legacy_router_files() == 0 {
            s.seed_defaults();
        }
        s.apply_relax_probe_intervals_v1();
        s.apply_fail_closed_auto_defaults();
        s.apply_selective_tproxy_default_v1();
        s.apply_disable_luci_launcher_auto_open_v1();
        s.apply_ai_lists_1_8();
        s.apply_strip_redundant_composite_parent_domains_v1();
        s.apply_separate_condition_domains_v1(None);
        s.apply_section_condition_operator_default_or_v1();
        s
    }
}

fn strip_one_condition_clone_suffix(s: &str) -> Option<&str> {
    if !s.starts_with("cond_") {
        return None;
    }
    if let Some(pos) = s.rfind("_copy") {
        let tail = &s[pos + 5..];
        let digits_tail = tail.strip_prefix('_').unwrap_or(tail);
        if pos > "cond_".len()
            && (tail.is_empty()
                || (!digits_tail.is_empty() && digits_tail.bytes().all(|b| b.is_ascii_digit())))
        {
            return Some(&s[..pos]);
        }
    }
    if let Some(pos) = s.rfind('_') {
        let tail = &s[pos + 1..];
        let bytes = tail.as_bytes();
        let is_clone_index = match bytes.len() {
            0 => false,
            1 => (b'2'..=b'9').contains(&bytes[0]),
            _ => (b'1'..=b'9').contains(&bytes[0]) && bytes[1..].iter().all(|b| b.is_ascii_digit()),
        };
        if pos > "cond_".len() && is_clone_index {
            return Some(&s[..pos]);
        }
    }
    None
}

fn condition_clone_base_id(cid: &str) -> String {
    let mut base = cid;
    while let Some(next) = strip_one_condition_clone_suffix(base) {
        base = next;
    }
    base.to_string()
}

fn normalize_sig_tokens<'a, I>(items: I) -> Vec<String>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut out = Vec::new();
    for raw in items {
        for part in raw.split(['\n', '\r']) {
            let trimmed = part.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

fn condition_rule_signature(cond: &TrafficCondition) -> Option<String> {
    let raw_type = cond.condition_type.trim().to_ascii_lowercase();
    if !cond.children.is_empty()
        || !cond.expression.trim().is_empty()
        || matches!(raw_type.as_str(), "composite" | "all" | "any" | "not")
    {
        return None;
    }

    let norm_type = if raw_type.is_empty() {
        "atomic"
    } else {
        raw_type.as_str()
    };

    let mut has_rule_content = false;
    let mut parts: Vec<(&str, Vec<String>)> = vec![
        (
            "enabled",
            vec![if cond.enabled { "1" } else { "0" }.to_string()],
        ),
        ("condition_type", vec![norm_type.to_string()]),
    ];

    let list_fields: [(&str, &[String]); 28] = [
        ("community_lists", &cond.community_lists),
        ("domains", &cond.domains),
        ("user_domains", &cond.user_domains),
        ("exclude_domains", &cond.exclude_domains),
        ("user_subnets", &cond.user_subnets),
        ("exclude_subnets", &cond.exclude_subnets),
        ("asn_list", &cond.asn_list),
        ("remote_domain_lists", &cond.remote_domain_lists),
        ("remote_subnet_lists", &cond.remote_subnet_lists),
        ("geoip_codes", &cond.geoip_codes),
        ("geosite_codes", &cond.geosite_codes),
        ("client_ips", &cond.client_ips),
        ("exclude_client_ips", &cond.exclude_client_ips),
        ("ports", &cond.ports),
        ("source_ports", &cond.source_ports),
        ("exclude_ports", &cond.exclude_ports),
        ("protocol", &cond.protocol),
        ("excluded_protocol", &cond.excluded_protocol),
        ("dscp", &cond.dscp),
        ("rule_set", &cond.rule_set),
        ("rule_set_with_subnets", &cond.rule_set_with_subnets),
        ("domain_ip_lists", &cond.domain_ip_lists),
        ("fully_routed_ips", &cond.fully_routed_ips),
        ("source_macs", &cond.source_macs),
        ("source_hostnames", &cond.source_hostnames),
        ("source_inbounds", &cond.source_inbounds),
        ("clash_modes", &cond.clash_modes),
        ("source_policies", &cond.source_policies),
    ];

    for (name, slice) in list_fields {
        let tokens = normalize_sig_tokens(slice.iter().map(String::as_str));
        if !tokens.is_empty() {
            has_rule_content = true;
            parts.push((name, tokens));
        }
    }

    for (name, raw) in [
        ("l4_proto", cond.l4_proto.as_str()),
        ("time_window", cond.time_window.as_str()),
        ("override_address", cond.override_address.as_str()),
        ("udp_timeout", cond.udp_timeout.as_str()),
    ] {
        let tokens = normalize_sig_tokens([raw]);
        if !tokens.is_empty() {
            has_rule_content = true;
            parts.push((name, tokens));
        }
    }

    let gmode = cond.geoip_mode.trim().to_ascii_lowercase();
    if !cond.geoip_codes.is_empty() || (!gmode.is_empty() && gmode != "include") {
        let eff_gmode = if gmode.is_empty() {
            "include".to_string()
        } else {
            gmode
        };
        parts.push(("geoip_mode", vec![eff_gmode]));
    }

    parts.push((
        "community_subnets",
        vec![if cond.community_subnets { "1" } else { "0" }.to_string()],
    ));

    if cond.invert {
        has_rule_content = true;
        parts.push(("invert", vec!["1".to_string()]));
    }

    if !has_rule_content {
        return None;
    }

    serde_json::to_string(&parts).ok()
}

fn cond_uf_find(parent: &mut [usize], mut x: usize) -> usize {
    while parent[x] != x {
        parent[x] = parent[parent[x]];
        x = parent[x];
    }
    x
}

fn cond_uf_union(parent: &mut [usize], a: usize, b: usize) {
    let ra = cond_uf_find(parent, a);
    let rb = cond_uf_find(parent, b);
    if ra == rb {
        return;
    }
    if ra < rb {
        parent[rb] = ra;
    } else {
        parent[ra] = rb;
    }
}

fn is_cond_expr_ident_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'
}

fn replace_condition_expression_ids(expr: &str, id_remap: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(expr.len());
    let mut ident_start: Option<usize> = None;

    for (idx, ch) in expr.char_indices() {
        if is_cond_expr_ident_char(ch) {
            if ident_start.is_none() {
                ident_start = Some(idx);
            }
        } else {
            if let Some(start) = ident_start.take() {
                let ident = &expr[start..idx];
                if let Some(mapped) = id_remap.get(ident) {
                    out.push_str(mapped);
                } else {
                    out.push_str(ident);
                }
            }
            out.push(ch);
        }
    }

    if let Some(start) = ident_start {
        let ident = &expr[start..];
        if let Some(mapped) = id_remap.get(ident) {
            out.push_str(mapped);
        } else {
            out.push_str(ident);
        }
    }

    out
}

fn remap_cond_ref_vec(items: Vec<String>, id_remap: &HashMap<String, String>) -> Vec<String> {
    let mut out = Vec::with_capacity(items.len());
    let mut seen = std::collections::HashSet::with_capacity(items.len());
    for item in items {
        let trimmed = item.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mapped = id_remap.get(trimmed).map(String::as_str).unwrap_or(trimmed);
        if seen.insert(mapped.to_string()) {
            out.push(mapped.to_string());
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConditionBoolExpr {
    Cond(String),
    Not(Box<ConditionBoolExpr>),
    And(Vec<ConditionBoolExpr>),
    Or(Vec<ConditionBoolExpr>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CondBoolToken {
    LParen,
    RParen,
    And,
    Or,
    Not,
    Ident(String),
}

fn tokenize_condition_bool_expr(raw: &str) -> Option<Vec<CondBoolToken>> {
    let mut tokens = Vec::new();
    let mut chars = raw.char_indices().peekable();
    while let Some(&(idx, ch)) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }
        match ch {
            '(' => {
                chars.next();
                tokens.push(CondBoolToken::LParen);
            }
            ')' => {
                chars.next();
                tokens.push(CondBoolToken::RParen);
            }
            '!' => {
                chars.next();
                tokens.push(CondBoolToken::Not);
            }
            '&' => {
                chars.next();
                if chars.peek().is_some_and(|&(_, next)| next == '&') {
                    chars.next();
                }
                tokens.push(CondBoolToken::And);
            }
            '|' => {
                chars.next();
                if chars.peek().is_some_and(|&(_, next)| next == '|') {
                    chars.next();
                }
                tokens.push(CondBoolToken::Or);
            }
            c if is_cond_expr_ident_char(c) => {
                let start = idx;
                let mut end = idx + c.len_utf8();
                chars.next();
                while let Some(&(next_idx, next_ch)) = chars.peek() {
                    if is_cond_expr_ident_char(next_ch) {
                        end = next_idx + next_ch.len_utf8();
                        chars.next();
                    } else {
                        break;
                    }
                }
                let word = &raw[start..end];
                if word.eq_ignore_ascii_case("and") {
                    tokens.push(CondBoolToken::And);
                } else if word.eq_ignore_ascii_case("or") {
                    tokens.push(CondBoolToken::Or);
                } else if word.eq_ignore_ascii_case("not") {
                    tokens.push(CondBoolToken::Not);
                } else {
                    tokens.push(CondBoolToken::Ident(word.to_string()));
                }
            }
            _ => return None,
        }
    }
    (!tokens.is_empty()).then_some(tokens)
}

pub fn parse_condition_bool_expr(raw: &str) -> Option<ConditionBoolExpr> {
    const MAX_EXPR_DEPTH: usize = 16;

    fn parse_or(
        tokens: &[CondBoolToken],
        pos: &mut usize,
        depth: usize,
    ) -> Option<ConditionBoolExpr> {
        if depth > MAX_EXPR_DEPTH {
            return None;
        }
        let first = parse_and(tokens, pos, depth)?;
        let mut items = vec![first];
        while tokens.get(*pos) == Some(&CondBoolToken::Or) {
            *pos += 1;
            items.push(parse_and(tokens, pos, depth)?);
        }
        if items.len() == 1 {
            items.pop()
        } else {
            Some(ConditionBoolExpr::Or(items))
        }
    }

    fn parse_and(
        tokens: &[CondBoolToken],
        pos: &mut usize,
        depth: usize,
    ) -> Option<ConditionBoolExpr> {
        if depth > MAX_EXPR_DEPTH {
            return None;
        }
        let first = parse_unary(tokens, pos, depth)?;
        let mut items = vec![first];
        while tokens.get(*pos) == Some(&CondBoolToken::And) {
            *pos += 1;
            items.push(parse_unary(tokens, pos, depth)?);
        }
        if items.len() == 1 {
            items.pop()
        } else {
            Some(ConditionBoolExpr::And(items))
        }
    }

    fn parse_unary(
        tokens: &[CondBoolToken],
        pos: &mut usize,
        depth: usize,
    ) -> Option<ConditionBoolExpr> {
        if depth > MAX_EXPR_DEPTH {
            return None;
        }
        match tokens.get(*pos)? {
            CondBoolToken::Not => {
                *pos += 1;
                let inner = parse_unary(tokens, pos, depth + 1)?;
                Some(ConditionBoolExpr::Not(Box::new(inner)))
            }
            CondBoolToken::LParen => {
                *pos += 1;
                let inner = parse_or(tokens, pos, depth + 1)?;
                if tokens.get(*pos) != Some(&CondBoolToken::RParen) {
                    return None;
                }
                *pos += 1;
                Some(inner)
            }
            CondBoolToken::Ident(id) => {
                *pos += 1;
                Some(ConditionBoolExpr::Cond(id.clone()))
            }
            _ => None,
        }
    }

    let tokens = tokenize_condition_bool_expr(raw.trim())?;
    let mut pos = 0usize;
    let expr = parse_or(&tokens, &mut pos, 0)?;
    (pos == tokens.len()).then_some(expr)
}

pub fn validate_tailscale_network_options(
    relay_port_raw: &str,
    mtu_raw: &str,
    label: &str,
) -> Result<(), String> {
    let rp = relay_port_raw.trim();
    if !rp.is_empty() {
        match rp.parse::<u32>() {
            Ok(p) if (1..=65535).contains(&p) => {}
            _ => {
                return Err(format!(
                    "{label} has invalid tailscale_relay_server_port '{rp}' (expected integer 1..65535). Aborted."
                ));
            }
        }
    }
    let mtu = mtu_raw.trim();
    if !mtu.is_empty() {
        if !mtu.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!(
                "{label} has invalid tailscale_system_interface_mtu '{mtu}' (expected integer 576..65535). Aborted."
            ));
        }
        match mtu.parse::<u32>() {
            Ok(m) if (576..=65535).contains(&m) => {}
            _ => {
                return Err(format!(
                    "{label} has out-of-range tailscale_system_interface_mtu '{mtu}' (expected 576..65535). Aborted."
                ));
            }
        }
    }
    Ok(())
}

impl OutboundSource {
    pub fn is_tailscale(&self) -> bool {
        self.source_type.trim().eq_ignore_ascii_case("tailscale")
    }

    pub fn is_native_tailscale(&self) -> bool {
        self.is_tailscale() && !self.is_embedded_tailscale()
    }

    pub fn is_embedded_tailscale(&self) -> bool {
        if !self.source_type.trim().eq_ignore_ascii_case("tailscale") {
            return false;
        }
        let ts_mode = self.tailscale_mode.trim().to_ascii_lowercase();
        if ts_mode == "native" {
            return false;
        }
        if matches!(ts_mode.as_str(), "singbox" | "embedded" | "tachyon-core") {
            return true;
        }
        let has_ts_cfg = !self.tailscale_auth_key.trim().is_empty()
            || !self.tailscale_control_url.trim().is_empty()
            || !self.tailscale_hostname.trim().is_empty()
            || !self.tailscale_use_exit_node.trim().is_empty()
            || self.tailscale_ephemeral
            || self.tailscale_exit_node_allow_lan_access
            || !self.tailscale_advertise_routes.is_empty()
            || self.tailscale_advertise_exit_node
            || !self.tailscale_relay_server_port.trim().is_empty()
            || !self.tailscale_relay_server_static_endpoints.is_empty()
            || self.tailscale_system_interface
            || !self.tailscale_system_interface_name.trim().is_empty()
            || !self.tailscale_system_interface_mtu.trim().is_empty()
            || !self.tailscale_udp_timeout.trim().is_empty();
        if has_ts_cfg {
            return true;
        }
        self.interface_name.trim().is_empty()
    }
}

impl RoutingSection {
    pub fn is_tailscale(&self) -> bool {
        self.action.trim().eq_ignore_ascii_case("tailscale")
            || self
                .connection_type
                .trim()
                .eq_ignore_ascii_case("tailscale")
            || (self.action.trim().is_empty()
                && (!self.tailscale_auth_key.trim().is_empty()
                    || !self.tailscale_use_exit_node.trim().is_empty()
                    || !self.tailscale_control_url.trim().is_empty()))
    }

    pub fn is_native_tailscale(&self) -> bool {
        self.is_tailscale() && self.tailscale_mode.trim().eq_ignore_ascii_case("native")
    }

    pub fn is_embedded_tailscale(&self) -> bool {
        self.is_tailscale() && !self.is_native_tailscale()
    }

    /// Union of `source_macs` and `resolved_policy_macs`, normalized to lowercase and
    /// deduplicated (invalid/bogus entries dropped).
    #[allow(dead_code)]
    pub fn effective_source_macs(&self) -> Vec<String> {
        collect_normalized_lladdrs(
            self.source_macs
                .iter()
                .chain(self.resolved_policy_macs.iter()),
        )
    }

    /// Fail-closed: source policies were requested but none resolved to MACs, or some remain
    /// unresolved.
    #[allow(dead_code)]
    pub fn source_scope_failed_closed(&self) -> bool {
        !self.source_policies.is_empty()
            && (self.resolved_policy_macs.is_empty() || !self.unresolved_source_policies.is_empty())
    }
}

#[cfg(feature = "server-inbounds")]
impl InboundServer {
    pub fn is_tailscale(&self) -> bool {
        self.protocol.trim().eq_ignore_ascii_case("tailscale")
    }

    pub fn is_native_tailscale(&self) -> bool {
        self.is_tailscale() && self.tailscale_mode.trim().eq_ignore_ascii_case("native")
    }

    pub fn is_embedded_tailscale(&self) -> bool {
        self.is_tailscale() && !self.is_native_tailscale()
    }

    pub fn is_loopback_listen(&self) -> bool {
        matches!(
            self.listen.trim(),
            "127.0.0.1" | "::1" | "[::1]" | "localhost"
        )
    }

    pub fn effective_public_port(&self) -> u16 {
        if self.public_port > 0 {
            self.public_port
        } else {
            self.listen_port
        }
    }

    pub fn is_non_wan_listen_addr(addr: &str) -> bool {
        let clean = addr.trim().trim_start_matches('[').trim_end_matches(']');
        if clean.eq_ignore_ascii_case("localhost") {
            return true;
        }
        let Ok(ip) = clean.parse::<std::net::IpAddr>() else {
            return false;
        };
        match ip {
            std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
            std::net::IpAddr::V6(v6) => {
                let seg0 = v6.segments()[0];
                v6.is_loopback() || (seg0 & 0xfe00) == 0xfc00 || (seg0 & 0xffc0) == 0xfe80
            }
        }
    }

    pub fn effective_firewall_listen_port_proto(&self) -> (String, u16, String) {
        if !self.protocol.trim().eq_ignore_ascii_case("json_inbound") {
            return (self.listen.clone(), self.listen_port, self.protocol.clone());
        }
        let Ok(val) = serde_json::from_str::<Value>(self.inbound_json.trim()) else {
            return (self.listen.clone(), 0, "json_inbound".to_string());
        };
        let listen = val
            .get("listen")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.listen.clone());
        let port = val
            .get("listen_port")
            .and_then(Value::as_u64)
            .and_then(|p| u16::try_from(p).ok())
            .unwrap_or(0);
        let proto = val
            .get("type")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "json_inbound".to_string());
        (listen, port, proto)
    }
}

#[cfg(feature = "server-inbounds")]
pub(crate) fn port_in_range_spec(port: u16, spec: &str) -> bool {
    if port == 0 {
        return false;
    }
    for tok in spec.split([',', ' ', '\t']).filter(|s| !s.is_empty()) {
        if let Some((a, b)) = tok.split_once('-').or_else(|| tok.split_once(':'))
            && let (Ok(lo), Ok(hi)) = (a.trim().parse::<u16>(), b.trim().parse::<u16>())
            && lo <= port
            && port <= hi
        {
            return true;
        } else if tok.trim().parse::<u16>().ok() == Some(port) {
            return true;
        }
    }
    false
}

impl RouterStoreData {
    pub fn seed_defaults(&mut self) {
        if self.conditions.is_empty() {
            self.conditions.push(TrafficCondition {
                id: "cond_media".to_string(),
                enabled: true,
                name: "YouTube & Media".to_string(),
                condition_type: "atomic".to_string(),
                community_lists: vec!["youtube".to_string(), "discord".to_string()],
                domains: vec!["googlevideo.com".to_string(), "ytimg.com".to_string()],
                ..Default::default()
            });
            self.conditions.push(TrafficCondition {
                id: "cond_ai".to_string(),
                enabled: true,
                name: "AI & Cloud Services".to_string(),
                condition_type: "atomic".to_string(),
                community_lists: vec![
                    "openai".to_string(),
                    "anthropic".to_string(),
                    "google_ai".to_string(),
                ],
                ..Default::default()
            });
        }
        if self.outbound_sources.is_empty() {
            self.outbound_sources.push(OutboundSource {
                id: "src_adaptive_desync".to_string(),
                enabled: true,
                name: "Adaptive Desync 2.0".to_string(),
                source_type: "desync".to_string(),
                desync_preset: "adaptive".to_string(),
                desync_auto_tune: true,
                ..Default::default()
            });
        }
        if self.balancers.is_empty() {
            self.balancers.push(BalancerConfig {
                id: "bal_fastest".to_string(),
                enabled: true,
                name: "Fastest Node (URLTest)".to_string(),
                balancer_type: "urltest".to_string(),
                mode: "least_test".to_string(),
                testing_url: "https://www.gstatic.com/generate_204".to_string(),
                check_interval: 180,
                tolerance: 50,
                sticky_hash: String::new(),
                passive_check: true,
                interrupt_exist_connections: false,
                active_check_interval: "15s".to_string(),
                check_timeout: "2s".to_string(),
                recovery_check_interval: "30s".to_string(),
                fastest_check_interval: "10m".to_string(),
                ..Default::default()
            });
        }
        if self.sections.is_empty() {
            self.sections.push(RoutingSection {
                id: "sec_media_desync".to_string(),
                enabled: true,
                label: "Media Adaptive Desync".to_string(),
                connection_type: "desync".to_string(),
                action: "desync".to_string(),
                condition_refs: vec!["cond_media".to_string()],
                condition_operator: "or".to_string(),
                outbound_source_refs: vec!["src_adaptive_desync".to_string()],
                ..Default::default()
            });
        }
    }

    /// Remove all dangling references to a deleted routing section ID across the store.
    pub fn cleanup_dangling_section_refs(&mut self, removed_id: &str) {
        let target = removed_id.trim();
        if target.is_empty() {
            return;
        }
        for sec in &mut self.sections {
            if sec.outbound_detour_section.trim() == target {
                sec.outbound_detour_section.clear();
                sec.outbound_detour_enabled = false;
            }
            if sec.dns_detour_section.trim() == target {
                sec.dns_detour_section.clear();
            }
            sec.mode_overrides
                .retain(|ov| ov.target_section_id.trim() != target);
        }
        for bal in &mut self.balancers {
            if bal.fallback_section.trim() == target {
                bal.fallback_section.clear();
            }
        }
        for src in &mut self.outbound_sources {
            if src.download_via_proxy_section.trim() == target {
                src.download_via_proxy_section.clear();
            }
            if src.outbound_detour_section.trim() == target {
                src.outbound_detour_section.clear();
            }
        }
        #[cfg(feature = "server-inbounds")]
        for srv in &mut self.servers {
            if srv.routing_section.trim() == target {
                srv.routing_section.clear();
            }
        }
        #[cfg(feature = "tg-bot")]
        if self.telegram.bot_proxy_section.trim() == target {
            self.telegram.bot_proxy_section.clear();
        }
        for field in [
            &mut self.settings.default_tunnel_section,
            &mut self.settings.route_router_traffic_section,
            &mut self.settings.dns_detour_section,
            &mut self.settings.smart_detect_section,
            &mut self.settings.download_lists_via_proxy_section,
            &mut self.settings.download_components_via_proxy_section,
            &mut self.settings.warp_proxy_section,
        ] {
            if field.trim() == target {
                field.clear();
            }
        }
        for prof in &mut self.settings.routing_profiles {
            if prof.default_tunnel_section.trim() == target {
                prof.default_tunnel_section.clear();
            }
        }
    }

    fn mark_legacy_uci_imported(&mut self) {
        if !self
            .applied_migrations
            .iter()
            .any(|m| m == LEGACY_UCI_IMPORTED_MIGRATION)
        {
            self.applied_migrations
                .push(LEGACY_UCI_IMPORTED_MIGRATION.to_string());
        }
    }

    fn is_seeded_default_store(&self) -> bool {
        self.sections.len() == 1
            && self.sections[0].id == "sec_media_desync"
            && self.servers.is_empty()
            && self.outbound_sources.len() == 1
            && self.outbound_sources[0].id == "src_adaptive_desync"
    }

    /// Apply one-shot probe interval relaxation (`relax_probe_intervals_v1`) idempotently.
    /// Returns `true` when `applied_migrations` was updated so callers can persist the marker.
    pub fn apply_relax_probe_intervals_v1(&mut self) -> bool {
        const MIGRATION_ID: &str = "relax_probe_intervals_v1";
        if self.applied_migrations.iter().any(|m| m == MIGRATION_ID) {
            return false;
        }
        if matches!(
            self.settings.dns_check_interval.trim(),
            "10s" | "10" | "15s" | "15"
        ) {
            self.settings.dns_check_interval = "30s".to_string();
        }
        if self.settings.ai_proxy_health_interval == 30 {
            self.settings.ai_proxy_health_interval = 60;
        }
        if self.settings.ai_dns_interval == 60 {
            self.settings.ai_dns_interval = 180;
        }
        for bal in &mut self.balancers {
            if matches!(bal.active_check_interval.trim(), "5s" | "5") {
                bal.active_check_interval = "15s".to_string();
            }
            if matches!(bal.recovery_check_interval.trim(), "15s" | "15") {
                bal.recovery_check_interval = "30s".to_string();
            }
            if matches!(
                bal.urltest_active_check_interval.trim(),
                "5s" | "5" | "10s" | "10"
            ) {
                bal.urltest_active_check_interval = "30s".to_string();
            }
            if matches!(bal.check_interval, 5 | 10) {
                bal.check_interval = 30;
            }
        }
        self.applied_migrations.push(MIGRATION_ID.to_string());
        true
    }

    /// Apply one-shot migration for `dns_intercept_all` and `webrtc_leak_protect`
    /// from legacy `'0'` default to `'auto'` (`fail_closed_auto_defaults`).
    pub fn apply_fail_closed_auto_defaults(&mut self) -> bool {
        const MIGRATION_ID: &str = "fail_closed_auto_defaults";
        if self.applied_migrations.iter().any(|m| m == MIGRATION_ID) {
            return false;
        }
        if !self.settings.dns_intercept_all {
            self.settings.dns_intercept_all_mode = "auto".to_string();
        }
        if !self.settings.webrtc_leak_protect {
            self.settings.webrtc_leak_protect_mode = "auto".to_string();
        }
        self.applied_migrations.push(MIGRATION_ID.to_string());
        true
    }

    /// One-shot migration enabling `selective_tproxy` by default so direct LAN/WAN
    /// traffic (including game console STUN/P2P UDP for NAT Type 2) stays on native
    /// kernel forwarding and preserves Flow Offloading unless explicitly disabled.
    pub fn apply_selective_tproxy_default_v1(&mut self) -> bool {
        const MIGRATION_ID: &str = "selective_tproxy_default_v1";
        if self.applied_migrations.iter().any(|m| m == MIGRATION_ID) {
            return false;
        }
        self.settings.selective_tproxy = true;
        self.applied_migrations.push(MIGRATION_ID.to_string());
        true
    }

    /// One-shot migration disabling `luci_launcher_auto_open` on upgraded installs
    /// so visiting Services -> Tachyon in LuCI shows the manual launch page instead
    /// of popping open a new tab automatically.
    pub fn apply_disable_luci_launcher_auto_open_v1(&mut self) -> bool {
        const MIGRATION_ID: &str = "disable_luci_launcher_auto_open_v1";
        if self.applied_migrations.iter().any(|m| m == MIGRATION_ID) {
            return false;
        }
        self.settings.luci_launcher_auto_open = false;
        self.applied_migrations.push(MIGRATION_ID.to_string());
        true
    }

    /// Apply one-shot migration for AI rule-sets (`ai_lists_1_8`):
    /// - Add `qwen` and `kimi` when a proxy section or proxy-only condition has >=2
    ///   per-provider AI lists and no `ai_all`.
    /// - Add `google_services` when absent everywhere and `google_ai` + (`ai_all` or
    ///   >=2 AI lists) are present (including split across proxy-only conditions).
    pub fn apply_ai_lists_1_8(&mut self) -> bool {
        const MIGRATION_ID: &str = "ai_lists_1_8";
        if self.applied_migrations.iter().any(|m| m == MIGRATION_ID) {
            return false;
        }

        const NON_PROXY_ACTIONS: [&str; 5] = ["direct", "bypass", "block", "dns", "hosts"];
        const PER_PROVIDER_AI_LISTS: [&str; 14] = [
            "openai",
            "anthropic",
            "google_ai",
            "xai",
            "openrouter",
            "cursor",
            "perplexity",
            "copilot",
            "deepseek",
            "midjourney",
            "elevenlabs",
            "ai_video",
            "ai_cloud_gpu",
            "huggingface",
        ];

        fn collect_cond_refs_recursive(
            conds: &[TrafficCondition],
            cond_idx_by_id: &HashMap<&str, usize>,
            refs: &[String],
            visited: &mut HashSet<String>,
        ) {
            for cname in refs {
                let cname = cname.trim();
                if cname.is_empty() || !visited.insert(cname.to_string()) {
                    continue;
                }
                if let Some(&idx) = cond_idx_by_id.get(cname) {
                    collect_cond_refs_recursive(
                        conds,
                        cond_idx_by_id,
                        &conds[idx].children,
                        visited,
                    );
                }
            }
        }

        fn update_target_lists(lists: &mut Vec<String>, has_google_services_anywhere: &mut bool) {
            let has_ai_all = lists.iter().any(|x| x == "ai_all");
            let has_google_ai = lists.iter().any(|x| x == "google_ai");
            let provider_count = PER_PROVIDER_AI_LISTS
                .iter()
                .filter(|&&k| lists.iter().any(|x| x == k))
                .count();

            if !has_ai_all && provider_count >= 2 {
                if !lists.iter().any(|x| x == "qwen") {
                    lists.push("qwen".to_string());
                }
                if !lists.iter().any(|x| x == "kimi") {
                    lists.push("kimi".to_string());
                }
            }

            if !*has_google_services_anywhere
                && has_google_ai
                && (has_ai_all || provider_count >= 2)
                && !lists.iter().any(|x| x == "google_services")
            {
                lists.push("google_services".to_string());
                *has_google_services_anywhere = true;
            }
        }

        let mut has_google_services_anywhere = self
            .conditions
            .iter()
            .any(|c| c.community_lists.iter().any(|x| x == "google_services"))
            || self
                .sections
                .iter()
                .any(|s| s.community_lists.iter().any(|x| x == "google_services"));

        let cond_idx_by_id: HashMap<&str, usize> = self
            .conditions
            .iter()
            .enumerate()
            .filter_map(|(idx, c)| {
                let id = c.id.trim();
                (!id.is_empty()).then_some((id, idx))
            })
            .collect();

        let mut cond_in_proxy: HashSet<String> = HashSet::new();
        let mut cond_in_non_proxy: HashSet<String> = HashSet::new();
        let mut proxy_sec_indices: Vec<usize> = Vec::new();

        for (sec_idx, sec) in self.sections.iter().enumerate() {
            let act_raw = if !sec.action.trim().is_empty() {
                sec.action.trim().to_ascii_lowercase()
            } else {
                sec.connection_type.trim().to_ascii_lowercase()
            };
            let is_non_proxy = NON_PROXY_ACTIONS.contains(&act_raw.as_str());
            let mut refs_map = HashSet::new();
            collect_cond_refs_recursive(
                &self.conditions,
                &cond_idx_by_id,
                &sec.condition_refs,
                &mut refs_map,
            );
            for cname in refs_map {
                if is_non_proxy {
                    cond_in_non_proxy.insert(cname);
                } else {
                    cond_in_proxy.insert(cname);
                }
            }
            if !is_non_proxy {
                proxy_sec_indices.push(sec_idx);
            }
        }

        for &sec_idx in &proxy_sec_indices {
            if !self.sections[sec_idx].community_lists.is_empty() {
                update_target_lists(
                    &mut self.sections[sec_idx].community_lists,
                    &mut has_google_services_anywhere,
                );
            }
        }
        for cond in &mut self.conditions {
            let cname = cond.id.trim();
            if !cname.is_empty()
                && cond_in_proxy.contains(cname)
                && !cond_in_non_proxy.contains(cname)
                && !cond.community_lists.is_empty()
            {
                update_target_lists(&mut cond.community_lists, &mut has_google_services_anywhere);
            }
        }

        // Handle proxy sections whose `ai_all` and `google_ai` live in separate proxy-only conditions.
        if !has_google_services_anywhere {
            let cond_idx_by_id_owned: HashMap<String, usize> = self
                .conditions
                .iter()
                .enumerate()
                .filter_map(|(idx, c)| {
                    let id = c.id.trim().to_string();
                    (!id.is_empty()).then_some((id, idx))
                })
                .collect();
            for &sec_idx in &proxy_sec_indices {
                if has_google_services_anywhere {
                    break;
                }
                let mut refs_map = HashSet::new();
                collect_cond_refs_recursive(
                    &self.conditions,
                    &cond_idx_by_id_owned
                        .iter()
                        .map(|(k, &v)| (k.as_str(), v))
                        .collect(),
                    &self.sections[sec_idx].condition_refs,
                    &mut refs_map,
                );
                let mut combined: Vec<String> = self.sections[sec_idx].community_lists.clone();
                enum GoogleTarget {
                    Section(usize),
                    Condition(usize),
                }
                let mut google_target = self.sections[sec_idx]
                    .community_lists
                    .iter()
                    .any(|x| x == "google_ai")
                    .then_some(GoogleTarget::Section(sec_idx));

                let mut sorted_refs: Vec<String> = refs_map.into_iter().collect();
                sorted_refs.sort();
                for cname in sorted_refs {
                    if let Some(&c_idx) = cond_idx_by_id_owned.get(&cname) {
                        combined.extend(self.conditions[c_idx].community_lists.iter().cloned());
                        if google_target.is_none()
                            && cond_in_proxy.contains(&cname)
                            && !cond_in_non_proxy.contains(&cname)
                            && self.conditions[c_idx]
                                .community_lists
                                .iter()
                                .any(|x| x == "google_ai")
                        {
                            google_target = Some(GoogleTarget::Condition(c_idx));
                        }
                    }
                }
                if combined.iter().any(|x| x == "ai_all")
                    && combined.iter().any(|x| x == "google_ai")
                    && let Some(target) = google_target
                {
                    let lists = match target {
                        GoogleTarget::Section(idx) => &mut self.sections[idx].community_lists,
                        GoogleTarget::Condition(idx) => &mut self.conditions[idx].community_lists,
                    };
                    if !lists.iter().any(|x| x == "google_services") {
                        lists.push("google_services".to_string());
                        has_google_services_anywhere = true;
                    }
                }
            }
        }

        self.applied_migrations.push(MIGRATION_ID.to_string());
        true
    }

    /// One-shot migration: strip redundant `user_domains` copied onto composite conditions
    /// (`all` / `any` / `not` / `composite` with non-empty `children` or `expression`) when every
    /// section referencing that condition already includes all of those domains in its own
    /// `user_domains` / `domains`.
    ///
    /// Legacy UI and domain-add paths mirrored a section's `user_domains` onto its first
    /// `condition_refs` entry even when that condition was composite. Once `build_condition_rule`
    /// began intersecting parent criteria with child branches via logical `and`, that redundant
    /// copy silently blocked child branches whose domains were not in the copied parent list.
    ///
    /// Intentional parent criteria (domains NOT duplicated on the referencing section) are
    /// preserved untouched.
    pub fn apply_strip_redundant_composite_parent_domains_v1(&mut self) -> bool {
        const MIGRATION_ID: &str = "strip_redundant_composite_parent_domains_v1";
        if self.applied_migrations.iter().any(|m| m == MIGRATION_ID) {
            return false;
        }

        fn normalize_domain_tokens(items: &[String]) -> Vec<String> {
            items
                .iter()
                .flat_map(|raw| raw.split(|c: char| c.is_whitespace() || c == ',' || c == ';'))
                .map(|tok| tok.trim().to_ascii_lowercase())
                .filter(|tok| !tok.is_empty())
                .collect()
        }

        fn section_references_condition(sec: &RoutingSection, cid: &str) -> bool {
            if sec.condition_refs.iter().any(|r| r.trim() == cid) {
                return true;
            }
            if !sec.condition_expression.trim().is_empty()
                && sec
                    .condition_expression
                    .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                    .any(|tok| tok == cid)
            {
                return true;
            }
            sec.condition_refs.is_empty()
                && sec.condition_expression.trim().is_empty()
                && format!("cond_{}", sec.id) == cid
        }

        let section_domain_sets: Vec<(&RoutingSection, std::collections::HashSet<String>)> = self
            .sections
            .iter()
            .map(|sec| {
                let mut set = std::collections::HashSet::new();
                for tok in normalize_domain_tokens(&sec.user_domains) {
                    set.insert(tok);
                }
                for tok in normalize_domain_tokens(&sec.domains) {
                    set.insert(tok);
                }
                (sec, set)
            })
            .collect();

        for cond in &mut self.conditions {
            let has_nested = cond.children.iter().any(|c| !c.trim().is_empty())
                || !cond.expression.trim().is_empty();
            if !cond.is_composite()
                || !has_nested
                || (cond.user_domains.is_empty() && cond.domains.is_empty())
            {
                continue;
            }

            let mut matched_sections = 0usize;
            let mut matched_sets: Vec<&std::collections::HashSet<String>> = Vec::new();
            for (sec, sec_tokens) in &section_domain_sets {
                if section_references_condition(sec, &cond.id) {
                    matched_sections += 1;
                    matched_sets.push(sec_tokens);
                }
            }
            if matched_sections == 0 {
                continue;
            }

            if !cond.user_domains.is_empty() {
                let tok = normalize_domain_tokens(&cond.user_domains);
                if !tok.is_empty()
                    && matched_sets
                        .iter()
                        .all(|sec_tokens| tok.iter().all(|t| sec_tokens.contains(t)))
                {
                    cond.user_domains.clear();
                }
            }
            if !cond.domains.is_empty() {
                let tok = normalize_domain_tokens(&cond.domains);
                if !tok.is_empty()
                    && matched_sets
                        .iter()
                        .all(|sec_tokens| tok.iter().all(|t| sec_tokens.contains(t)))
                {
                    cond.domains.clear();
                }
            }
        }

        self.applied_migrations.push(MIGRATION_ID.to_string());
        true
    }

    /// One-shot migration: separate explicit `domain`/`domains` from auto-detected `user_domains`
    /// on conditions and sections while preserving inline `//` comments in `config_sections.json`.
    pub fn apply_separate_condition_domains_v1(
        &mut self,
        sections_json_path: Option<&Path>,
    ) -> bool {
        const MIGRATION_ID: &str = "separate_condition_domains_v1";
        if self.applied_migrations.iter().any(|m| m == MIGRATION_ID) {
            return false;
        }

        fn deduplicate_pair(
            domains: &mut Vec<String>,
            user_domains: &mut Vec<String>,
            mut obj: Option<&mut serde_json::Map<String, Value>>,
        ) -> bool {
            let mut json_dirty = false;
            if let Some(ref map) = obj {
                for tok in extract_explicit_domain_tokens_from_json_obj(map) {
                    if !domains.iter().any(|d| d.eq_ignore_ascii_case(&tok)) {
                        domains.push(tok);
                    }
                }
            }
            if !domains.is_empty() {
                let explicit_keys: std::collections::HashSet<String> = domains
                    .iter()
                    .map(|d| norm_domain_compare_key(d))
                    .filter(|k| !k.is_empty())
                    .collect();
                if !user_domains.is_empty() {
                    let before_len = user_domains.len();
                    user_domains.retain(|u| !explicit_keys.contains(&norm_domain_compare_key(u)));
                    if let Some(map) = obj.as_deref_mut()
                        && (user_domains.len() != before_len
                            || (user_domains.is_empty() && map.contains_key("user_domains")))
                    {
                        if user_domains.is_empty() {
                            json_dirty |= map.remove("user_domains").is_some();
                        } else {
                            map.insert("user_domains".to_string(), json!(user_domains));
                            json_dirty = true;
                        }
                    }
                } else if let Some(map) = obj
                    && let Some(raw_ud) = map.get("user_domains")
                {
                    let cleaned = clean_domain_tokens_from_json_value(raw_ud);
                    let remaining: Vec<String> = cleaned
                        .into_iter()
                        .filter(|u| !explicit_keys.contains(&norm_domain_compare_key(u)))
                        .collect();
                    if remaining.is_empty() {
                        json_dirty |= map.remove("user_domains").is_some();
                    }
                }
            }
            json_dirty
        }

        let mut loaded_map = sections_json_path
            .filter(|p| p.exists())
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .and_then(|v| match v {
                Value::Object(m) => Some(m),
                _ => None,
            });
        let mut json_dirty = false;

        for cond in &mut self.conditions {
            let obj_opt = loaded_map
                .as_mut()
                .and_then(|m| m.get_mut(&cond.id))
                .and_then(Value::as_object_mut);
            json_dirty |= deduplicate_pair(&mut cond.domains, &mut cond.user_domains, obj_opt);
        }
        for sec in &mut self.sections {
            let obj_opt = loaded_map
                .as_mut()
                .and_then(|m| m.get_mut(&sec.id))
                .and_then(Value::as_object_mut);
            json_dirty |= deduplicate_pair(&mut sec.domains, &mut sec.user_domains, obj_opt);
        }

        if json_dirty && let (Some(sec_path), Some(map)) = (sections_json_path, loaded_map) {
            let _ = crypto_gen::write_json_if_changed(sec_path, &Value::Object(map));
        }

        self.applied_migrations.push(MIGRATION_ID.to_string());
        true
    }

    /// One-shot migration (`section_condition_operator_default_or_v1`):
    /// - Switch sections with `< 2` condition_refs and `condition_operator == "and"` (or `""`) to `"or"`.
    /// - Switch sections with `>= 2` condition_refs, `condition_operator == "and"`, and empty
    ///   `condition_expression` to `"or"` when `>= 2` active referenced conditions contain only
    ///   destination criteria without source/L4 filters (preserving intentional `device AND dest`
    ///   or `TCP AND port` intersections).
    /// - Restore default `community_lists = ["openai", "anthropic", "google_ai"]` on `cond_ai`
    ///   (`name == "AI & Cloud Services"`) if all of its matchers, `children`, and `expression`
    ///   were wiped empty.
    pub fn apply_section_condition_operator_default_or_v1(&mut self) -> bool {
        self.apply_section_condition_operator_default_or_v1_with_json(None)
    }

    pub fn apply_section_condition_operator_default_or_v1_with_json(
        &mut self,
        sections_json_path: Option<&Path>,
    ) -> bool {
        const MIGRATION_ID: &str = "section_condition_operator_default_or_v1";
        if self.applied_migrations.iter().any(|m| m == MIGRATION_ID) {
            return false;
        }

        fn has_tokens(items: &[String]) -> bool {
            items.iter().any(|s| !s.trim().is_empty())
        }

        fn is_empty_builtin_cond_ai(cond: &TrafficCondition) -> bool {
            cond.id.trim() == "cond_ai"
                && cond.name.trim() == "AI & Cloud Services"
                && !cond.invert
                && !has_tokens(&cond.children)
                && cond.expression.trim().is_empty()
                && !has_tokens(&cond.community_lists)
                && !has_tokens(&cond.domains)
                && !cond
                    .domains_raw
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty())
                && !has_tokens(&cond.user_domains)
                && !has_tokens(&cond.exclude_domains)
                && !has_tokens(&cond.user_subnets)
                && !cond
                    .user_subnets_raw
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty())
                && !has_tokens(&cond.exclude_subnets)
                && !has_tokens(&cond.asn_list)
                && !has_tokens(&cond.remote_domain_lists)
                && !has_tokens(&cond.remote_subnet_lists)
                && !has_tokens(&cond.geoip_codes)
                && !has_tokens(&cond.geosite_codes)
                && !has_tokens(&cond.client_ips)
                && !has_tokens(&cond.exclude_client_ips)
                && !has_tokens(&cond.ports)
                && !has_tokens(&cond.source_ports)
                && !has_tokens(&cond.exclude_ports)
                && cond.l4_proto.trim().is_empty()
                && !has_tokens(&cond.protocol)
                && !has_tokens(&cond.excluded_protocol)
                && !has_tokens(&cond.dscp)
                && cond.time_window.trim().is_empty()
                && !has_tokens(&cond.rule_set)
                && !has_tokens(&cond.rule_set_with_subnets)
                && !has_tokens(&cond.domain_ip_lists)
                && !has_tokens(&cond.fully_routed_ips)
                && !has_tokens(&cond.source_macs)
                && !has_tokens(&cond.source_hostnames)
                && !has_tokens(&cond.source_inbounds)
                && !has_tokens(&cond.clash_modes)
        }

        fn is_dest_only_active_condition(cond: &TrafficCondition) -> bool {
            if !cond.enabled || cond.invert || cond.is_composite() {
                return false;
            }
            let has_dest = has_tokens(&cond.community_lists)
                || has_tokens(&cond.domains)
                || cond
                    .domains_raw
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty())
                || has_tokens(&cond.user_domains)
                || has_tokens(&cond.rule_set)
                || has_tokens(&cond.remote_domain_lists)
                || has_tokens(&cond.rule_set_with_subnets)
                || has_tokens(&cond.domain_ip_lists)
                || has_tokens(&cond.remote_subnet_lists)
                || has_tokens(&cond.user_subnets)
                || cond
                    .user_subnets_raw
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty())
                || has_tokens(&cond.geoip_codes)
                || has_tokens(&cond.geosite_codes);
            let has_source_or_l4 = has_tokens(&cond.client_ips)
                || has_tokens(&cond.exclude_client_ips)
                || has_tokens(&cond.source_macs)
                || has_tokens(&cond.source_hostnames)
                || has_tokens(&cond.fully_routed_ips)
                || has_tokens(&cond.ports)
                || has_tokens(&cond.source_ports)
                || has_tokens(&cond.exclude_ports)
                || !cond.l4_proto.trim().is_empty()
                || has_tokens(&cond.protocol)
                || has_tokens(&cond.excluded_protocol)
                || has_tokens(&cond.dscp)
                || has_tokens(&cond.clash_modes)
                || has_tokens(&cond.source_inbounds)
                || !cond.time_window.trim().is_empty();
            has_dest && !has_source_or_l4
        }

        let mut restored_cond_ai = false;
        for cond in &mut self.conditions {
            if is_empty_builtin_cond_ai(cond) {
                cond.community_lists = vec![
                    "openai".to_string(),
                    "anthropic".to_string(),
                    "google_ai".to_string(),
                ];
                restored_cond_ai = true;
            }
        }

        let cond_by_id: HashMap<&str, &TrafficCondition> = self
            .conditions
            .iter()
            .filter_map(|c| {
                let cid = c.id.trim();
                (!cid.is_empty()).then_some((cid, c))
            })
            .collect();

        let mut migrated_section_ids: Vec<String> = Vec::new();
        for sec in &mut self.sections {
            let op = sec.condition_operator.trim();
            let non_empty_refs: Vec<&str> = sec
                .condition_refs
                .iter()
                .map(|r| r.trim())
                .filter(|r| !r.is_empty())
                .collect();
            let should_switch_to_or = if non_empty_refs.len() < 2 {
                op.is_empty() || op.eq_ignore_ascii_case("and")
            } else if op.is_empty() {
                true
            } else if op.eq_ignore_ascii_case("and") && sec.condition_expression.trim().is_empty() {
                let dest_only_cnt = non_empty_refs
                    .iter()
                    .filter(|&&cid| {
                        cond_by_id
                            .get(cid)
                            .copied()
                            .is_some_and(is_dest_only_active_condition)
                    })
                    .count();
                dest_only_cnt >= 2
            } else {
                false
            };

            if should_switch_to_or {
                sec.condition_operator = "or".to_string();
                migrated_section_ids.push(sec.id.clone());
            }
        }

        self.applied_migrations.push(MIGRATION_ID.to_string());

        if let Some(sec_path) = sections_json_path
            && sec_path.exists()
            && let Ok(raw) = std::fs::read_to_string(sec_path)
            && let Ok(Value::Object(mut map)) = serde_json::from_str::<Value>(&raw)
        {
            let mut json_dirty = false;
            if restored_cond_ai
                && let Some(cond_obj) = map.get_mut("cond_ai").and_then(Value::as_object_mut)
            {
                cond_obj.insert(
                    "community_lists".to_string(),
                    json!(["openai", "anthropic", "google_ai"]),
                );
                json_dirty = true;
            }
            for sid in &migrated_section_ids {
                if let Some(sec_obj) = map.get_mut(sid).and_then(Value::as_object_mut) {
                    sec_obj.insert("condition_operator".to_string(), json!("or"));
                    json_dirty = true;
                }
            }
            if let Some(settings_obj) = map.get_mut("settings").and_then(Value::as_object_mut) {
                settings_obj.insert(
                    "applied_migrations".to_string(),
                    json!(self.applied_migrations),
                );
                json_dirty = true;
            }
            if json_dirty {
                let _ = crypto_gen::write_json_if_changed(sec_path, &Value::Object(map));
            }
        }

        true
    }

    /// Collapse duplicate cloned atomic `TrafficCondition` entries (`*_copy*`, `*_2*`, or
    /// matching `"<X> Rules"` labels with identical rule signatures) and rewrite condition
    /// references in sections and composite conditions using token-boundary matching.
    ///
    /// Returns the number of duplicate conditions removed.
    pub fn deduplicate_cloned_conditions(&mut self) -> usize {
        let n = self.conditions.len();
        if n < 2 {
            return 0;
        }

        let mut parent: Vec<usize> = (0..n).collect();
        let mut by_base_sig: HashMap<(String, String), Vec<usize>> = HashMap::new();
        let mut by_name_sig: HashMap<(String, String), Vec<usize>> = HashMap::new();

        for (idx, cond) in self.conditions.iter().enumerate() {
            let Some(sig) = condition_rule_signature(cond) else {
                continue;
            };
            let cid = cond.id.trim();
            if !cid.is_empty() {
                let base = condition_clone_base_id(cid);
                by_base_sig
                    .entry((base, sig.clone()))
                    .or_default()
                    .push(idx);
            }
            let cname = cond.name.trim();
            if cname.ends_with(" Rules") {
                by_name_sig
                    .entry((cname.to_string(), sig))
                    .or_default()
                    .push(idx);
            }
        }

        for indices in by_base_sig.values().chain(by_name_sig.values()) {
            if indices.len() > 1 {
                let first = indices[0];
                for &other in &indices[1..] {
                    cond_uf_union(&mut parent, first, other);
                }
            }
        }

        let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
        for idx in 0..n {
            let root = cond_uf_find(&mut parent, idx);
            groups.entry(root).or_default().push(idx);
        }

        let mut removed_mask = vec![false; n];
        let mut id_remap: HashMap<String, String> = HashMap::new();

        for mut members in groups.into_values() {
            if members.len() < 2 {
                continue;
            }
            members.sort_unstable();

            let canon_idx = members
                .iter()
                .copied()
                .find(|&idx| {
                    let cid = self.conditions[idx].id.trim();
                    !cid.is_empty() && cid == condition_clone_base_id(cid)
                })
                .unwrap_or(members[0]);

            let canon_id = self.conditions[canon_idx].id.trim().to_string();
            if canon_id.is_empty() {
                continue;
            }

            for &idx in &members {
                if idx == canon_idx {
                    continue;
                }
                let dup_id = self.conditions[idx].id.trim();
                if !dup_id.is_empty() && dup_id != canon_id {
                    id_remap.insert(dup_id.to_string(), canon_id.clone());
                }
                removed_mask[idx] = true;
            }
        }

        let before_len = self.conditions.len();
        if !removed_mask.iter().any(|&r| r) {
            return 0;
        }

        let mut idx = 0usize;
        self.conditions.retain(|_| {
            let keep = !removed_mask[idx];
            idx += 1;
            keep
        });
        let removed_count = before_len - self.conditions.len();

        if !id_remap.is_empty() {
            for sec in &mut self.sections {
                sec.condition_refs =
                    remap_cond_ref_vec(std::mem::take(&mut sec.condition_refs), &id_remap);
                if !sec.condition_expression.is_empty() {
                    sec.condition_expression =
                        replace_condition_expression_ids(&sec.condition_expression, &id_remap);
                }
            }
            for cond in &mut self.conditions {
                cond.children = remap_cond_ref_vec(std::mem::take(&mut cond.children), &id_remap);
                if !cond.expression.is_empty() {
                    cond.expression = replace_condition_expression_ids(&cond.expression, &id_remap);
                }
            }
        }

        removed_count
    }

    /// Import router configuration from explicit UCI paths (first readable non-empty wins)
    /// and load subscription node caches from `sub_cache_dir`.
    pub fn import_legacy_router_files_with_cache(
        &mut self,
        uci_paths: &[&Path],
        sub_cache_dir: &Path,
    ) -> usize {
        let raw = uci_paths.iter().find_map(|p| {
            std::fs::read_to_string(p)
                .ok()
                .filter(|s| !s.trim().is_empty())
        });
        let Some(raw) = raw else {
            return 0;
        };
        let blocks = parse_legacy_uci_blocks(&raw);
        let imported = self.import_from_blocks_with_cache(&blocks, sub_cache_dir);
        if imported > 0 {
            self.mark_legacy_uci_imported();
        }
        imported
    }

    /// Import router configuration from `primary` (`/etc/config/tachyon`), falling back to `backup`
    /// (`/etc/tachyon/backup-pre-2.0/tachyon.uci`) if the primary file is absent or empty.
    pub fn import_legacy_router_files_from(&mut self, primary: &Path, backup: &Path) -> usize {
        self.import_legacy_router_files_with_cache(
            &[primary, backup],
            Path::new("/etc/tachyon/subscription-cache"),
        )
    }

    /// Import existing router configuration from `/etc/config/tachyon` (with fallback to
    /// `/etc/tachyon/backup-pre-2.0/tachyon.uci`) and `/etc/tachyon/subscription-cache/*.json`
    /// into native `RouterStoreData` (`tachyon.json`) with zero runtime UCI dependency.
    pub fn import_legacy_router_files(&mut self) -> usize {
        self.import_legacy_router_files_from(
            Path::new("/etc/config/tachyon"),
            Path::new(LEGACY_UCI_BACKUP_PATH),
        )
    }

    /// Synchronize directly from the pure-Rust JSON sections map (`config_sections.json`)
    /// into `RouterStoreData` (`tachyon.json`) with zero UCI dependency.
    pub fn import_from_json_sections(
        &mut self,
        sections_map: &serde_json::Map<String, Value>,
    ) -> usize {
        let had_legacy_marker = self
            .applied_migrations
            .iter()
            .any(|m| m == LEGACY_UCI_IMPORTED_MIGRATION);
        let mut indexed: Vec<(usize, &String, &serde_json::Map<String, Value>)> = sections_map
            .iter()
            .filter_map(|(k, v)| {
                let obj = v.as_object()?;
                let idx = obj
                    .get(".index")
                    .and_then(Value::as_u64)
                    .map(|n| n as usize)
                    .unwrap_or(usize::MAX);
                Some((idx, k, obj))
            })
            .collect();
        indexed.sort_by_key(|(idx, _, _)| *idx);

        let mut blocks = Vec::with_capacity(indexed.len());
        for (_, sec_key, obj) in indexed {
            let kind = obj
                .get(".type")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if kind.is_empty() {
                continue;
            }
            let name = obj
                .get(".name")
                .and_then(Value::as_str)
                .unwrap_or(sec_key.as_str())
                .trim()
                .to_string();
            let mut options = HashMap::new();
            let mut lists = HashMap::new();
            for (k, v) in obj {
                if k.starts_with('.') {
                    continue;
                }
                match v {
                    Value::String(s) => {
                        options.insert(k.clone(), s.clone());
                    }
                    Value::Bool(b) => {
                        options.insert(
                            k.clone(),
                            if *b { "1".to_string() } else { "0".to_string() },
                        );
                    }
                    Value::Number(n) => {
                        options.insert(k.clone(), n.to_string());
                    }
                    Value::Array(arr) => {
                        if arr.iter().any(|item| item.is_object()) {
                            if let Ok(serialized) = serde_json::to_string(v) {
                                options.insert(k.clone(), serialized);
                            }
                        } else {
                            let vec_str: Vec<String> = arr
                                .iter()
                                .filter_map(|item| match item {
                                    Value::String(s) => Some(s.clone()),
                                    Value::Number(n) => Some(n.to_string()),
                                    Value::Bool(b) => {
                                        Some(if *b { "1".to_string() } else { "0".to_string() })
                                    }
                                    _ => None,
                                })
                                .collect();
                            if let Some(first) = vec_str.first() {
                                options.insert(k.clone(), first.clone());
                            }
                            lists.insert(k.clone(), vec_str);
                        }
                    }
                    Value::Object(m) => {
                        if !m.is_empty()
                            && let Ok(serialized) = serde_json::to_string(v)
                        {
                            options.insert(k.clone(), serialized);
                        }
                    }
                    _ => {}
                }
            }
            blocks.push(LegacyUciBlock {
                kind,
                name,
                options,
                lists,
            });
        }
        let imported = self.import_from_blocks_impl(
            &blocks,
            Path::new("/etc/tachyon/subscription-cache"),
            true,
        );
        if had_legacy_marker || imported > 0 {
            self.mark_legacy_uci_imported();
        }
        imported
    }

    /// Reverse-convert `RouterStoreData` (`tachyon.json`) back into a UCI-compatible JSON
    /// sections map (`config_sections.json`), preserving frontend-only fields (e.g.
    /// `ui_prefs_json`) present in `existing`.
    #[allow(dead_code)]
    pub fn to_json_sections(&self, existing: Option<&Value>) -> Value {
        sync_store_to_json_sections(self, existing)
    }

    fn import_from_blocks_with_cache(
        &mut self,
        blocks: &[LegacyUciBlock],
        sub_cache_dir: &Path,
    ) -> usize {
        self.import_from_blocks_impl(blocks, sub_cache_dir, false)
    }

    fn import_from_blocks_impl(
        &mut self,
        blocks: &[LegacyUciBlock],
        sub_cache_dir: &Path,
        reset_omitted_fields: bool,
    ) -> usize {
        if blocks.is_empty() {
            return 0;
        }

        let selector_state: HashMap<String, String> =
            std::fs::read_to_string(runtime_state_dir().join("selector_state.json"))
                .ok()
                .or_else(|| std::fs::read_to_string("/etc/tachyon/selector_state.json").ok())
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default();

        let prev_active_selected: HashMap<String, String> = self
            .sections
            .iter()
            .filter(|s| !s.active_selected_tag.trim().is_empty())
            .map(|s| (s.id.clone(), s.active_selected_tag.trim().to_string()))
            .collect();

        let prev_mode_overrides: HashMap<String, Vec<SectionModeOverride>> = self
            .sections
            .iter()
            .filter(|s| !s.mode_overrides.is_empty())
            .map(|s| (s.id.clone(), s.mode_overrides.clone()))
            .collect();

        let prev_sources: HashMap<String, OutboundSource> = self
            .outbound_sources
            .drain(..)
            .map(|s| (s.id.clone(), s))
            .collect();

        self.sections.clear();
        self.conditions.clear();
        self.outbound_groups.clear();
        self.balancers.clear();
        #[cfg(feature = "server-inbounds")]
        self.servers.clear();
        #[cfg(feature = "parental")]
        self.profiles.clear();
        #[cfg(feature = "parental")]
        self.schedules.clear();
        self.applied_migrations.clear();

        let parse_bool = |v: &str| v == "1" || v.eq_ignore_ascii_case("true") || v == "yes";
        let mut imported = 0usize;
        let mut balancer_section_links: Vec<(String, Vec<String>)> = Vec::new();

        for b in blocks {
            match b.kind.as_str() {
                "settings" => {
                    if reset_omitted_fields {
                        let prev = self.settings.clone();
                        self.settings = GlobalSettings::default();
                        self.settings.config_version = prev.config_version;
                        self.settings.listen_addr = prev.listen_addr;
                        self.settings.listen_port = prev.listen_port;
                        self.settings.web_base_path = prev.web_base_path;
                        self.settings.admin_user = prev.admin_user;
                        self.settings.admin_pass_hash = prev.admin_pass_hash;
                        self.settings.admin_pass_salt = prev.admin_pass_salt;
                        self.settings.session_secret = prev.session_secret;
                        self.settings.panel_auth_enabled = prev.panel_auth_enabled;
                        self.settings.panel_auth_mode = prev.panel_auth_mode;
                        self.settings.core_bin_path = prev.core_bin_path;
                        self.settings.core_config_path = prev.core_config_path;
                        self.settings.rulesets_dir = prev.rulesets_dir;
                        self.settings.clash_api_addr = prev.clash_api_addr;
                        self.settings.clash_api_secret = prev.clash_api_secret;
                        self.settings.agent_api_token = prev.agent_api_token;
                        self.settings.server_subscription_token = prev.server_subscription_token;
                        self.settings.enable_badwan_interface_monitoring =
                            prev.enable_badwan_interface_monitoring;
                        self.settings.badwan_monitored_interfaces =
                            prev.badwan_monitored_interfaces;
                        self.settings.badwan_reload_delay = prev.badwan_reload_delay;
                        self.settings.fallback_wan_main = prev.fallback_wan_main;
                        self.settings.fallback_wan_bootstrap = prev.fallback_wan_bootstrap;
                        self.settings.torrserver_ports = prev.torrserver_ports;
                        self.settings.tailscale_enabled = prev.tailscale_enabled;
                        self.settings.wan_failover_failure_threshold =
                            prev.wan_failover_failure_threshold;
                        self.settings.wan_failover_recovery_threshold =
                            prev.wan_failover_recovery_threshold;
                        self.settings.download_all_presets = prev.download_all_presets;
                        self.settings.engine_variant = prev.engine_variant;
                        self.settings.honeypot_enabled = prev.honeypot_enabled;
                        self.settings.decoy_mode = prev.decoy_mode;
                        self.settings.enable_rag = prev.enable_rag;
                        self.settings.ai_reload_dedup_enabled = prev.ai_reload_dedup_enabled;
                        self.settings.ai_metrics_enabled = prev.ai_metrics_enabled;
                        self.settings.ai_smart_cooldowns_enabled = prev.ai_smart_cooldowns_enabled;
                        self.settings.ai_config_validation_enabled =
                            prev.ai_config_validation_enabled;
                        self.settings.ai_graceful_degradation_enabled =
                            prev.ai_graceful_degradation_enabled;
                        self.settings.ai_adaptive_intervals_enabled =
                            prev.ai_adaptive_intervals_enabled;
                        self.settings.ai_anomaly_detection_enabled =
                            prev.ai_anomaly_detection_enabled;
                        self.settings.ai_anomaly_reconnect_threshold =
                            prev.ai_anomaly_reconnect_threshold;
                        self.settings.section_failover_enabled = prev.section_failover_enabled;
                        self.settings.section_failover_threshold = prev.section_failover_threshold;
                        self.settings.qos_priority_engine = prev.qos_priority_engine;
                        self.settings.service_health_mode = prev.service_health_mode;
                        self.settings.self_heal_mode = prev.self_heal_mode;
                        self.settings.adaptive_probes_enabled = prev.adaptive_probes_enabled;
                        self.settings.routing_profiles = prev.routing_profiles;
                        self.settings.routing_profile_mode = prev.routing_profile_mode;
                        self.settings.active_routing_profile = prev.active_routing_profile;
                        self.settings.webrtc_stun_exceptions = prev.webrtc_stun_exceptions;
                    }
                    let has_key = |k: &str| b.lists.contains_key(k) || b.options.contains_key(k);
                    if let Some(v) = b.opt("proxy_mode") {
                        self.settings.proxy_mode = v.to_string();
                    }
                    if let Some(v) = b.opt("selective_tproxy") {
                        self.settings.selective_tproxy = parse_bool(v);
                    }
                    if has_key("ebpf_interfaces") {
                        self.settings.ebpf_interfaces = b.list("ebpf_interfaces");
                    }
                    if let Some(v) = b.opt("ebpf_auto_fallback_tproxy") {
                        self.settings.ebpf_auto_fallback_tproxy = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ebpf_stats_enabled") {
                        self.settings.ebpf_stats_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ebpf_dscp_enabled") {
                        self.settings.ebpf_dscp_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ebpf_default_dscp") {
                        self.settings.ebpf_default_dscp = v.trim().to_string();
                    }
                    if let Some(v) = b
                        .opt("routing_strategy")
                        .or_else(|| b.opt("global_routing_mode"))
                    {
                        self.settings.routing_strategy = v.to_string();
                    }
                    if let Some(v) = b.opt("default_tunnel_section") {
                        self.settings.default_tunnel_section = v.to_string();
                    }
                    if let Some(v) = b.opt("tun_interface") {
                        self.settings.tun_interface = v.to_string();
                    }
                    if let Some(v) = b.opt("tun_stack") {
                        self.settings.tun_stack = v.to_string();
                    }
                    if let Some(v) = b.opt("tun_auto_route") {
                        self.settings.tun_auto_route = parse_bool(v);
                    }
                    if let Some(v) = b.opt("tun_kill_switch") {
                        self.settings.tun_kill_switch = parse_bool(v);
                    }
                    if let Some(v) = b.opt("tun_mtu").and_then(|s| s.parse().ok()) {
                        self.settings.tun_mtu = v;
                    }
                    if let Some(v) = b.opt("tun_inet4") {
                        let t = v.trim();
                        if !t.is_empty() {
                            self.settings.tun_inet4 = t.to_string();
                        }
                    }
                    if let Some(v) = b.opt("tun_inet6") {
                        self.settings.tun_inet6 = v.trim().to_string();
                    }
                    if let Some(v) = b.opt("tun_gso") {
                        self.settings.tun_gso = parse_bool(v);
                    }
                    if let Some(v) = b.opt("tun_endpoint_independent_nat") {
                        self.settings.tun_endpoint_independent_nat = parse_bool(v);
                    }
                    if let Some(v) = b.opt("tun_udp_timeout") {
                        self.settings.tun_udp_timeout = v.to_string();
                    }
                    if let Some(v) = b.opt("smart_queue").or_else(|| b.opt("sqm_enabled")) {
                        self.settings.smart_queue = parse_bool(v);
                    }
                    if let Some(v) = b.opt("sqm_download_kbps").and_then(|s| s.parse().ok()) {
                        self.settings.sqm_download_kbps = v;
                    }
                    if let Some(v) = b.opt("sqm_upload_kbps").and_then(|s| s.parse().ok()) {
                        self.settings.sqm_upload_kbps = v;
                    }
                    if let Some(v) = b.opt("sqm_interface") {
                        self.settings.sqm_interface = v.to_string();
                    }
                    if let Some(v) = b.opt("qos_cake_diffserv") {
                        self.settings.qos_cake_diffserv = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("qos_inbound_limit_kbps")
                        .and_then(|s| s.trim().parse().ok())
                    {
                        self.settings.qos_inbound_limit_kbps = v;
                    }
                    if let Some(v) = b.opt("tcp_profile") {
                        self.settings.tcp_profile = normalize_tcp_profile(v);
                    }
                    if let Some(v) = b.opt("tcp_bbr") {
                        self.settings.tcp_bbr = parse_bool(v);
                    }
                    if let Some(v) = b.opt("selector_auto_failover") {
                        self.settings.selector_auto_failover = parse_bool(v);
                    }
                    let src_ifaces = b.clean_tokens(&["source_network_interfaces"]);
                    if !src_ifaces.is_empty()
                        || (reset_omitted_fields && has_key("source_network_interfaces"))
                    {
                        self.settings.source_network_interfaces = src_ifaces;
                    }
                    if let Some(mode) = b.opt("keenetic_policy_mode") {
                        self.settings.keenetic_policy_mode = mode.to_string();
                    }
                    if has_key("keenetic_policy_ids") || self.settings.keenetic_policy_mode == "all"
                    {
                        self.settings.keenetic_policy_ids =
                            b.clean_tokens(&["keenetic_policy_ids"]);
                    }
                    let excluded_ips = b.clean_tokens(&["excluded_ips"]);
                    if !excluded_ips.is_empty() || (reset_omitted_fields && has_key("excluded_ips"))
                    {
                        self.settings.excluded_ips = excluded_ips;
                    }
                    if let Some(v) = b.opt("cache_path") {
                        let trimmed = v.trim();
                        if trimmed.starts_with("/tmp/") || trimmed.starts_with("/var/run/") {
                            self.settings.cache_path = trimmed.to_string();
                        } else {
                            self.settings.cache_path = "/tmp/tachyon-core/cache.db".to_string();
                        }
                    }
                    if let Some(v) = b.opt("enable_output_network_interface") {
                        self.settings.enable_output_network_interface = parse_bool(v);
                    }
                    if let Some(v) = b.opt("mwan3_compat") {
                        self.settings.mwan3_compat = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_router_connections") {
                        self.settings.show_router_connections = parse_bool(v);
                    }
                    if let Some(v) = b.opt("output_network_interface") {
                        self.settings.output_network_interface = v.to_string();
                    }
                    if let Some(v) = b.opt("ipv6_leak_guard") {
                        self.settings.ipv6_leak_guard = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ipv6_mode") {
                        self.settings.ipv6_mode = normalize_ipv6_mode(v);
                        self.settings.enable_ipv6 = self.settings.ipv6_mode == "dual_stack";
                    } else if let Some(v) = b.opt("enable_ipv6") {
                        let en = parse_bool(v);
                        self.settings.enable_ipv6 = en;
                        self.settings.ipv6_mode = if en {
                            "dual_stack".to_string()
                        } else {
                            "off".to_string()
                        };
                    }
                    if let Some(v) = b.opt("enable_yacd") {
                        self.settings.enable_yacd = parse_bool(v);
                    }
                    if let Some(v) = b.opt("enable_yacd_wan_access") {
                        self.settings.enable_yacd_wan_access = parse_bool(v);
                    }
                    if let Some(v) = b.opt("yacd_secret_key") {
                        self.settings.yacd_secret_key = v.to_string();
                    } else if reset_omitted_fields {
                        self.settings.yacd_secret_key.clear();
                    }
                    if let Some(v) = b.opt("dns_type") {
                        self.settings.dns_type = v.to_string();
                    }
                    let dns_srvs = b.list("dns_server");
                    if !dns_srvs.is_empty() || (reset_omitted_fields && has_key("dns_server")) {
                        self.settings.dns_servers = dns_srvs;
                    }
                    let boot_srvs = b.list("bootstrap_dns_server");
                    if !boot_srvs.is_empty()
                        || (reset_omitted_fields && has_key("bootstrap_dns_server"))
                    {
                        self.settings.bootstrap_dns_servers = boot_srvs;
                    }
                    let fb_srvs = b.list("dns_fallback_server");
                    if !fb_srvs.is_empty() || reset_omitted_fields {
                        self.settings.dns_fallback_servers = fb_srvs;
                    }
                    if let Some(v) = b.opt("fallback_dns_server") {
                        self.settings.fallback_dns_server = v.to_string();
                    } else if reset_omitted_fields {
                        self.settings.fallback_dns_server.clear();
                    }
                    if let Some(v) = b.opt("fallback_wan_main") {
                        self.settings.fallback_wan_main = parse_bool(v);
                    }
                    if let Some(v) = b.opt("fallback_wan_bootstrap") {
                        self.settings.fallback_wan_bootstrap = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dns_strategy") {
                        self.settings.dns_strategy = normalize_dns_strategy(v);
                    }
                    if let Some(v) = b.opt("dns_upstream_mode") {
                        self.settings.dns_upstream_mode = v.to_string();
                    }
                    if let Some(v) = b.opt("dns_rewrite_ttl").and_then(|s| s.parse().ok()) {
                        self.settings.dns_rewrite_ttl = v;
                    }
                    if let Some(v) = b.opt("dns_check_interval") {
                        self.settings.dns_check_interval = v.to_string();
                    }
                    if let Some(v) = b.opt("dns_recovery_check_interval") {
                        self.settings.dns_recovery_check_interval = v.to_string();
                    }
                    if let Some(v) = b.opt("dns_check_timeout") {
                        self.settings.dns_check_timeout = v.to_string();
                    }
                    if let Some(v) = b.opt("dns_failure_threshold").and_then(|s| s.parse().ok()) {
                        self.settings.dns_failure_threshold = v;
                    }
                    if let Some(v) = b.opt("dns_recovery_threshold").and_then(|s| s.parse().ok()) {
                        self.settings.dns_recovery_threshold = v;
                    }
                    if let Some(v) = b.opt("dns_detour_enabled") {
                        self.settings.dns_detour_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dns_detour_section") {
                        self.settings.dns_detour_section = v.to_string();
                    }
                    if let Some(v) = b.opt("dns_local_cache") {
                        self.settings.dns_local_cache = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dns_turbo_cache") {
                        self.settings.dns_turbo_cache = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dns_cache_size").and_then(|s| s.parse().ok()) {
                        self.settings.dns_cache_size = v;
                    }
                    if let Some(v) = b.opt("dns_doq_ech") {
                        self.settings.dns_doq_ech = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dns_optimistic") {
                        self.settings.dns_optimistic = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dns_optimistic_timeout") {
                        self.settings.dns_optimistic_timeout = v.trim().to_string();
                    }
                    if let Some(v) = b.opt("dns_serve_stale") {
                        self.settings.dns_serve_stale = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dns_serve_stale_timeout") {
                        self.settings.dns_serve_stale_timeout = v.trim().to_string();
                    }
                    if let Some(v) = b.opt("store_rdrc") {
                        self.settings.store_rdrc = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dns_mdns_enabled") {
                        self.settings.dns_mdns_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dns_dhcp_fallback") {
                        self.settings.dns_dhcp_fallback = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dns_response_guard") {
                        self.settings.dns_response_guard = parse_bool(v);
                    }
                    if has_key("dns_response_spoof_rcodes") {
                        let list = b.clean_tokens(&["dns_response_spoof_rcodes"]);
                        if !list.is_empty() || reset_omitted_fields {
                            self.settings.dns_response_spoof_rcodes = list;
                        }
                    }
                    if has_key("dns_response_spoof_answers") {
                        self.settings.dns_response_spoof_answers =
                            b.raw_list("dns_response_spoof_answers");
                    }
                    if let Some(v) = b.opt("core_overlay_path") {
                        self.settings.core_overlay_path = v.trim().to_string();
                    }
                    if let Some(v) = b.opt("clash_mode") {
                        let clean = v.trim();
                        if !clean.is_empty() {
                            self.settings.clash_mode = clean.to_string();
                        }
                    }
                    if let Some(raw_profiles) = b
                        .opt("routing_profiles_json")
                        .or_else(|| b.opt("routing_profiles"))
                        && let Some(parsed) = parse_routing_profiles_json(raw_profiles)
                    {
                        self.settings.routing_profiles = parsed;
                    }
                    if let Some(v) = b.opt("routing_profile_mode") {
                        self.settings.routing_profile_mode =
                            if v.trim().eq_ignore_ascii_case("manual") {
                                "manual".to_string()
                            } else {
                                "auto".to_string()
                            };
                    }
                    if let Some(v) = b.opt("active_routing_profile") {
                        self.settings.active_routing_profile =
                            normalize_profile_slug(v).unwrap_or_default();
                    }
                    if let Some(v) = b.opt("dns_strip_svcb_hints") {
                        self.settings.dns_strip_svcb_hints = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dns_desync_doh_dot") {
                        self.settings.dns_desync_doh_dot = parse_bool(v);
                    }
                    if let Some(v) = b.opt("fakeip_enabled") {
                        self.settings.fakeip_enabled = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("fakeip_inet4_range")
                        .or_else(|| b.opt("fakeip_range"))
                    {
                        self.settings.fakeip_inet4_range = v.to_string();
                    }
                    if let Some(v) = b.opt("fakeip_inet6_range") {
                        self.settings.fakeip_inet6_range = v.to_string();
                    }
                    let fip_ex = b.list("fakeip_exclude");
                    if !fip_ex.is_empty() || (reset_omitted_fields && has_key("fakeip_exclude")) {
                        self.settings.fakeip_exclude = fip_ex;
                    }
                    if let Some(v) = b.opt("dont_touch_dhcp") {
                        self.settings.dont_touch_dhcp = parse_bool(v);
                    }
                    if let Some(v) = b.opt("hosts_enabled") {
                        self.settings.hosts_enabled = parse_bool(v);
                    }
                    let h_urls = b.list("hosts_list_urls");
                    if !h_urls.is_empty() || (reset_omitted_fields && has_key("hosts_list_urls")) {
                        self.settings.hosts_list_urls = h_urls;
                    }
                    if let Some(v) = b.opt("hosts_list_auto_update") {
                        self.settings.hosts_list_auto_update = parse_bool(v);
                    }
                    if let Some(v) = b.opt("hosts_list_update_interval") {
                        self.settings.hosts_list_update_interval = v.to_string();
                    }
                    let s_hosts = b.list("static_hosts");
                    if !s_hosts.is_empty() || (reset_omitted_fields && has_key("static_hosts")) {
                        self.settings.static_hosts = s_hosts;
                    }
                    if let Some(v) = b.opt("lite_mode") {
                        self.settings.lite_mode = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ui_mode") {
                        self.settings.ui_mode = normalize_ui_mode(v);
                    }
                    if let Some(v) = b.opt("sidebar_pos") {
                        self.settings.sidebar_pos = v.to_string();
                    }
                    if let Some(v) = b.opt("accent_theme").or_else(|| b.opt("theme_accent")) {
                        self.settings.accent_theme = v.to_string();
                    }
                    if let Some(v) = b.opt("lang").or_else(|| b.opt("language")) {
                        self.settings.lang = v.to_string();
                    }
                    if let Some(v) = b.opt("default_tab") {
                        self.settings.default_tab = v.to_string();
                    }
                    let t_order = b.list("tab_order");
                    if !t_order.is_empty() || (reset_omitted_fields && has_key("tab_order")) {
                        self.settings.tab_order = t_order;
                    }
                    if let Some(v) = b.opt("sidebar_collapsed") {
                        self.settings.sidebar_collapsed = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dashboard_preset") {
                        self.settings.dashboard_preset = v.to_string();
                    }
                    if let Some(v) = b.opt("dashboard_widgets_json") {
                        self.settings.dashboard_widgets_json = v.to_string();
                    }
                    if let Some(v) = b.opt("studio_views_json") {
                        self.settings.studio_views_json = v.to_string();
                    }
                    if b.lists.contains_key("hidden_tabs") || b.options.contains_key("hidden_tabs")
                    {
                        self.settings.hidden_tabs = b.list("hidden_tabs");
                    }
                    if let Some(v) = b.opt("show_tab_dashboard") {
                        self.settings.show_tab_dashboard = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("show_tab_section")
                        .or_else(|| b.opt("show_tab_sections"))
                    {
                        self.settings.show_tab_section = parse_bool(v);
                    }
                    if let Some(v) = b.opt_any(&["show_tab_servers", "show_tab_server"]) {
                        self.settings.show_tab_server = parse_bool(v);
                    }
                    if let Some(v) = b.opt_any(&["show_tab_profiles", "show_tab_profile"]) {
                        self.settings.show_tab_profile = parse_bool(v);
                    }
                    if let Some(v) = b.opt_any(&["show_tab_parental", "show_tab_schedule"]) {
                        self.settings.show_tab_schedule = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_guest_mode") {
                        self.settings.show_tab_guest_mode = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_local_devices") {
                        self.settings.show_tab_local_devices = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_monitoring") {
                        self.settings.show_tab_monitoring = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_diagnostic") {
                        self.settings.show_tab_diagnostic = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_updates") {
                        self.settings.show_tab_updates = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_telegram") {
                        self.settings.show_tab_telegram = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_outbounds") {
                        self.settings.show_tab_outbounds = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_conditions") {
                        self.settings.show_tab_conditions = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_balancers") {
                        self.settings.show_tab_balancers = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_settings_dns") {
                        self.settings.show_tab_settings_dns = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_settings_network") {
                        self.settings.show_tab_settings_network = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_settings_services") {
                        self.settings.show_tab_settings_services = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_settings_advanced") {
                        self.settings.show_tab_settings_advanced = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_settings_ai") {
                        self.settings.show_tab_settings_ai = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_settings_updates") {
                        self.settings.show_tab_settings_updates = parse_bool(v);
                    }
                    if let Some(v) = b.opt("disable_quic_mode") {
                        let m = v.trim().to_ascii_lowercase();
                        match m.as_str() {
                            "all" => {
                                self.settings.disable_quic = true;
                                self.settings.disable_quic_mode = "all".to_string();
                            }
                            "tunneled" | "proxied" => {
                                self.settings.disable_quic = true;
                                self.settings.disable_quic_mode = "tunneled".to_string();
                            }
                            "off" => {
                                self.settings.disable_quic = false;
                                self.settings.disable_quic_mode = "off".to_string();
                            }
                            _ => {
                                self.settings.disable_quic_mode = m;
                            }
                        }
                    }
                    if let Some(v) = b.opt("disable_quic") {
                        let norm = v.trim().to_ascii_lowercase();
                        match norm.as_str() {
                            "all" => {
                                self.settings.disable_quic = true;
                                self.settings.disable_quic_mode = "all".to_string();
                            }
                            "tunneled" | "proxied" => {
                                self.settings.disable_quic = true;
                                self.settings.disable_quic_mode = "tunneled".to_string();
                            }
                            "0" | "false" | "no" | "off" => {
                                self.settings.disable_quic = false;
                                self.settings.disable_quic_mode = "off".to_string();
                            }
                            _ => {
                                self.settings.disable_quic = true;
                                if matches!(self.settings.disable_quic_mode.as_str(), "" | "off") {
                                    self.settings.disable_quic_mode = "all".to_string();
                                }
                            }
                        }
                    }
                    if let Some(v) = b.opt("block_doh") {
                        self.settings.block_doh = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dns_intercept_all") {
                        let mode = normalize_auto_mode(v);
                        self.settings.dns_intercept_all_mode = mode.clone();
                        self.settings.dns_intercept_all = mode == "1";
                    }
                    if let Some(v) = b.opt("webrtc_leak_protect") {
                        let mode = normalize_auto_mode(v);
                        self.settings.webrtc_leak_protect_mode = mode.clone();
                        self.settings.webrtc_leak_protect = mode == "1";
                    }
                    if let Some(raw_exc) = b
                        .opt("webrtc_stun_exceptions_json")
                        .or_else(|| b.opt("webrtc_stun_exceptions"))
                        && let Some(parsed) = parse_webrtc_stun_exceptions_json(raw_exc)
                    {
                        self.settings.webrtc_stun_exceptions = parsed;
                    }
                    if let Some(v) = b.opt("tailscale_web_access") {
                        self.settings.tailscale_web_access = normalize_auto_mode(v);
                    }
                    if let Some(v) = b.opt("luci_launcher_url") {
                        self.settings.luci_launcher_url = normalize_luci_launcher_url(v);
                    }
                    if let Some(v) = b.opt("luci_launcher_auto_open") {
                        self.settings.luci_launcher_auto_open = parse_bool(v);
                    }
                    if let Some(v) = b.opt("route_router_traffic") {
                        self.settings.route_router_traffic = parse_bool(v);
                    }
                    if let Some(v) = b.opt("route_router_traffic_section") {
                        self.settings.route_router_traffic_section = v.to_string();
                    }
                    if let Some(v) = b.opt("wifi_calling_direct") {
                        self.settings.wifi_calling_direct = parse_bool(v);
                    }
                    if let Some(v) = b.opt("corporate_vpn_direct") {
                        self.settings.corporate_vpn_direct = parse_bool(v);
                    }
                    let corp_gws = b.list("corporate_vpn_gateways");
                    if !corp_gws.is_empty()
                        || (reset_omitted_fields && has_key("corporate_vpn_gateways"))
                    {
                        self.settings.corporate_vpn_gateways = corp_gws;
                    }
                    if let Some(v) = b.opt("isolate_p2p").or_else(|| b.opt("torrent_isolation")) {
                        self.settings.isolate_p2p = parse_bool(v);
                    }
                    if let Some(v) = b.opt("bittorrent_policy") {
                        self.settings.bittorrent_policy = v.to_string();
                    }
                    if let Some(v) = b.opt("p2p_ports") {
                        self.settings.p2p_ports = v.to_string();
                    }
                    if let Some(v) = b.opt("direct_bypass_enabled") {
                        self.settings.direct_bypass_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("direct_bypass_port").and_then(|s| s.parse().ok()) {
                        self.settings.direct_bypass_port = v;
                    }
                    if let Some(v) = b
                        .opt("game_console_optimizer")
                        .or_else(|| b.opt("console_gaming_mode"))
                    {
                        self.settings.game_console_optimizer = parse_bool(v);
                    }
                    let gc_ips = b.list("game_console_ips");
                    if !gc_ips.is_empty() || (reset_omitted_fields && has_key("game_console_ips")) {
                        self.settings.game_console_ips = gc_ips;
                    }
                    if let Some(v) = b.opt("exclude_ntp") {
                        self.settings.exclude_ntp = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("torrserver_direct_enabled")
                        .or_else(|| b.opt("torrserver_direct"))
                    {
                        self.settings.torrserver_direct_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("stream_enabled") {
                        self.settings.stream_enabled = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("stream_port")
                        .and_then(|s| s.trim().parse::<u16>().ok())
                        && v >= 1
                    {
                        self.settings.stream_port = v;
                    }
                    if let Some(v) = b.opt("enable_watchdog") {
                        self.settings.enable_watchdog = parse_bool(v);
                    }
                    if let Some(v) = b.opt("emergency_direct_bypass") {
                        self.settings.emergency_direct_bypass = parse_bool(v);
                    }
                    if let Some(v) = b.opt("wan_failover_enabled") {
                        self.settings.wan_failover_enabled = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("wan_failover_failure_threshold")
                        .and_then(|s| s.parse().ok())
                    {
                        self.settings.wan_failover_failure_threshold = v;
                    }
                    if let Some(v) = b
                        .opt("wan_failover_recovery_threshold")
                        .and_then(|s| s.parse().ok())
                    {
                        self.settings.wan_failover_recovery_threshold = v;
                    }
                    if let Some(v) = b.opt("section_failover_enabled") {
                        self.settings.section_failover_enabled = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("section_failover_threshold")
                        .and_then(|s| s.parse().ok())
                    {
                        self.settings.section_failover_threshold = v;
                    }
                    if let Some(v) = b.opt("service_health_mode") {
                        self.settings.service_health_mode = v.to_string();
                    }
                    if let Some(v) = b.opt("self_heal_mode") {
                        self.settings.self_heal_mode = normalize_self_heal_mode(v).to_string();
                    }
                    if let Some(v) = b.opt("adaptive_probes_enabled") {
                        self.settings.adaptive_probes_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("wan_failover_primary") {
                        self.settings.wan_failover_primary = v.to_string();
                    }
                    if let Some(v) = b.opt("wan_failover_backup") {
                        self.settings.wan_failover_backup = v.to_string();
                    }
                    let wf_hosts = b.list("wan_failover_probe_hosts");
                    if !wf_hosts.is_empty()
                        || (reset_omitted_fields && has_key("wan_failover_probe_hosts"))
                    {
                        self.settings.wan_failover_probe_hosts = wf_hosts;
                    }
                    if let Some(v) = b.opt("recovery_bypass") {
                        self.settings.recovery_bypass = parse_bool(v);
                    }
                    if let Some(v) = b.opt("router_name") {
                        self.settings.router_name = v.trim().to_string();
                    } else if reset_omitted_fields {
                        self.settings.router_name.clear();
                    }
                    if let Some(v) = b.opt("memory_limit_mb").and_then(|s| s.parse().ok()) {
                        self.settings.memory_limit_mb = v;
                    }
                    if let Some(v) = b.opt("log_level") {
                        self.settings.log_level = normalize_core_log_level(v).to_string();
                    }
                    if let Some(v) = b.opt("smart_detect") {
                        self.settings.smart_detect = parse_bool(v);
                    }
                    if let Some(v) = b.opt("smart_detect_mode") {
                        self.settings.smart_detect_mode = v.to_string();
                    }
                    self.settings.smart_detect_section = b
                        .opt("smart_detect_section")
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    self.settings.smart_detect_sections = b.list("smart_detect_sections");
                    if let Some(v) = b.opt("smart_detect_expand_to_root") {
                        self.settings.smart_detect_expand_to_root = parse_bool(v);
                    }
                    self.settings.smart_detect_exclude = b.list("smart_detect_exclude");
                    self.settings.smart_detect_exclude_lists = b.list("smart_detect_exclude_lists");
                    if let Some(v) = b.opt("ai_persistent_smart_detect") {
                        self.settings.ai_persistent_smart_detect = parse_bool(v);
                    }
                    if let Some(v) = b.opt("list_update_enabled") {
                        self.settings.list_update_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("update_interval") {
                        self.settings.update_interval = v.to_string();
                    }
                    if let Some(v) = b.opt("github_mirror") {
                        self.settings.github_mirror = v.to_string();
                    }
                    if let Some(v) = b.opt("github_token") {
                        self.settings.github_token = v.to_string();
                    }
                    if let Some(v) = b.opt("download_lists_via_proxy") {
                        self.settings.download_lists_via_proxy = parse_bool(v);
                    }
                    if let Some(v) = b.opt("download_lists_via_proxy_section") {
                        self.settings.download_lists_via_proxy_section = v.to_string();
                    }
                    if let Some(v) = b.opt("download_components_via_proxy") {
                        self.settings.download_components_via_proxy = parse_bool(v);
                    }
                    if let Some(v) = b.opt("download_components_via_proxy_section") {
                        self.settings.download_components_via_proxy_section = v.to_string();
                    }
                    if let Some(v) = b.opt("warp_proxy_section") {
                        self.settings.warp_proxy_section = v.trim().to_string();
                    }
                    if let Some(v) = b.opt("component_update_channel") {
                        self.settings.component_update_channel =
                            crate::updater::normalize_update_channel(v).to_string();
                    }
                    if let Some(v) = b.opt("component_update_check_enabled") {
                        self.settings.component_update_check_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("component_update_check_interval") {
                        self.settings.component_update_check_interval = v.to_string();
                    }
                    if let Some(v) = b.opt("component_auto_update_enabled") {
                        self.settings.component_auto_update_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("component_auto_update_mode") {
                        self.settings.component_auto_update_mode =
                            normalize_component_auto_update_mode(v);
                    }
                    if let Some(v) = b.opt("component_auto_update_time") {
                        self.settings.component_auto_update_time = v.trim().to_string();
                    }
                    if let Some(v) = b.opt("component_auto_update_window_start") {
                        self.settings.component_auto_update_window_start = v.trim().to_string();
                    } else if reset_omitted_fields {
                        self.settings.component_auto_update_window_start.clear();
                    }
                    if let Some(v) = b.opt("component_auto_update_window_end") {
                        self.settings.component_auto_update_window_end = v.trim().to_string();
                    } else if reset_omitted_fields {
                        self.settings.component_auto_update_window_end.clear();
                    }
                    if let Some(v) = b.opt("component_auto_update_max_connections")
                        && let Ok(n) = v.trim().parse::<u32>()
                    {
                        self.settings.component_auto_update_max_connections = n;
                    }
                    if let Some(v) = b.opt("component_auto_update_max_clients")
                        && let Ok(n) = v.trim().parse::<u32>()
                    {
                        self.settings.component_auto_update_max_clients = n;
                    }
                    let auto_targets = b.list("component_auto_update_targets");
                    if !auto_targets.is_empty()
                        || (reset_omitted_fields && has_key("component_auto_update_targets"))
                    {
                        self.settings.component_auto_update_targets = auto_targets;
                    }
                    if let Some(v) = b.opt("component_backup_enabled") {
                        self.settings.component_backup_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("safe_update_enabled") {
                        self.settings.safe_update_enabled = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("safe_update_confirm_mins")
                        .and_then(|s| s.trim().parse::<u16>().ok())
                    {
                        self.settings.safe_update_confirm_mins =
                            normalize_safe_update_confirm_mins(v);
                    }
                    if let Some(v) = b.opt("latency_test_url") {
                        self.settings.latency_test_url = v.to_string();
                    }
                    if let Some(v) = b.opt("latency_test_mode") {
                        self.settings.latency_test_mode = v.to_string();
                    }
                    if let Some(v) = b.opt("auto_heal_enabled") {
                        self.settings.auto_heal_enabled = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("auto_heal_interval_mins")
                        .and_then(|s| s.parse().ok())
                    {
                        self.settings.auto_heal_interval_mins = v;
                    }
                    if let Some(v) = b.opt("enable_ai_doctor") {
                        self.settings.enable_ai_doctor = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ai_doctor_provider") {
                        self.settings.ai_doctor_provider = v.to_string();
                    }
                    if let Some(v) = b.opt("ai_doctor_model") {
                        self.settings.ai_doctor_model = v.to_string();
                    }
                    if let Some(v) = b.opt("ai_doctor_api_key") {
                        self.settings.ai_doctor_api_key = v.to_string();
                    }
                    if let Some(v) = b
                        .opt("ai_doctor_custom_url")
                        .or_else(|| b.opt("ai_doctor_base_url"))
                    {
                        self.settings.ai_doctor_custom_url = v.to_string();
                    }
                    if let Some(v) = b.opt("ai_doctor_lang") {
                        self.settings.ai_doctor_lang = v.to_string();
                    }
                    if let Some(v) = b.opt("ai_temperature").and_then(|s| s.parse().ok()) {
                        self.settings.ai_temperature = v;
                    }
                    if let Some(v) = b.opt("ai_max_tokens").and_then(|s| s.parse().ok()) {
                        self.settings.ai_max_tokens = v;
                    }
                    if let Some(v) = b
                        .opt("ai_doctor_timeout")
                        .and_then(|s| s.parse::<u64>().ok())
                    {
                        self.settings.ai_doctor_timeout = v.clamp(10, 300);
                    }
                    if let Some(v) = b.opt("dns_fastest_ip") {
                        self.settings.dns_fastest_ip = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("dns_fastest_ip_timeout_ms")
                        .and_then(|s| s.parse::<u64>().ok())
                    {
                        self.settings.dns_fastest_ip_timeout_ms = v.clamp(50, 5000);
                    }
                    if let Some(v) = b.opt("dns_reverse_mapping") {
                        self.settings.dns_reverse_mapping = parse_bool(v);
                    }
                    let sniff_ips_excluded = b.clean_tokens(&["sniff_ips_excluded"]);
                    if !sniff_ips_excluded.is_empty()
                        || (reset_omitted_fields && has_key("sniff_ips_excluded"))
                    {
                        self.settings.sniff_ips_excluded = sniff_ips_excluded;
                    }
                    let sniff_domains_excluded = b.clean_tokens(&["sniff_domains_excluded"]);
                    if !sniff_domains_excluded.is_empty()
                        || (reset_omitted_fields && has_key("sniff_domains_excluded"))
                    {
                        self.settings.sniff_domains_excluded = sniff_domains_excluded;
                    }
                    if let Some(v) = b.opt("desync_addr_health") {
                        self.settings.desync_addr_health = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("desync_addr_fail_threshold")
                        .and_then(|s| s.parse::<u32>().ok())
                    {
                        self.settings.desync_addr_fail_threshold = v.clamp(1, 10);
                    }
                    if let Some(v) = b
                        .opt("desync_addr_quarantine_secs")
                        .and_then(|s| s.parse::<u64>().ok())
                    {
                        self.settings.desync_addr_quarantine_secs = v.clamp(60, 7200);
                    }
                    if let Some(v) = b.opt("desync_addr_probe_attribution") {
                        self.settings.desync_addr_probe_attribution = parse_bool(v);
                    }
                    if let Some(v) = b.opt("priority_desync_degradation_failover") {
                        self.settings.priority_desync_degradation_failover = parse_bool(v);
                    }
                    if let Some(v) = b.opt("desync_extra") {
                        self.settings.desync_extra = v.to_string();
                    }
                    if let Some(v) = b
                        .opt("ai_metrics_retention_hours")
                        .and_then(|s| s.parse().ok())
                    {
                        self.settings.ai_metrics_retention_hours = v;
                    }
                    if let Some(v) = b.opt("ai_reload_dedup_enabled") {
                        self.settings.ai_reload_dedup_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ai_metrics_enabled") {
                        self.settings.ai_metrics_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ai_smart_cooldowns_enabled") {
                        self.settings.ai_smart_cooldowns_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ai_config_validation_enabled") {
                        self.settings.ai_config_validation_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ai_graceful_degradation_enabled") {
                        self.settings.ai_graceful_degradation_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ai_adaptive_intervals_enabled") {
                        self.settings.ai_adaptive_intervals_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ai_anomaly_detection_enabled") {
                        self.settings.ai_anomaly_detection_enabled = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("ai_anomaly_reconnect_threshold")
                        .and_then(|s| s.parse::<u32>().ok())
                    {
                        self.settings.ai_anomaly_reconnect_threshold = v.clamp(1, 1000);
                    }
                    if let Some(v) = b.opt("enable_rag") {
                        self.settings.enable_rag = parse_bool(v);
                    }
                    if let Some(v) = b.opt("qos_priority_engine") {
                        self.settings.qos_priority_engine = v.to_string();
                    }
                    if let Some(v) = b.opt("honeypot_enabled") {
                        self.settings.honeypot_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("decoy_mode") {
                        self.settings.decoy_mode = v.to_string();
                    }
                    if let Some(v) = b.opt("enable_badwan_interface_monitoring") {
                        self.settings.enable_badwan_interface_monitoring = parse_bool(v);
                    }
                    let badwan_ifaces = b.list("badwan_monitored_interfaces");
                    if !badwan_ifaces.is_empty()
                        || (reset_omitted_fields && has_key("badwan_monitored_interfaces"))
                    {
                        self.settings.badwan_monitored_interfaces = badwan_ifaces;
                    }
                    if let Some(v) = b
                        .opt("badwan_reload_delay")
                        .and_then(|s| s.parse::<u32>().ok())
                    {
                        self.settings.badwan_reload_delay = v;
                    }
                    let torr_ports: Vec<u16> = b
                        .list("torrserver_ports")
                        .into_iter()
                        .flat_map(|s| {
                            s.split([',', ' '])
                                .filter_map(|p| p.trim().parse::<u16>().ok())
                                .collect::<Vec<_>>()
                        })
                        .collect();
                    if !torr_ports.is_empty()
                        || (reset_omitted_fields && has_key("torrserver_ports"))
                    {
                        self.settings.torrserver_ports = torr_ports;
                    }
                    if let Some(v) = b.opt("tailscale_enabled") {
                        self.settings.tailscale_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("download_all_presets") {
                        self.settings.download_all_presets = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ai_proxy_health_enabled") {
                        self.settings.ai_proxy_health_enabled = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("ai_proxy_health_interval")
                        .and_then(|s| s.parse().ok())
                    {
                        self.settings.ai_proxy_health_interval = v;
                    }
                    if let Some(v) = b
                        .opt("ai_proxy_health_fail_threshold")
                        .and_then(|s| s.parse().ok())
                    {
                        self.settings.ai_proxy_health_fail_threshold = v;
                    }
                    if let Some(v) = b.opt("ai_proxy_health_url") {
                        self.settings.ai_proxy_health_url = v.to_string();
                    }
                    if let Some(v) = b.opt("ai_dns_continuous_enabled") {
                        self.settings.ai_dns_continuous_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ai_dns_interval").and_then(|s| s.parse().ok()) {
                        self.settings.ai_dns_interval = v;
                    }
                    if let Some(v) = b.opt("server_subscription_enabled") {
                        self.settings.server_subscription_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("server_subscription_token") {
                        self.settings.server_subscription_token = v.to_string();
                    }
                    if let Some(v) = b.opt("server_subscription_host") {
                        self.settings.server_subscription_host = v.to_string();
                    }
                    if let Some(v) = b.opt("server_subscription_format") {
                        self.settings.server_subscription_format = v.to_string();
                    }
                    if let Some(v) = b.opt("server_subscription_title") {
                        self.settings.server_subscription_title = v.to_string();
                    }
                    if let Some(v) = b.opt("server_subscription_mode") {
                        self.settings.server_subscription_mode =
                            if v.trim().eq_ignore_ascii_case("selected") {
                                "selected".to_string()
                            } else {
                                "all".to_string()
                            };
                    }
                    let sub_srvs = b.list("server_subscription_servers");
                    if !sub_srvs.is_empty()
                        || has_key("server_subscription_servers")
                        || (has_key("server_subscription_mode")
                            && self.settings.server_subscription_mode == "selected")
                    {
                        self.settings.server_subscription_servers = sub_srvs;
                    }
                    if let Some(v) = b.opt("server_subscription_scheme") {
                        let s = v.trim().to_ascii_lowercase();
                        self.settings.server_subscription_scheme =
                            if s == "http" { "http" } else { "https" }.to_string();
                    }
                    if let Some(v) = b
                        .opt("server_subscription_port")
                        .and_then(|s| s.trim().parse::<u16>().ok())
                    {
                        self.settings.server_subscription_port = v;
                    }
                    if let Some(v) = b.opt("server_sub_wan_enabled") {
                        self.settings.server_sub_wan_enabled = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("server_sub_wan_port")
                        .and_then(|s| s.trim().parse::<u16>().ok())
                    {
                        self.settings.server_sub_wan_port = v;
                    }
                    if let Some(v) = b.opt("server_sub_wan_domain") {
                        self.settings.server_sub_wan_domain = v.trim().to_string();
                    }
                    if let Some(v) = b.opt("server_sub_wan_cert") {
                        self.settings.server_sub_wan_cert = v.trim().to_string();
                    }
                    if let Some(v) = b.opt("server_sub_wan_key") {
                        self.settings.server_sub_wan_key = v.trim().to_string();
                    }
                    if let Some(v) = b.opt("adaptive_checkpoint_enabled") {
                        self.settings.adaptive_checkpoint_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("adaptive_checkpoint_dir") {
                        self.settings.adaptive_checkpoint_dir = v.trim().to_string();
                    }
                    if let Some(v) = b
                        .opt("adaptive_checkpoint_interval_secs")
                        .and_then(|s| s.trim().parse::<u64>().ok())
                    {
                        self.settings.adaptive_checkpoint_interval_secs =
                            crate::adaptive_checkpoints::effective_interval_secs(v);
                    }
                    if let Some(v) = b.opt("agent_api_token") {
                        self.settings.agent_api_token = v.to_string();
                    }
                    if let Some(v) = b
                        .opt("snapshot_enabled")
                        .or_else(|| b.opt("snapshot_enable"))
                    {
                        self.settings.snapshot_enabled = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("snapshot_max_count")
                        .or_else(|| b.opt("snapshot_max"))
                        .and_then(|s| s.parse().ok())
                    {
                        self.settings.snapshot_max_count = v;
                    }
                    let cors = b.list("cors_origins");
                    if !cors.is_empty() || (reset_omitted_fields && has_key("cors_origins")) {
                        self.settings.cors_origins = cors;
                    }
                    if let Some(v) = b.opt("session_ttl_secs").and_then(|s| s.parse().ok()) {
                        self.settings.session_ttl_secs = v;
                    }
                    self.applied_migrations = b.list("applied_migrations");
                    self.settings.subscription_engine = "core".to_string();
                    imported += 1;
                }
                #[cfg(feature = "tg-bot")]
                "telegram" => {
                    if reset_omitted_fields {
                        let prev_managed_routers =
                            std::mem::take(&mut self.telegram.managed_routers);
                        self.telegram = TgBotConfig::default();
                        self.telegram.managed_routers = prev_managed_routers;
                    }
                    self.telegram.enabled = b.opt("enabled").is_some_and(parse_bool);
                    self.telegram.bot_token = b.opt("bot_token").unwrap_or("").to_string();
                    let mut id_tokens = b.list("admin_ids");
                    if id_tokens.is_empty() {
                        id_tokens = b.list("allowed_chat_ids");
                    }
                    if id_tokens.is_empty() {
                        id_tokens = b.list("admin_id");
                    }
                    self.telegram.admin_ids = dedup_admin_ids(
                        id_tokens
                            .iter()
                            .flat_map(|s| s.split([',', ' ']))
                            .filter_map(|s| s.trim().parse::<i64>().ok()),
                    );
                    self.telegram.router_name = b.opt("router_name").unwrap_or("").to_string();
                    self.telegram.poll_interval = b
                        .opt("poll_interval")
                        .or_else(|| b.opt("polling_interval"))
                        .and_then(|s| s.trim().parse().ok())
                        .unwrap_or(5);
                    self.telegram.bot_proxy_section =
                        b.opt("bot_proxy_section").unwrap_or("").to_string();
                    if let Some(v) = b.opt("language") {
                        self.telegram.language = v.to_string();
                    }
                    self.telegram.marker_style =
                        b.opt("marker_style").unwrap_or("").trim().to_string();
                    if let Some(v) = b.opt("notify_crash") {
                        self.telegram.notify_crash = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_restart") {
                        self.telegram.notify_restart = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_server_switch") {
                        self.telegram.notify_server_switch = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_subscription") {
                        self.telegram.notify_subscription = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_dns_leak") {
                        self.telegram.notify_dns_leak = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_cert") {
                        self.telegram.notify_cert = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_auto_update") {
                        self.telegram.notify_auto_update = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_honeypot") {
                        self.telegram.notify_honeypot = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_parental") {
                        self.telegram.notify_parental = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_smart_detect") {
                        self.telegram.notify_smart_detect = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_failover") {
                        self.telegram.notify_failover = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_wan") {
                        self.telegram.notify_wan = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_update_available") {
                        self.telegram.notify_update_available = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_route_alert") {
                        self.telegram.notify_route_alert = parse_bool(v);
                    }
                    if let Some(v) = b.opt("quiet_hours_enabled") {
                        self.telegram.quiet_hours_enabled = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("quiet_hours_start")
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        self.telegram.quiet_hours_start = v.to_string();
                    }
                    if let Some(v) = b
                        .opt("quiet_hours_end")
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        self.telegram.quiet_hours_end = v.to_string();
                    }
                    if let Some(v) = b.opt("webhook_secret") {
                        self.telegram.webhook_secret = v.to_string();
                    }
                    if let Some(v) = b.opt("bot_direct_fallback") {
                        self.telegram.bot_direct_fallback = parse_bool(v);
                    }
                    if let Some(v) = b.opt("fallback_socks") {
                        self.telegram.fallback_socks = v.trim().to_string();
                    }
                    if let Some(v) = b.opt("daily_report_enabled") {
                        self.telegram.daily_report_enabled = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("daily_report_hour")
                        .and_then(|s| s.trim().parse::<u8>().ok())
                    {
                        self.telegram.daily_report_hour = v.min(23);
                    }
                    if let Some(v) = b.opt("notify_fleet") {
                        self.telegram.notify_fleet = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("alert_cooldown_secs")
                        .and_then(|s| s.trim().parse::<u32>().ok())
                    {
                        self.telegram.alert_cooldown_secs = v.clamp(30, 86_400);
                    }
                    if let Some(v) = b.opt("quiet_hours_critical_bypass") {
                        self.telegram.quiet_hours_critical_bypass = parse_bool(v);
                    }
                    imported += 1;
                }
                "condition" => {
                    let domains = b.explicit_domain_tokens();
                    let domains_raw = b.raw_text_with_comments(
                        &[
                            "domain",
                            "domains",
                            "domain_suffix",
                            "domain_suffix_text",
                            "domain_text",
                        ],
                        &domains,
                    );
                    let user_domains = b.clean_tokens(&["user_domains", "user_domains_text"]);
                    let user_subnets = b.explicit_subnet_tokens();
                    let user_subnets_raw = b.raw_text_with_comments(
                        &["ip_cidr", "user_subnets", "ip_cidrs", "subnets"],
                        &user_subnets,
                    );
                    let mut children = Vec::new();
                    let push_unique_trimmed = |target: &mut Vec<String>, items: Vec<String>| {
                        for item in items {
                            let trimmed = item.trim();
                            if !trimmed.is_empty()
                                && !target.iter().any(|existing| existing == trimmed)
                            {
                                target.push(trimmed.to_string());
                            }
                        }
                    };
                    if b.lists.contains_key("members") || b.options.contains_key("members") {
                        push_unique_trimmed(&mut children, b.list("members"));
                    } else {
                        push_unique_trimmed(&mut children, b.list("children"));
                        push_unique_trimmed(&mut children, b.list("condition_refs"));
                    }
                    let raw_ctype = b
                        .opt("condition_type")
                        .unwrap_or("")
                        .trim()
                        .to_ascii_lowercase();
                    let raw_op = b.opt("operator").unwrap_or("").trim().to_ascii_lowercase();
                    let condition_type = if raw_ctype == "composite" {
                        match raw_op.as_str() {
                            "or" | "any" => "any".to_string(),
                            "not" => "not".to_string(),
                            _ => "all".to_string(),
                        }
                    } else if !raw_ctype.is_empty() {
                        raw_ctype
                    } else if !raw_op.is_empty() {
                        match raw_op.as_str() {
                            "and" => "all".to_string(),
                            "or" => "any".to_string(),
                            other => other.to_string(),
                        }
                    } else {
                        "atomic".to_string()
                    };
                    let mut time_window = b.opt("time_window").unwrap_or("").trim().to_string();
                    if time_window.is_empty()
                        && let (Some(st), Some(et)) = (b.opt("start_time"), b.opt("end_time"))
                        && !st.trim().is_empty()
                        && !et.trim().is_empty()
                    {
                        let days = b.list("days");
                        time_window = if days.is_empty() {
                            format!("{}-{}", st.trim(), et.trim())
                        } else {
                            format!("{} {}-{}", days.join(","), st.trim(), et.trim())
                        };
                    }
                    let (comm_subnets, extra_comm_lists) = b.community_subnets_and_lists();
                    let mut comm_lists = b.list("community_lists");
                    for c in extra_comm_lists {
                        if !comm_lists.contains(&c) {
                            comm_lists.push(c);
                        }
                    }
                    // The UCI mirror uses `source_ip_cidr`. A stale `client_ips` key
                    // left by older builds must not resurrect removed addresses.
                    let client_ip_tokens = if b.lists.contains_key("source_ip_cidr")
                        || b.options.contains_key("source_ip_cidr")
                    {
                        b.clean_tokens(&["source_ip_cidr"])
                    } else {
                        b.clean_tokens(&["client_ips", "source_ip_cidr"])
                    };
                    self.conditions.push(TrafficCondition {
                        id: b.name.clone(),
                        enabled: b.opt("enabled").is_none_or(parse_bool),
                        name: b.opt("name").unwrap_or(&b.name).to_string(),
                        condition_type,
                        children,
                        community_lists: comm_lists,
                        community_subnets: comm_subnets,
                        domains,
                        domains_raw,
                        user_domains,
                        exclude_domains: b.excluded_domain_tokens(),
                        user_subnets,
                        user_subnets_raw,
                        exclude_subnets: b.clean_tokens(&["exclude_subnets"]),
                        asn_list: b.clean_tokens(&["asn_list"]),
                        remote_domain_lists: b.clean_tokens(&[
                            "rule_set",
                            "remote_domain_lists",
                            "local_domain_lists",
                            "rule_set_urls",
                        ]),
                        rule_set: b.clean_tokens(&[
                            "rule_set",
                            "remote_domain_lists",
                            "local_domain_lists",
                            "rule_set_urls",
                        ]),
                        rule_set_with_subnets: b.clean_tokens(&["rule_set_with_subnets"]),
                        remote_subnet_lists: b.clean_tokens(&[
                            "domain_ip_lists",
                            "remote_subnet_lists",
                            "local_subnet_lists",
                        ]),
                        domain_ip_lists: b.clean_tokens(&[
                            "domain_ip_lists",
                            "remote_subnet_lists",
                            "local_subnet_lists",
                        ]),
                        geoip_codes: b.clean_tokens(&["geoip_country", "geoip_codes"]),
                        geoip_mode: b.opt("geoip_mode").unwrap_or("include").to_string(),
                        geosite_codes: b.clean_tokens(&["geosite_codes"]),
                        client_ips: client_ip_tokens
                            .iter()
                            .filter(|t| !is_mac_address(t))
                            .cloned()
                            .collect(),
                        exclude_client_ips: b.clean_tokens(&["excluded_ips"]),
                        ports: b.list("ports"),
                        source_ports: b.list("source_ports"),
                        exclude_ports: b.list("exclude_ports"),
                        l4_proto: b.opt("l4_proto").unwrap_or("").to_string(),
                        protocol: b.list("protocol"),
                        excluded_protocol: b.list("excluded_protocol"),
                        dscp: b.list("dscp"),
                        time_window,
                        expression: b.opt("expression").unwrap_or("").to_string(),
                        invert: b.opt("invert").is_some_and(parse_bool),
                        fully_routed_ips: b.clean_tokens(&["fully_routed_ips"]),
                        source_macs: collect_normalized_lladdrs(
                            b.clean_tokens(&["source_macs"])
                                .iter()
                                .chain(client_ip_tokens.iter()),
                        ),
                        source_policies: b.clean_tokens(&["source_policies", "source_policy"]),
                        resolved_policy_macs: Vec::new(),
                        unresolved_source_policies: Vec::new(),
                        source_hostnames: b.clean_tokens(&["source_hostnames", "source_hostname"]),
                        source_inbounds: b.csv_list("source_inbounds"),
                        override_address: b
                            .opt("override_address")
                            .unwrap_or("")
                            .trim()
                            .to_string(),
                        override_port: b
                            .opt("override_port")
                            .and_then(|s| s.trim().parse::<u16>().ok())
                            .unwrap_or(0),
                        udp_timeout: b.opt("udp_timeout").unwrap_or("").trim().to_string(),
                        clash_modes: b.clean_tokens(&["clash_modes", "clash_mode"]),
                        use_inline_ruleset: b.opt("use_inline_ruleset").is_some_and(parse_bool),
                    });
                    imported += 1;
                }
                "balancer" | "urltest" | "priority_group" => {}
                "outbound_source" => {
                    let stype = b.opt("source_type").unwrap_or("subscription").to_string();
                    let mut urls = b.list("subscription_urls");
                    if let Some(u) = b.opt("url").map(str::trim).filter(|s| !s.is_empty())
                        && urls.len() <= 1
                    {
                        urls = vec![u.to_string()];
                    }
                    let mut proxy_links = b.list("proxy_links");
                    for opt_key in ["links", "uri", "proxy_uri"] {
                        if let Some(raw_links) = b.opt(opt_key) {
                            for line in raw_links.lines() {
                                let t = line.trim();
                                if !t.is_empty()
                                    && !t.starts_with('#')
                                    && !proxy_links.contains(&t.to_string())
                                {
                                    proxy_links.push(t.to_string());
                                }
                            }
                        }
                    }
                    let preset = b.opt("desync_preset").unwrap_or("adaptive").to_string();
                    let auto_tune = b
                        .opt("desync_auto_tune")
                        .map(parse_bool)
                        .unwrap_or_else(|| preset == "adaptive" || preset == "auto");
                    let fake_sni = b.opt("desync_fake_sni").unwrap_or("").to_string();
                    let mut sni_pool = b.csv_list("desync_sni_pool");
                    if !fake_sni.is_empty() && !sni_pool.contains(&fake_sni) {
                        sni_pool.push(fake_sni.clone());
                    }

                    let mut src = OutboundSource {
                        id: b.name.clone(),
                        enabled: b.opt("enabled").is_none_or(parse_bool),
                        name: b.opt("name").unwrap_or(&b.name).to_string(),
                        source_type: stype.clone(),
                        subscription_urls: urls,
                        merged_subscription_ids: b.list("merged_subscription_ids"),
                        subscription_update_enabled: b
                            .opt("subscription_update_enabled")
                            .is_none_or(parse_bool),
                        subscription_update_interval: b
                            .opt("subscription_update_interval")
                            .unwrap_or("3h")
                            .to_string(),
                        subscription_update_jitter: b
                            .opt("subscription_update_jitter")
                            .unwrap_or("")
                            .to_string(),
                        subscription_insecure: b
                            .opt("subscription_insecure")
                            .is_some_and(parse_bool),
                        proxy_links,
                        outbound_jsons: b.raw_list("outbound_jsons"),
                        custom_json: b
                            .opt("custom_json")
                            .or_else(|| b.opt("outbound_json"))
                            .unwrap_or("")
                            .to_string(),
                        interface_name: b
                            .opt("interface_name")
                            .or_else(|| b.opt("interface"))
                            .unwrap_or("")
                            .to_string(),
                        method: b
                            .opt("method")
                            .or_else(|| b.opt("cipher"))
                            .unwrap_or("")
                            .to_string(),
                        flow: b.opt("flow").unwrap_or("").to_string(),
                        transport: b.opt("transport").unwrap_or("").to_string(),
                        transport_path: b.opt("transport_path").unwrap_or("").to_string(),
                        transport_host: b.opt("transport_host").unwrap_or("").to_string(),
                        plugin: b.opt("plugin").unwrap_or("").to_string(),
                        plugin_opts: b.opt("plugin_opts").unwrap_or("").to_string(),
                        kcp_header_type: b.opt("kcp_header_type").unwrap_or("").to_string(),
                        kcp_seed: b.opt("kcp_seed").unwrap_or("").to_string(),
                        kcp_mtu: b.opt("kcp_mtu").and_then(|s| s.parse().ok()).unwrap_or(0),
                        kcp_tti: b.opt("kcp_tti").and_then(|s| s.parse().ok()).unwrap_or(0),
                        kcp_uplink_capacity: b
                            .opt("kcp_uplink_capacity")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        kcp_downlink_capacity: b
                            .opt("kcp_downlink_capacity")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        kcp_congestion: b.opt("kcp_congestion").is_some_and(parse_bool),
                        kcp_read_buffer_size: b
                            .opt("kcp_read_buffer_size")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        kcp_write_buffer_size: b
                            .opt("kcp_write_buffer_size")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        kcp_raw: b.opt("kcp_raw").is_some_and(parse_bool),
                        reality_public_key: b.opt("reality_public_key").unwrap_or("").to_string(),
                        reality_short_id: b.opt("reality_short_id").unwrap_or("").to_string(),
                        tcp_fast_open: b.opt("tcp_fast_open").is_some_and(parse_bool),
                        multiplex_enabled: b.opt("multiplex_enabled").is_some_and(parse_bool),
                        multiplex_protocol: b
                            .opt("multiplex_protocol")
                            .unwrap_or("h2mux")
                            .to_string(),
                        multiplex_max_connections: b
                            .opt("multiplex_max_connections")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        multiplex_padding: b.opt("multiplex_padding").is_some_and(parse_bool),
                        sni: b.opt("sni").unwrap_or("").to_string(),
                        insecure: b.opt("insecure").is_some_and(parse_bool),
                        tls_fingerprint: b
                            .opt("tls_fingerprint")
                            .or_else(|| b.opt("client_fingerprint"))
                            .unwrap_or("")
                            .to_string(),
                        tls_fragment_mode: b
                            .opt("tls_fragment_mode")
                            .or_else(|| b.opt("subscription_tls_fragment_mode"))
                            .unwrap_or("")
                            .to_string(),
                        tcp_fragment_length: b
                            .opt("tcp_fragment_length")
                            .or_else(|| b.opt("subscription_tcp_fragment_length"))
                            .unwrap_or("")
                            .to_string(),
                        tcp_fragment_delay: b
                            .opt("tcp_fragment_delay")
                            .or_else(|| b.opt("subscription_tcp_fragment_delay"))
                            .unwrap_or("")
                            .to_string(),
                        outbound_detour_enabled: b
                            .opt("outbound_detour_enabled")
                            .is_some_and(parse_bool),
                        outbound_detour_section: b
                            .opt("outbound_detour_section")
                            .or_else(|| b.opt("detour"))
                            .unwrap_or("")
                            .to_string(),
                        bind_interface: b.opt("bind_interface").unwrap_or("").to_string(),
                        amnezia_configs: b.list("amnezia_configs"),
                        amnezia_conf_text: b.opt("amnezia_conf_text").unwrap_or("").to_string(),
                        amnezia_premium_key: b.opt("amnezia_premium_key").unwrap_or("").to_string(),
                        amnezia_premium_endpoint: b
                            .opt("amnezia_premium_endpoint")
                            .unwrap_or("")
                            .to_string(),
                        amnezia_premium_public_key: b
                            .opt("amnezia_premium_public_key")
                            .unwrap_or("")
                            .to_string(),
                        amnezia_premium_protocol: b
                            .opt("amnezia_premium_protocol")
                            .unwrap_or("")
                            .to_string(),
                        amnezia_premium_countries: {
                            let mut out = Vec::new();
                            let raw_items = b.list("amnezia_premium_countries");
                            let raw_iter: Vec<&str> = if raw_items.is_empty() {
                                b.opt("amnezia_premium_countries")
                                    .map(|s| s.split([',', ' ', '\n', '\r', ';']).collect())
                                    .unwrap_or_default()
                            } else {
                                raw_items
                                    .iter()
                                    .flat_map(|s| s.split([',', ' ', '\n', '\r', ';']))
                                    .collect()
                            };
                            for part in raw_iter {
                                let cc = part.trim().to_ascii_uppercase();
                                if !cc.is_empty() && !out.iter().any(|x| x == &cc) {
                                    out.push(cc);
                                }
                            }
                            out
                        },
                        amnezia_device_uuid: b.opt("amnezia_device_uuid").unwrap_or("").to_string(),
                        amnezia_wg_privkey: b.opt("amnezia_wg_privkey").unwrap_or("").to_string(),
                        amnezia_xray_uuid: b.opt("amnezia_xray_uuid").unwrap_or("").to_string(),
                        amnezia_premium_meta: b
                            .opt("amnezia_premium_meta")
                            .and_then(|raw| serde_json::from_str::<AmneziaPremiumMeta>(raw).ok())
                            .map(Box::new),
                        awg_version: b.opt("awg_version").unwrap_or("").to_string(),
                        awg_keepalive: b.opt("awg_keepalive").unwrap_or("").to_string(),
                        awg_jc: b.opt("awg_jc").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_jmin: b.opt("awg_jmin").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_jmax: b.opt("awg_jmax").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_s1: b.opt("awg_s1").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_s2: b.opt("awg_s2").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_s3: b.opt("awg_s3").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_s4: b.opt("awg_s4").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_h1: b.opt("awg_h1").unwrap_or("").to_string(),
                        awg_h2: b.opt("awg_h2").unwrap_or("").to_string(),
                        awg_h3: b.opt("awg_h3").unwrap_or("").to_string(),
                        awg_h4: b.opt("awg_h4").unwrap_or("").to_string(),
                        awg_i1: b.opt("awg_i1").unwrap_or("").to_string(),
                        awg_i2: b.opt("awg_i2").unwrap_or("").to_string(),
                        awg_i3: b.opt("awg_i3").unwrap_or("").to_string(),
                        awg_i4: b.opt("awg_i4").unwrap_or("").to_string(),
                        awg_i5: b.opt("awg_i5").unwrap_or("").to_string(),
                        awg_j1: b.opt("awg_j1").unwrap_or("").to_string(),
                        awg_j2: b.opt("awg_j2").unwrap_or("").to_string(),
                        awg_j3: b.opt("awg_j3").unwrap_or("").to_string(),
                        awg_itime: b.opt("awg_itime").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_header_protection_key: b
                            .opt("awg_header_protection_key")
                            .unwrap_or("")
                            .to_string(),
                        awg_content_padding_addition: b
                            .opt("awg_content_padding_addition")
                            .unwrap_or("")
                            .to_string(),
                        awg_random_trailers: b.opt("awg_random_trailers").is_some_and(parse_bool),
                        awg_disable_cookies: b.opt("awg_disable_cookies").is_some_and(parse_bool),
                        awg_rekey_after_time: b
                            .opt("awg_rekey_after_time")
                            .unwrap_or("")
                            .to_string(),
                        awg_rekey_timeout: b.opt("awg_rekey_timeout").unwrap_or("").to_string(),
                        awg_reject_after_time: b
                            .opt("awg_reject_after_time")
                            .unwrap_or("")
                            .to_string(),
                        awg_keepalive_timeout: b
                            .opt("awg_keepalive_timeout")
                            .unwrap_or("")
                            .to_string(),
                        awg_max_handshake_attempts: b
                            .opt("awg_max_handshake_attempts")
                            .unwrap_or("")
                            .to_string(),
                        hop_interval: b.opt("hop_interval").unwrap_or("").to_string(),
                        hop_interval_max: b.opt("hop_interval_max").unwrap_or("").to_string(),
                        warp_device_id: b.opt("warp_device_id").unwrap_or("").to_string(),
                        warp_access_token: b.opt("warp_access_token").unwrap_or("").to_string(),
                        warp_local_address: b.csv_list_any(&["warp_local_address"]).join(", "),
                        warp_ipv4: b.opt("warp_ipv4").unwrap_or("").to_string(),
                        warp_ipv6: b.opt("warp_ipv6").unwrap_or("").to_string(),
                        warp_peer_public_key: b
                            .opt("warp_peer_public_key")
                            .unwrap_or("")
                            .to_string(),
                        warp_reserved: b.opt("warp_reserved").unwrap_or("").to_string(),
                        warp_mtu: b.opt("warp_mtu").and_then(|s| s.parse().ok()).unwrap_or(0),
                        warp_fake_packets: b.opt("warp_fake_packets").unwrap_or("").to_string(),
                        warp_fake_packets_size: b
                            .opt("warp_fake_packets_size")
                            .unwrap_or("")
                            .to_string(),
                        warp_fake_packets_delay: b
                            .opt("warp_fake_packets_delay")
                            .unwrap_or("")
                            .to_string(),
                        warp_fake_packets_mode: b
                            .opt("warp_fake_packets_mode")
                            .unwrap_or("")
                            .to_string(),
                        warp_auto_protocol: b.opt("warp_auto_protocol").unwrap_or("").to_string(),
                        warp_auto_count: b
                            .opt("warp_auto_count")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        warp_auto_interval_mins: b
                            .opt("warp_auto_interval_mins")
                            .and_then(|s| s.trim().parse::<u32>().ok()),
                        warp_auto_replace_degraded: b
                            .opt("warp_auto_replace_degraded")
                            .is_some_and(parse_bool),
                        warp_auto_scanner: b.opt("warp_auto_scanner").unwrap_or("").to_string(),
                        warp_auto_sni: b
                            .opt("warp_auto_sni")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_awg_jc: b
                            .opt("warp_auto_awg_jc")
                            .and_then(|s| s.trim().parse::<u16>().ok()),
                        warp_auto_awg_jmin: b
                            .opt("warp_auto_awg_jmin")
                            .and_then(|s| s.trim().parse::<u16>().ok()),
                        warp_auto_awg_jmax: b
                            .opt("warp_auto_awg_jmax")
                            .and_then(|s| s.trim().parse::<u16>().ok()),
                        warp_auto_awg_s1: b
                            .opt("warp_auto_awg_s1")
                            .and_then(|s| s.trim().parse::<u16>().ok()),
                        warp_auto_awg_s2: b
                            .opt("warp_auto_awg_s2")
                            .and_then(|s| s.trim().parse::<u16>().ok()),
                        warp_auto_awg_s3: b
                            .opt("warp_auto_awg_s3")
                            .and_then(|s| s.trim().parse::<u16>().ok()),
                        warp_auto_awg_s4: b
                            .opt("warp_auto_awg_s4")
                            .and_then(|s| s.trim().parse::<u16>().ok()),
                        warp_auto_awg_h1: b
                            .opt("warp_auto_awg_h1")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_awg_h2: b
                            .opt("warp_auto_awg_h2")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_awg_h3: b
                            .opt("warp_auto_awg_h3")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_awg_h4: b
                            .opt("warp_auto_awg_h4")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_awg_mtu: b
                            .opt("warp_auto_awg_mtu")
                            .and_then(|s| s.trim().parse::<u16>().ok()),
                        warp_auto_awg_j1: b
                            .opt("warp_auto_awg_j1")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_awg_j2: b
                            .opt("warp_auto_awg_j2")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_awg_j3: b
                            .opt("warp_auto_awg_j3")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_awg_i1: b
                            .opt("warp_auto_awg_i1")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_awg_i2: b
                            .opt("warp_auto_awg_i2")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_awg_i3: b
                            .opt("warp_auto_awg_i3")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_awg_i4: b
                            .opt("warp_auto_awg_i4")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_awg_i5: b
                            .opt("warp_auto_awg_i5")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_custom_targets: b.csv_list("warp_auto_custom_targets"),
                        warp_auto_conservative: b.opt("warp_auto_conservative").map(parse_bool),
                        warp_auto_pinned_slots: b
                            .csv_list("warp_auto_pinned_slots")
                            .into_iter()
                            .filter_map(|v| v.parse::<u8>().ok())
                            .collect(),
                        warp_auto_include_colos: b.csv_list("warp_auto_include_colos"),
                        warp_auto_exclude_colos: b.csv_list("warp_auto_exclude_colos"),
                        warp_auto_include_colo_countries: b
                            .csv_list("warp_auto_include_colo_countries"),
                        warp_auto_exclude_colo_countries: b
                            .csv_list("warp_auto_exclude_colo_countries"),
                        warp_auto_include_exit_countries: b
                            .csv_list("warp_auto_include_exit_countries"),
                        warp_auto_exclude_exit_countries: b
                            .csv_list("warp_auto_exclude_exit_countries"),
                        warp_auto_min_data_kb: b
                            .opt("warp_auto_min_data_kb")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        warp_auto_check_youtube: b
                            .opt("warp_auto_check_youtube")
                            .is_some_and(parse_bool),
                        warp_auto_check_discord: b
                            .opt("warp_auto_check_discord")
                            .is_some_and(parse_bool),
                        warp_auto_check_telegram: b
                            .opt("warp_auto_check_telegram")
                            .is_some_and(parse_bool),
                        warp_auto_check_custom_url: b
                            .opt("warp_auto_check_custom_url")
                            .unwrap_or("")
                            .to_string(),
                        warp_auto_services: b.csv_list("warp_auto_services"),
                        warp_auto_match_mode: b
                            .opt("warp_auto_match_mode")
                            .unwrap_or("")
                            .to_string(),
                        warp_auto_resource_tier: b
                            .opt("warp_auto_resource_tier")
                            .unwrap_or("")
                            .to_string(),
                        fptn_access_token: b
                            .opt("fptn_access_token")
                            .or_else(|| b.opt("access_token"))
                            .or_else(|| b.opt("service_token"))
                            .unwrap_or("")
                            .to_string(),
                        fptn_sni: b
                            .opt("fptn_sni")
                            .or_else(|| b.opt("sni"))
                            .unwrap_or("")
                            .to_string(),
                        fptn_bypass_method: b
                            .opt("fptn_bypass_method")
                            .or_else(|| b.opt("bypass_method"))
                            .unwrap_or("")
                            .to_string(),
                        fptn_preferred_server: b
                            .opt("fptn_preferred_server")
                            .or_else(|| b.opt("preferred_server"))
                            .unwrap_or("")
                            .to_string(),
                        openvpn_proto: b.opt("openvpn_proto").unwrap_or("").to_string(),
                        openvpn_cipher: b.opt("openvpn_cipher").unwrap_or("").to_string(),
                        openvpn_auth: b.opt("openvpn_auth").unwrap_or("").to_string(),
                        openvpn_mtu: b
                            .opt("openvpn_mtu")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        openvpn_ca: b.opt("openvpn_ca").unwrap_or("").to_string(),
                        openvpn_cert: b.opt("openvpn_cert").unwrap_or("").to_string(),
                        openvpn_key: b.opt("openvpn_key").unwrap_or("").to_string(),
                        openvpn_tls_auth: b.opt("openvpn_tls_auth").unwrap_or("").to_string(),
                        openvpn_tls_crypt: b.opt("openvpn_tls_crypt").unwrap_or("").to_string(),
                        openvpn_key_direction: b
                            .opt("openvpn_key_direction")
                            .unwrap_or("")
                            .to_string(),
                        openvpn_config: b.opt("openvpn_config").unwrap_or("").to_string(),
                        anytls_alpn: b.list("anytls_alpn"),
                        anytls_idle_session_check_interval: b
                            .opt("anytls_idle_session_check_interval")
                            .unwrap_or("")
                            .to_string(),
                        anytls_idle_session_timeout: b
                            .opt("anytls_idle_session_timeout")
                            .unwrap_or("")
                            .to_string(),
                        anytls_min_idle_session: b
                            .opt("anytls_min_idle_session")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        snell_version: b
                            .opt("snell_version")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        snell_obfs: b.opt("snell_obfs").unwrap_or("").to_string(),
                        snell_obfs_host: b.opt("snell_obfs_host").unwrap_or("").to_string(),
                        snell_uot: b.opt("snell_uot").is_some_and(parse_bool),
                        mieru_multiplexing: b.opt("mieru_multiplexing").unwrap_or("").to_string(),
                        mieru_handshake_mode: b
                            .opt("mieru_handshake_mode")
                            .unwrap_or("")
                            .to_string(),
                        mieru_traffic_pattern: b
                            .opt("mieru_traffic_pattern")
                            .unwrap_or("")
                            .to_string(),
                        naive_quic: b.opt("naive_quic").is_some_and(parse_bool),
                        naive_quic_congestion_control: b
                            .opt("naive_quic_congestion_control")
                            .unwrap_or("")
                            .to_string(),
                        naive_insecure_concurrency: b
                            .opt("naive_insecure_concurrency")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        naive_extra_headers: b.opt("naive_extra_headers").unwrap_or("").to_string(),
                        masque_vhttp: b.opt("masque_vhttp").is_some_and(|v| {
                            parse_bool(v)
                                || matches!(
                                    v.trim().to_ascii_lowercase().as_str(),
                                    "auto" | "h3" | "h2"
                                )
                        }) || b.opt("masque_vhttp_mode").is_some_and(|v| {
                            matches!(v.trim().to_ascii_lowercase().as_str(), "auto" | "h3" | "h2")
                        }),
                        masque_vhttp_mode: b
                            .opt("masque_vhttp_mode")
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .or_else(|| {
                                b.opt("masque_vhttp").and_then(|v| {
                                    let low = v.trim().to_ascii_lowercase();
                                    matches!(low.as_str(), "auto" | "h3" | "h2").then_some(low)
                                })
                            })
                            .unwrap_or_default(),
                        masque_profile: b.opt("masque_profile").unwrap_or("").to_string(),
                        masque_private_key: b.opt("masque_private_key").unwrap_or("").to_string(),
                        masque_public_key: b.opt("masque_public_key").unwrap_or("").to_string(),
                        masque_ipv6: b.opt("masque_ipv6").unwrap_or("").to_string(),
                        masque_uri: b.opt("masque_uri").unwrap_or("").to_string(),
                        masque_mtu: b
                            .opt("masque_mtu")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        masque_sni: b.opt("masque_sni").unwrap_or("").to_string(),
                        masque_configs: b.raw_list("masque_configs"),
                        openconnect_authgroup: b
                            .opt("openconnect_authgroup")
                            .unwrap_or("")
                            .to_string(),
                        shadowtls_version: b
                            .opt("shadowtls_version")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        trusttunnel_quic: b.opt("trusttunnel_quic").is_some_and(parse_bool),
                        trusttunnel_health_check: b
                            .opt("trusttunnel_health_check")
                            .is_some_and(parse_bool),
                        csqtt_server: b.opt_str("csqtt_server"),
                        csqtt_server_port: b.opt_u16(&["csqtt_server_port", "csqtt_port"]),
                        csqtt_password: b.opt_str("csqtt_password"),
                        csqtt_mode: b.opt_str("csqtt_mode"),
                        csqtt_obfs: b.opt_str("csqtt_obfs"),
                        csqtt_raw_port: b.opt_u16(&["csqtt_raw_port"]),
                        csqtt_wg_port: b.opt_u16(&["csqtt_wg_port"]),
                        csqtt_local_port: b.opt_u16(&["csqtt_local_port"]),
                        csqtt_hashes: {
                            let list = b.list("csqtt_hashes");
                            parse_csqtt_hashes_tokens(list.iter().map(String::as_str))
                        },
                        csqtt_workers: b.opt_u16(&["csqtt_workers"]),
                        csqtt_turn_transport: b.opt_str("csqtt_turn_transport"),
                        csqtt_turn_server: b.opt_str("csqtt_turn_server"),
                        csqtt_turn_urls: b.list("csqtt_turn_urls"),
                        csqtt_turn_username: b.opt_str("csqtt_turn_username"),
                        csqtt_turn_password: b.opt_str("csqtt_turn_password"),
                        csqtt_vk_auth_mode: b.opt_str("csqtt_vk_auth_mode"),
                        csqtt_vk_cookie: b.opt_str("csqtt_vk_cookie"),
                        csqtt_vk_client_ids: b.list("csqtt_vk_client_ids"),
                        csqtt_mtu: b.opt_u16(&["csqtt_mtu"]),
                        csqtt_device_id: b.opt_str("csqtt_device_id"),
                        csqtt_uri: {
                            let u = b.opt_str("csqtt_uri");
                            if u.is_empty() {
                                b.opt_str("warp_flow_uri")
                            } else {
                                u
                            }
                        },
                        csqtt_chunk1: b.opt("csqtt_chunk1").is_some_and(parse_bool),
                        csqtt_wg_private_key: b.opt_str("csqtt_wg_private_key"),
                        csqtt_wg_peer_public_key: b.opt_str("csqtt_wg_peer_public_key"),
                        csqtt_wg_address: b.opt_str("csqtt_wg_address"),
                        tor_socks_port: b
                            .opt("tor_socks_port")
                            .and_then(|s| s.parse().ok())
                            .filter(|&p| p > 0)
                            .unwrap_or(if stype == "tor" { 9050 } else { 0 }),
                        tor_bridges: b.list("tor_bridges"),
                        mtproto_telegram_ws: b.opt("mtproto_telegram_ws").is_some_and(parse_bool),
                        mtproto_ws_path: b.opt_str("mtproto_ws_path"),
                        mtproto_ws_fallback: b.opt_str("mtproto_ws_fallback"),
                        mtproto_ws_dc_ips: b.opt_str("mtproto_ws_dc_ips"),
                        mtproto_transport: b.opt_str("mtproto_transport"),
                        tailscale_mode: b.opt("tailscale_mode").unwrap_or("").to_string(),
                        tailscale_auth_key: b.opt("tailscale_auth_key").unwrap_or("").to_string(),
                        tailscale_control_url: b
                            .opt("tailscale_control_url")
                            .unwrap_or("")
                            .to_string(),
                        tailscale_hostname: b.opt("tailscale_hostname").unwrap_or("").to_string(),
                        tailscale_use_exit_node: b
                            .opt("tailscale_exit_node")
                            .or_else(|| b.opt("tailscale_use_exit_node"))
                            .unwrap_or("")
                            .to_string(),
                        tailscale_ephemeral: b.opt("tailscale_ephemeral").is_some_and(parse_bool),
                        tailscale_exit_node_allow_lan_access: b
                            .opt("tailscale_exit_node_allow_lan_access")
                            .is_some_and(parse_bool),
                        tailscale_accept_routes: b
                            .opt("tailscale_accept_routes")
                            .is_none_or(parse_bool),
                        tailscale_advertise_routes: b.csv_list("tailscale_advertise_routes"),
                        tailscale_advertise_exit_node: b
                            .opt("tailscale_advertise_exit_node")
                            .is_some_and(parse_bool),
                        tailscale_accept_dns: b.opt("tailscale_accept_dns").is_none_or(parse_bool),
                        tailscale_accept_default_resolvers: b
                            .opt("tailscale_accept_default_resolvers")
                            .is_none_or(parse_bool),
                        tailscale_relay_server_port: b
                            .opt("tailscale_relay_server_port")
                            .unwrap_or("")
                            .to_string(),
                        tailscale_relay_server_static_endpoints: b
                            .csv_list("tailscale_relay_server_static_endpoints"),
                        tailscale_system_interface: b
                            .opt("tailscale_system_interface")
                            .is_some_and(parse_bool),
                        tailscale_system_interface_name: b
                            .opt("tailscale_system_interface_name")
                            .unwrap_or("")
                            .to_string(),
                        tailscale_system_interface_mtu: b
                            .opt("tailscale_system_interface_mtu")
                            .unwrap_or("")
                            .to_string(),
                        tailscale_udp_timeout: b
                            .opt("tailscale_udp_timeout")
                            .unwrap_or("")
                            .to_string(),
                        fail_policy: b.opt("fail_policy").unwrap_or("").to_string(),
                        filter_allow_regex: b.opt("filter_allow_regex").unwrap_or("").to_string(),
                        filter_deny_regex: b.opt("filter_deny_regex").unwrap_or("").to_string(),
                        subscription_filter_include_keywords: b
                            .raw_list("subscription_filter_include_keywords"),
                        subscription_filter_exclude_keywords: b
                            .raw_list("subscription_filter_exclude_keywords"),
                        include_countries: b.list("include_countries"),
                        exclude_countries: b.list("exclude_countries"),
                        include_protocols: b.list("include_protocols"),
                        exclude_protocols: b.list("exclude_protocols"),
                        download_via_proxy_enabled: b
                            .opt("download_via_proxy_enabled")
                            .is_some_and(parse_bool),
                        download_via_proxy_section: b
                            .opt("download_via_proxy_section")
                            .unwrap_or("")
                            .to_string(),
                        auto_user_agent: b.opt("auto_user_agent").is_none_or(parse_bool),
                        user_agent: b.opt("user_agent").unwrap_or("").to_string(),
                        auto_hwid: b.opt("auto_hwid").is_none_or(parse_bool),
                        hwid: b.opt("hwid").unwrap_or("").to_string(),
                        custom_device_headers: b
                            .opt("custom_device_headers")
                            .is_some_and(parse_bool),
                        device_os: b.opt("device_os").unwrap_or("").to_string(),
                        ver_os: b.opt("ver_os").unwrap_or("").to_string(),
                        device_model: b.opt("device_model").unwrap_or("").to_string(),
                        device_locale: b.opt("device_locale").unwrap_or("").to_string(),
                        app_version: b.opt("app_version").unwrap_or("").to_string(),
                        accept_language: b.opt("accept_language").unwrap_or("").to_string(),
                        sub_preferred_user_agent: b
                            .opt("sub_preferred_user_agent")
                            .unwrap_or("")
                            .to_string(),
                        show_dashboard_metadata: b
                            .opt("show_dashboard_metadata")
                            .is_some_and(parse_bool),
                        server_interfaces: b.list("server_interfaces"),
                        domain_resolver_enabled: b
                            .opt("domain_resolver_enabled")
                            .is_some_and(parse_bool),
                        domain_resolver_dns_type: b
                            .opt("domain_resolver_dns_type")
                            .unwrap_or("")
                            .to_string(),
                        domain_resolver_dns_server: b
                            .opt("domain_resolver_dns_server")
                            .unwrap_or("")
                            .to_string(),
                        urltest_idle_timeout: b
                            .opt("urltest_idle_timeout")
                            .unwrap_or("")
                            .to_string(),
                        prefix_nodes: b.opt("prefix_nodes").is_some_and(parse_bool),
                        node_prefix: b.opt("node_prefix").unwrap_or("").to_string(),
                        node_prefix_bg: b.opt("node_prefix_bg").unwrap_or("").to_string(),
                        node_prefix_color: b.opt("node_prefix_color").unwrap_or("").to_string(),
                        include_urltest_groups: b
                            .opt("include_urltest_groups")
                            .is_none_or(parse_bool),
                        hide_urltest_group_outbounds: b
                            .opt("hide_urltest_group_outbounds")
                            .is_none_or(parse_bool),
                        hide_detour_outbounds: b
                            .opt("hide_detour_outbounds")
                            .is_some_and(parse_bool),
                        nfqws2_opt: b.opt("nfqws2_opt").unwrap_or("").to_string(),
                        nfqws_opt: b.opt("nfqws_opt").unwrap_or("").to_string(),
                        byedpi_cmd_opts: b.opt("byedpi_cmd_opts").unwrap_or("").to_string(),
                        desync_preset: preset,
                        desync_auto_tune: auto_tune,
                        desync_fake_sni: fake_sni,
                        desync_sni_pool: sni_pool,
                        desync_split_pos: b.opt("desync_split_pos").unwrap_or("sni").to_string(),
                        desync_ttl: b
                            .opt("desync_fake_ttl")
                            .or_else(|| b.opt("desync_ttl"))
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_fooling: b.opt("desync_fooling").unwrap_or("autottl").to_string(),
                        desync_quic_fake: b
                            .opt("desync_udp_fake")
                            .or_else(|| b.opt("desync_quic_fake"))
                            .is_some_and(parse_bool),
                        desync_mode: b.opt("desync_mode").unwrap_or("").to_string(),
                        desync_repeats: b
                            .opt("desync_repeats")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_split_delay_ms: b
                            .opt("desync_split_delay_ms")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_tlsrec_first: b.opt("desync_tlsrec_first").is_some_and(parse_bool),
                        desync_seqovl: b
                            .opt("desync_seqovl")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_syndata: b.opt("desync_syndata").is_some_and(parse_bool),
                        desync_wsize: b
                            .opt("desync_wsize")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_ipfrag: b.opt("desync_ipfrag").is_some_and(parse_bool),
                        desync_udplen: b
                            .opt("desync_udplen")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_udp_repeats: b
                            .opt("desync_udp_repeats")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_udp_fake_ttl: b
                            .opt("desync_udp_fake_ttl")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_udp_fake_payload: b.opt_str("desync_udp_fake_payload"),
                        desync_udp_out_range: b.opt_str("desync_udp_out_range"),
                        desync_udp_keep_socket: b.desync_keep_socket_str(),
                        desync_host_fake: b.opt("desync_host_fake").is_some_and(parse_bool),
                        desync_wscale: b
                            .opt("desync_wscale")
                            .or_else(|| b.opt("desync_scale"))
                            .and_then(|s| s.trim().parse::<u8>().ok())
                            .map(|v| v.min(14)),
                        desync_fake_payload: b.opt("desync_fake_payload").unwrap_or("").to_string(),
                        desync_fake_tls: b.opt("desync_fake_tls").unwrap_or("").to_string(),
                        desync_opts: b.opt("desync_opts").unwrap_or("").to_string(),
                        subscription_engine: "core".to_string(),
                        hidden: b.opt("hidden").is_some_and(parse_bool),
                        last_updated_unix: 0,
                        ..Default::default()
                    };
                    fill_outbound_source_from_uci_block(&mut src, b, false, true);

                    if stype == "subscription" {
                        if let Some(prev) = prev_sources.get(&src.id) {
                            let mut prev_urls: Vec<&str> = prev
                                .subscription_urls
                                .iter()
                                .map(|s| s.trim())
                                .filter(|s| !s.is_empty())
                                .collect();
                            let mut cur_urls: Vec<&str> = src
                                .subscription_urls
                                .iter()
                                .map(|s| s.trim())
                                .filter(|s| !s.is_empty())
                                .collect();
                            prev_urls.sort_unstable();
                            cur_urls.sort_unstable();
                            let fetch_changed = subscription_fetch_settings_changed(prev, &src);
                            if prev_urls == cur_urls {
                                src.cached_nodes = prev.cached_nodes.clone();
                                src.sub_title = decode_sub_header_value(&prev.sub_title);
                                src.sub_support_url = prev.sub_support_url.clone();
                                src.sub_web_page_url = prev.sub_web_page_url.clone();
                                src.sub_announce = decode_sub_header_value(&prev.sub_announce);
                                src.sub_upload_bytes = prev.sub_upload_bytes;
                                src.sub_download_bytes = prev.sub_download_bytes;
                                src.sub_total_bytes = prev.sub_total_bytes;
                                src.sub_expire_unix = prev.sub_expire_unix;
                                src.sub_last_error = prev.sub_last_error.clone();
                                src.sub_guard_status = prev.sub_guard_status.clone();
                                src.sub_guard_reason = prev.sub_guard_reason.clone();
                                src.sub_impacted_sections = prev.sub_impacted_sections.clone();
                                src.last_updated_unix = prev.last_updated_unix;
                                if fetch_changed || !src.auto_user_agent {
                                    src.sub_preferred_user_agent.clear();
                                } else if src.sub_preferred_user_agent.is_empty() {
                                    src.sub_preferred_user_agent =
                                        prev.sub_preferred_user_agent.clone();
                                }
                            } else if fetch_changed || !src.auto_user_agent {
                                src.sub_preferred_user_agent.clear();
                            }
                        }
                        if !src.auto_user_agent {
                            src.sub_preferred_user_agent.clear();
                        }
                        if src.cached_nodes.is_empty() {
                            load_cached_subscription_nodes_from(&mut src, sub_cache_dir);
                        }
                    } else if stype == "warp_auto" {
                        if let Some(prev) = prev_sources.get(&src.id)
                            && prev.source_type == "warp_auto"
                        {
                            src.cached_nodes = prev.cached_nodes.clone();
                            src.last_updated_unix = prev.last_updated_unix;
                            src.sub_last_error = prev.sub_last_error.clone();
                        }
                        if src.cached_nodes.is_empty() {
                            #[cfg(feature = "warp-auto")]
                            crate::warp_auto::hydrate_source_cached_nodes(&mut src, sub_cache_dir);
                        }
                    } else if stype == "amnezia_premium"
                        && let Some(prev) = prev_sources.get(&src.id)
                        && prev.source_type == "amnezia_premium"
                    {
                        if src.amnezia_device_uuid.trim().is_empty() {
                            src.amnezia_device_uuid = prev.amnezia_device_uuid.clone();
                        }
                        if src.amnezia_wg_privkey.trim().is_empty() {
                            src.amnezia_wg_privkey = prev.amnezia_wg_privkey.clone();
                        }
                        if src.amnezia_xray_uuid.trim().is_empty() {
                            src.amnezia_xray_uuid = prev.amnezia_xray_uuid.clone();
                        }
                        if src.amnezia_premium_key.trim() == prev.amnezia_premium_key.trim()
                            && src.amnezia_premium_protocol.trim()
                                == prev.amnezia_premium_protocol.trim()
                            && src.amnezia_premium_countries == prev.amnezia_premium_countries
                            && src.amnezia_premium_endpoint.trim()
                                == prev.amnezia_premium_endpoint.trim()
                        {
                            src.cached_nodes = prev.cached_nodes.clone();
                            src.last_updated_unix = prev.last_updated_unix;
                            src.sub_last_error = prev.sub_last_error.clone();
                            src.sub_expire_unix = prev.sub_expire_unix;
                            src.sub_title = prev.sub_title.clone();
                            if src.amnezia_premium_meta.is_none() {
                                src.amnezia_premium_meta = prev.amnezia_premium_meta.clone();
                            }
                        }
                    }
                    self.outbound_sources.push(src);
                    imported += 1;
                }
                "outbound_group" => {
                    let (detect_server_country, detect_server_country_mode) =
                        parse_detect_server_country_uci(b.opt("detect_server_country"));
                    self.outbound_groups.push(OutboundGroup {
                        id: b.name.clone(),
                        enabled: b.opt("enabled").is_none_or(parse_bool),
                        name: b.opt("name").unwrap_or(&b.name).to_string(),
                        primary_refs: b.list("primary_refs"),
                        backup_refs: b.list("backup_refs"),
                        fail_policy: b.opt("fail_policy").unwrap_or("last_alive").to_string(),
                        source_refs: b.list("source_refs"),
                        filter_mode: b.opt("filter_mode").unwrap_or("include").to_string(),
                        detect_server_country,
                        detect_server_country_mode,
                        include_proxy_parameters: b
                            .opt("include_proxy_parameters")
                            .is_some_and(parse_bool),
                        exclude_proxy_parameters: b
                            .opt("exclude_proxy_parameters")
                            .is_some_and(parse_bool),
                        include_prefixes: b.list("include_prefixes"),
                        include_country_flags: b
                            .merge_lists("include_countries", "include_country_flags"),
                        include_servers: b.merge_raw_lists("include_outbounds", "include_servers"),
                        include_regex: b.raw_list("include_regex"),
                        include_name_regex: b.opt("include_name_regex").unwrap_or("").to_string(),
                        include_protocols: b.list("include_protocols"),
                        include_transports: b.list("include_transports"),
                        include_security_types: b
                            .merge_lists("include_securities", "include_security_types"),
                        include_ports: b.list("include_ports"),
                        exclude_prefixes: b.list("exclude_prefixes"),
                        exclude_country_flags: b
                            .merge_lists("exclude_countries", "exclude_country_flags"),
                        exclude_servers: b.merge_raw_lists("exclude_outbounds", "exclude_servers"),
                        exclude_regex: b.raw_list("exclude_regex"),
                        exclude_name_regex: b.opt("exclude_name_regex").unwrap_or("").to_string(),
                        exclude_protocols: b.list("exclude_protocols"),
                        exclude_transports: b.list("exclude_transports"),
                        exclude_security_types: b
                            .merge_lists("exclude_securities", "exclude_security_types"),
                        exclude_ports: b.list("exclude_ports"),
                    });
                    imported += 1;
                }
                "section" => {
                    let raw_action = b.opt("action").unwrap_or("connection");
                    let out_refs = b.list("outbound_source_refs");
                    let mut sec_refs = b.list("section_refs");
                    for gm in b.list("group_members") {
                        if !sec_refs.contains(&gm) {
                            sec_refs.push(gm);
                        }
                    }
                    let conn_type = match raw_action {
                        "block" | "reject" => "block",
                        "bypass" | "direct" => "direct",
                        "group" => "group",
                        "dns" => "dns",
                        "hosts" => "hosts",
                        "desync" => "desync",
                        "zapret2" => "zapret2",
                        "zapret" => "zapret",
                        "byedpi" => "byedpi",
                        "wdtt" => "wdtt",
                        "csqtt" => "csqtt",
                        "olcrtc" => "olcrtc",
                        "fptn" => "fptn",
                        "awg" => "awg",
                        "warp" => "warp",
                        "tailscale" => "tailscale",
                        "openvpn" => "openvpn",
                        "openconnect" => "openconnect",
                        "tewfai" => "tewfai",
                        _ => {
                            if !sec_refs.is_empty() && out_refs.is_empty() {
                                "group"
                            } else if out_refs.iter().any(|r| {
                                r.to_ascii_lowercase().contains("desync")
                                    || blocks.iter().any(|blk| {
                                        blk.kind == "outbound_source"
                                            && blk.name == *r
                                            && blk.opt("source_type") == Some("desync")
                                    })
                            }) {
                                "desync"
                            } else if b.name.eq_ignore_ascii_case("fptn") {
                                "fptn"
                            } else {
                                "proxy"
                            }
                        }
                    };
                    let domains = b.explicit_domain_tokens();
                    let domains_raw = b.raw_text_with_comments(
                        &[
                            "domain",
                            "domains",
                            "domain_suffix",
                            "domain_suffix_text",
                            "domain_text",
                        ],
                        &domains,
                    );
                    let user_domains = b.clean_tokens(&["user_domains", "user_domains_text"]);
                    let exclude_domains = b.excluded_domain_tokens();
                    let (sec_comm_subnets, sec_extra_comm_lists) = b.community_subnets_and_lists();
                    let mut sec_comm_lists = b.clean_tokens(&["community_lists"]);
                    for c in sec_extra_comm_lists {
                        if !sec_comm_lists.contains(&c) {
                            sec_comm_lists.push(c);
                        }
                    }
                    let user_subnets = b.explicit_subnet_tokens();
                    let user_subnets_raw = b.raw_text_with_comments(
                        &["ip_cidr", "user_subnets", "ip_cidrs", "subnets"],
                        &user_subnets,
                    );
                    let exclude_subnets = b.clean_tokens(&["exclude_subnets", "excluded_ip_cidr"]);
                    let active_sel = b
                        .opt("active_selected_tag")
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .or_else(|| prev_active_selected.get(&b.name).cloned())
                        .or_else(|| selector_state.get(&format!("sel-{}", b.name)).cloned())
                        .or_else(|| {
                            selector_state
                                .get(&b.name)
                                .or_else(|| selector_state.get(&format!("{}-out", b.name)))
                                .cloned()
                        })
                        .unwrap_or_default();

                    let source_ip_tokens = b.clean_tokens(&["source_ip_cidr"]);

                    self.sections.push(RoutingSection {
                        id: b.name.clone(),
                        enabled: b.opt("enabled").is_none_or(parse_bool),
                        label: b.opt("label").unwrap_or(&b.name).to_string(),
                        icon: b.opt("icon").unwrap_or("").to_string(),
                        icon_domain: b.opt("icon_domain").unwrap_or("").to_string(),
                        description: b.opt("description").unwrap_or("").to_string(),
                        prefix_text: b.opt("prefix_text").unwrap_or("").to_string(),
                        prefix_bg: b.opt("prefix_bg").unwrap_or("").to_string(),
                        prefix_color: b.opt("prefix_color").unwrap_or("").to_string(),
                        dashboard_filter_mode: b
                            .opt("dashboard_filter_mode")
                            .unwrap_or("")
                            .to_string(),
                        dashboard_detect_server_country: b
                            .opt("dashboard_detect_server_country")
                            .unwrap_or("")
                            .to_string(),
                        dashboard_include_countries: b.list("dashboard_include_countries"),
                        dashboard_include_outbounds: b.raw_list("dashboard_include_outbounds"),
                        dashboard_include_regex: b.raw_list("dashboard_include_regex"),
                        dashboard_include_groups: b.list("dashboard_include_groups"),
                        dashboard_include_proxy_parameters: b
                            .opt("dashboard_include_proxy_parameters")
                            .is_some_and(parse_bool),
                        dashboard_include_protocols: b.list("dashboard_include_protocols"),
                        dashboard_include_transports: b.list("dashboard_include_transports"),
                        dashboard_include_securities: b.list("dashboard_include_securities"),
                        dashboard_include_ports: b.list("dashboard_include_ports"),
                        dashboard_exclude_countries: b.list("dashboard_exclude_countries"),
                        dashboard_exclude_outbounds: b.raw_list("dashboard_exclude_outbounds"),
                        dashboard_exclude_regex: b.raw_list("dashboard_exclude_regex"),
                        dashboard_exclude_groups: b.list("dashboard_exclude_groups"),
                        dashboard_exclude_proxy_parameters: b
                            .opt("dashboard_exclude_proxy_parameters")
                            .is_some_and(parse_bool),
                        dashboard_exclude_protocols: b.list("dashboard_exclude_protocols"),
                        dashboard_exclude_transports: b.list("dashboard_exclude_transports"),
                        dashboard_exclude_securities: b.list("dashboard_exclude_securities"),
                        dashboard_exclude_ports: b.list("dashboard_exclude_ports"),
                        connection_type: conn_type.to_string(),
                        action: raw_action.to_string(),
                        condition_refs: b.list("condition_refs"),
                        condition_operator: b
                            .opt("condition_operator")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("or")
                            .to_string(),
                        condition_expression: b
                            .opt("condition_expression")
                            .unwrap_or("")
                            .to_string(),
                        match_all: b.opt("match_all").is_some_and(parse_bool),
                        outbound_source_refs: out_refs,
                        section_refs: sec_refs,
                        balancer_refs: b.list("balancer_refs"),
                        outbound_group_ref: b.opt("outbound_group_ref").unwrap_or("").to_string(),
                        outbound_group_refs: b.list("outbound_group_refs"),
                        outbound_group_levels: b.list("outbound_group_levels"),
                        section_selection_mode: b
                            .opt("section_selection_mode")
                            .unwrap_or("auto")
                            .to_string(),
                        selector_auto_failover: b
                            .opt("selector_auto_failover")
                            .is_some_and(parse_bool),
                        section_health_url: b.opt("section_health_url").unwrap_or("").to_string(),
                        interfaces: b.list("interfaces"),
                        output_interface: b.opt("output_interface").unwrap_or("").to_string(),
                        server_domain_rules: b.list("server_domain_rules"),
                        anycast_ip_overrides: b.raw_list("anycast_ip_overrides"),
                        balancer_settings: b.opt("balancer_settings").unwrap_or("").to_string(),
                        section_filter_mode: b
                            .opt("section_filter_mode")
                            .unwrap_or("disabled")
                            .to_string(),
                        section_include_prefixes: b.list("section_include_prefixes"),
                        section_exclude_prefixes: b.list("section_exclude_prefixes"),
                        section_include_countries: b.list("section_include_countries"),
                        section_exclude_countries: b.list("section_exclude_countries"),
                        section_include_regex: b.raw_list("section_include_regex"),
                        section_exclude_regex: b.raw_list("section_exclude_regex"),
                        section_include_outbounds: b.raw_list("section_include_outbounds"),
                        section_exclude_outbounds: b.raw_list("section_exclude_outbounds"),
                        include_countries: b.list("include_countries"),
                        exclude_countries: b.list("exclude_countries"),
                        include_prefixes: b.list("include_prefixes"),
                        exclude_prefixes: b.list("exclude_prefixes"),
                        node_filter_allow: b.opt("node_filter_allow").unwrap_or("").to_string(),
                        node_filter_deny: b.opt("node_filter_deny").unwrap_or("").to_string(),
                        subscription_filter_include_keywords: b
                            .raw_list("subscription_filter_include_keywords"),
                        subscription_filter_exclude_keywords: b
                            .raw_list("subscription_filter_exclude_keywords"),
                        include_protocols: b.list("include_protocols"),
                        exclude_protocols: b.list("exclude_protocols"),
                        include_transports: b.list("include_transports"),
                        exclude_transports: b.list("exclude_transports"),
                        include_securities: b.list("include_securities"),
                        exclude_securities: b.list("exclude_securities"),
                        section_detect_server_country: b
                            .opt("section_detect_server_country")
                            .unwrap_or("")
                            .trim()
                            .to_string(),
                        section_include_proxy_parameters: b
                            .opt("section_include_proxy_parameters")
                            .is_some_and(parse_bool),
                        section_include_protocols: b.list("section_include_protocols"),
                        section_include_transports: b.list("section_include_transports"),
                        section_include_securities: b.list("section_include_securities"),
                        section_include_ports: b.list("section_include_ports"),
                        section_exclude_proxy_parameters: b
                            .opt("section_exclude_proxy_parameters")
                            .is_some_and(parse_bool),
                        section_exclude_protocols: b.list("section_exclude_protocols"),
                        section_exclude_transports: b.list("section_exclude_transports"),
                        section_exclude_securities: b.list("section_exclude_securities"),
                        section_exclude_ports: b.list("section_exclude_ports"),
                        dashboard_hide_na_servers: b
                            .opt("dashboard_hide_na_servers")
                            .is_some_and(parse_bool),
                        hidden: b.opt("hidden").is_some_and(parse_bool),
                        subscription_url_settings: b.list("subscription_url_settings"),
                        community_lists: sec_comm_lists,
                        community_subnets: sec_comm_subnets,
                        rule_set_urls: b.clean_tokens(&[
                            "rule_set",
                            "remote_domain_lists",
                            "local_domain_lists",
                            "rule_set_urls",
                        ]),
                        rule_set_with_subnets: b.clean_tokens(&["rule_set_with_subnets"]),
                        domain_ip_lists: b.clean_tokens(&[
                            "domain_ip_lists",
                            "remote_subnet_lists",
                            "local_subnet_lists",
                        ]),
                        domains,
                        domains_raw,
                        user_domains,
                        exclude_domains,
                        user_subnets,
                        user_subnets_raw,
                        exclude_subnets,
                        asn_list: b.clean_tokens(&["asn_list"]),
                        geoip_codes: {
                            let l = b.clean_tokens(&["geoip_country"]);
                            if l.is_empty() {
                                b.clean_tokens(&["geoip_codes"])
                            } else {
                                l
                            }
                        },
                        geoip_mode: b.opt("geoip_mode").unwrap_or("").to_string(),
                        geosite_codes: {
                            let l = b.clean_tokens(&["geosite_codes"]);
                            if l.is_empty() {
                                b.clean_tokens(&["geosite"])
                            } else {
                                l
                            }
                        },
                        global_rules: b.list("global_rules"),
                        source_ip_cidr: source_ip_tokens
                            .iter()
                            .filter(|t| !is_mac_address(t))
                            .cloned()
                            .collect(),
                        fully_routed_ips: {
                            let l = b.clean_tokens(&["fully_routed_ips"]);
                            if l.is_empty() {
                                b.clean_tokens(&["client_ips"])
                            } else {
                                l
                            }
                        },
                        excluded_ips: b.clean_tokens(&["excluded_ips"]),
                        source_inbounds: b.csv_list("source_inbounds"),
                        default_interface_address: b.list("default_interface_address"),
                        interface_address: b.list("interface_address"),
                        ports: b.list("ports"),
                        source_ports: b.list("source_ports"),
                        exclude_ports: {
                            let l = b.list("exclude_ports");
                            if l.is_empty() {
                                b.list("excluded_ports")
                            } else {
                                l
                            }
                        },
                        protocol: b.list("protocol"),
                        excluded_protocol: b.list("excluded_protocol"),
                        dscp: b.list("dscp"),
                        outbound_detour_enabled: b
                            .opt("outbound_detour_enabled")
                            .is_some_and(parse_bool),
                        outbound_detour_section: b
                            .opt("outbound_detour_section")
                            .unwrap_or("")
                            .to_string(),
                        sort_by_latency: b.opt("sort_by_latency").is_some_and(parse_bool),
                        packet_encoding: b.opt("packet_encoding").unwrap_or("").to_string(),
                        resolve_real_ip_for_routing: b
                            .opt("resolve_real_ip_for_routing")
                            .is_some_and(parse_bool),
                        fail_policy: b.opt("fail_policy").unwrap_or("keep").to_string(),
                        fail_policy_urls: b.list("fail_policy_urls"),
                        fail_policy_timeout: b
                            .opt("fail_policy_timeout")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(3000),
                        fail_policy_threshold: b
                            .opt("fail_policy_threshold")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(3),
                        fail_policy_recover_threshold: b
                            .opt("fail_policy_recover_threshold")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(2),
                        fail_policy_cooldown: b
                            .opt("fail_policy_cooldown")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(60),
                        fail_policy_check_direct: b
                            .opt("fail_policy_check_direct")
                            .is_none_or(parse_bool),
                        fail_policy_check_interval: b
                            .opt("fail_policy_check_interval")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        fail_policy_recover_interval: b
                            .opt("fail_policy_recover_interval")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        fail_policy_expected_status: b
                            .opt("fail_policy_expected_status")
                            .unwrap_or("")
                            .to_string(),
                        mixed_proxy_enabled: b.opt("mixed_proxy_enabled").is_some_and(parse_bool),
                        mixed_proxy_port: b
                            .opt("mixed_proxy_port")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        mixed_proxy_auth_enabled: b
                            .opt("mixed_proxy_auth_enabled")
                            .is_some_and(parse_bool),
                        mixed_proxy_username: b
                            .opt("mixed_proxy_username")
                            .unwrap_or("")
                            .to_string(),
                        mixed_proxy_password: b
                            .opt("mixed_proxy_password")
                            .unwrap_or("")
                            .to_string(),
                        dns_type: b.opt("dns_type").unwrap_or("").to_string(),
                        dns_upstream_mode: b
                            .opt("dns_upstream_mode")
                            .or_else(|| b.opt("dns_query_mode"))
                            .unwrap_or("")
                            .to_string(),
                        routed_dns_enabled: b.opt("routed_dns_enabled").is_some_and(parse_bool),
                        routed_dns_use_global: b
                            .opt("routed_dns_use_global")
                            .is_some_and(parse_bool),
                        routed_dns_type: b.opt("routed_dns_type").unwrap_or("").to_string(),
                        routed_dns_servers: {
                            let l = b.list("routed_dns_server");
                            if l.is_empty() {
                                b.list("routed_dns_servers")
                            } else {
                                l
                            }
                        },
                        dns_servers: {
                            let l = b.list("dns_server");
                            if l.is_empty() {
                                b.list("dns_servers")
                            } else {
                                l
                            }
                        },
                        dns_use_wan: b.opt("dns_use_wan").is_some_and(parse_bool),
                        disable_fakeip: b.opt("disable_fakeip").is_some_and(parse_bool),
                        dns_detour_enabled: b.opt("dns_detour_enabled").is_some_and(parse_bool),
                        dns_detour_section: b.opt("dns_detour_section").unwrap_or("").to_string(),
                        active_selected_tag: active_sel,
                        desync_preset: b.opt("desync_preset").unwrap_or("").to_string(),
                        desync_mode: b.opt("desync_mode").unwrap_or("").to_string(),
                        desync_fooling: b.opt("desync_fooling").unwrap_or("").to_string(),
                        desync_auto_tune: b.opt("desync_auto_tune").is_none_or(parse_bool),
                        desync_split_pos: b.opt("desync_split_pos").unwrap_or("").to_string(),
                        desync_fake_ttl: b
                            .opt("desync_fake_ttl")
                            .or_else(|| b.opt("desync_ttl"))
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_fake_sni: b.opt("desync_fake_sni").unwrap_or("").to_string(),
                        desync_repeats: b
                            .opt("desync_repeats")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_split_delay_ms: b
                            .opt("desync_split_delay_ms")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_tlsrec_first: b.opt("desync_tlsrec_first").is_some_and(parse_bool),
                        desync_seqovl: b
                            .opt("desync_seqovl")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_syndata: b.opt("desync_syndata").is_some_and(parse_bool),
                        desync_wsize: b
                            .opt("desync_wsize")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_ipfrag: b.opt("desync_ipfrag").is_some_and(parse_bool),
                        desync_udp_fake: b
                            .opt("desync_udp_fake")
                            .or_else(|| b.opt("desync_quic_fake"))
                            .is_none_or(parse_bool),
                        desync_udp_repeats: b
                            .opt("desync_udp_repeats")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_udp_fake_ttl: b
                            .opt("desync_udp_fake_ttl")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_udp_fake_payload: b.opt_str("desync_udp_fake_payload"),
                        desync_udp_out_range: b.opt_str("desync_udp_out_range"),
                        desync_udp_keep_socket: b.desync_keep_socket_str(),
                        desync_udplen: b
                            .opt("desync_udplen")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_host_fake: b.opt("desync_host_fake").is_some_and(parse_bool),
                        desync_wscale: b
                            .opt("desync_wscale")
                            .or_else(|| b.opt("desync_scale"))
                            .and_then(|s| s.trim().parse::<u8>().ok())
                            .map(|v| v.min(14)),
                        desync_sni_pool: b.csv_list("desync_sni_pool"),
                        desync_fake_payload: b.opt("desync_fake_payload").unwrap_or("").to_string(),
                        desync_fake_tls: b.opt("desync_fake_tls").unwrap_or("").to_string(),
                        desync_opts: b.opt("desync_opts").unwrap_or("").to_string(),
                        nfqws2_opt: b.opt("nfqws2_opt").unwrap_or("").to_string(),
                        nfqws_opt: b.opt("nfqws_opt").unwrap_or("").to_string(),
                        byedpi_cmd_opts: b.opt("byedpi_cmd_opts").unwrap_or("").to_string(),
                        warp_flow_uri: b.opt("warp_flow_uri").unwrap_or("").to_string(),
                        warp_flow_mode: b.opt("warp_flow_mode").unwrap_or("").to_string(),
                        warp_flow_workers: b.opt("warp_flow_workers").unwrap_or("").to_string(),
                        warp_flow_mtu: b.opt("warp_flow_mtu").unwrap_or("").to_string(),
                        warp_flow_subscription_links: b.list("warp_flow_subscription_links"),
                        olcrtc_provider: b.opt("olcrtc_provider").unwrap_or("jitsi").to_string(),
                        olcrtc_transport: b.opt("olcrtc_transport").unwrap_or("whep").to_string(),
                        olcrtc_room_id: b.opt("olcrtc_room_id").unwrap_or("").to_string(),
                        olcrtc_crypto_key: b.opt("olcrtc_crypto_key").unwrap_or("").to_string(),
                        olcrtc_socks_port: b.opt("olcrtc_socks_port").unwrap_or("1082").to_string(),
                        olcrtc_subscription_links: b.list("olcrtc_subscription_links"),
                        fptn_access_token: b
                            .opt("fptn_access_token")
                            .or_else(|| b.opt("access_token"))
                            .unwrap_or("")
                            .to_string(),
                        fptn_sni: b
                            .opt("fptn_sni")
                            .or_else(|| b.opt("sni"))
                            .unwrap_or("")
                            .to_string(),
                        fptn_bypass_method: b
                            .opt("fptn_bypass_method")
                            .or_else(|| b.opt("bypass_method"))
                            .unwrap_or("")
                            .to_string(),
                        fptn_preferred_server: b
                            .opt("fptn_preferred_server")
                            .or_else(|| b.opt("preferred_server"))
                            .unwrap_or("")
                            .to_string(),
                        warp_flow_device_id: b.opt_str("warp_flow_device_id"),
                        wdtt_native: b.opt("wdtt_native").is_some_and(parse_bool),
                        wdtt_workers: b.opt_u16(&["wdtt_workers"]),
                        wdtt_mtu: b.opt_u16(&["wdtt_mtu"]),
                        csqtt_server: b.opt_str("csqtt_server"),
                        csqtt_server_port: b.opt_u16(&["csqtt_server_port", "csqtt_port"]),
                        csqtt_password: b.opt_str("csqtt_password"),
                        csqtt_mode: b.opt_str("csqtt_mode"),
                        csqtt_obfs: b.opt_str("csqtt_obfs"),
                        csqtt_raw_port: b.opt_u16(&["csqtt_raw_port"]),
                        csqtt_wg_port: b.opt_u16(&["csqtt_wg_port"]),
                        csqtt_local_port: b.opt_u16(&["csqtt_local_port"]),
                        csqtt_hashes: {
                            let list = b.list("csqtt_hashes");
                            parse_csqtt_hashes_tokens(list.iter().map(String::as_str))
                        },
                        csqtt_workers: b.opt_u16(&["csqtt_workers"]),
                        csqtt_turn_transport: b.opt_str("csqtt_turn_transport"),
                        csqtt_turn_server: b.opt_str("csqtt_turn_server"),
                        csqtt_turn_urls: b.list("csqtt_turn_urls"),
                        csqtt_turn_username: b.opt_str("csqtt_turn_username"),
                        csqtt_turn_password: b.opt_str("csqtt_turn_password"),
                        csqtt_vk_auth_mode: b.opt_str("csqtt_vk_auth_mode"),
                        csqtt_vk_cookie: b.opt_str("csqtt_vk_cookie"),
                        csqtt_vk_client_ids: b.list("csqtt_vk_client_ids"),
                        csqtt_mtu: b.opt_u16(&["csqtt_mtu"]),
                        csqtt_device_id: b.opt_str("csqtt_device_id"),
                        csqtt_uri: {
                            let u = b.opt_str("csqtt_uri");
                            if u.is_empty() {
                                b.opt_str("warp_flow_uri")
                            } else {
                                u
                            }
                        },
                        csqtt_chunk1: b.opt("csqtt_chunk1").is_some_and(parse_bool),
                        csqtt_wg_private_key: b.opt_str("csqtt_wg_private_key"),
                        csqtt_wg_peer_public_key: b.opt_str("csqtt_wg_peer_public_key"),
                        csqtt_wg_address: b.opt_str("csqtt_wg_address"),
                        dns_hosts: b.opt("dns_hosts").unwrap_or("").to_string(),
                        hosts_list_urls: b.list("hosts_list_urls"),
                        hosts_list_disabled: b.list("hosts_list_disabled"),
                        hosts_list_auto_update: b
                            .opt("hosts_list_auto_update")
                            .is_some_and(parse_bool),
                        hosts_list_update_interval: b
                            .opt("hosts_list_update_interval")
                            .unwrap_or("24h")
                            .to_string(),
                        bind_interface: b.opt("bind_interface").unwrap_or("").to_string(),
                        tailscale_mode: b.opt("tailscale_mode").unwrap_or("").to_string(),
                        tailscale_auth_key: b.opt("tailscale_auth_key").unwrap_or("").to_string(),
                        tailscale_control_url: b
                            .opt("tailscale_control_url")
                            .unwrap_or("")
                            .to_string(),
                        tailscale_hostname: b.opt("tailscale_hostname").unwrap_or("").to_string(),
                        tailscale_use_exit_node: b
                            .opt("tailscale_exit_node")
                            .or_else(|| b.opt("tailscale_use_exit_node"))
                            .unwrap_or("")
                            .to_string(),
                        tailscale_ephemeral: b.opt("tailscale_ephemeral").is_some_and(parse_bool),
                        tailscale_exit_node_allow_lan_access: b
                            .opt("tailscale_exit_node_allow_lan_access")
                            .is_some_and(parse_bool),
                        tailscale_accept_routes: b
                            .opt("tailscale_accept_routes")
                            .is_none_or(parse_bool),
                        tailscale_advertise_routes: b.csv_list("tailscale_advertise_routes"),
                        tailscale_advertise_exit_node: b
                            .opt("tailscale_advertise_exit_node")
                            .is_some_and(parse_bool),
                        tailscale_accept_dns: b.opt("tailscale_accept_dns").is_none_or(parse_bool),
                        tailscale_accept_default_resolvers: b
                            .opt("tailscale_accept_default_resolvers")
                            .is_none_or(parse_bool),
                        tailscale_relay_server_port: b
                            .opt("tailscale_relay_server_port")
                            .unwrap_or("")
                            .to_string(),
                        tailscale_relay_server_static_endpoints: b
                            .csv_list("tailscale_relay_server_static_endpoints"),
                        tailscale_system_interface: b
                            .opt("tailscale_system_interface")
                            .is_some_and(parse_bool),
                        tailscale_system_interface_name: b
                            .opt("tailscale_system_interface_name")
                            .unwrap_or("")
                            .to_string(),
                        tailscale_system_interface_mtu: b
                            .opt("tailscale_system_interface_mtu")
                            .unwrap_or("")
                            .to_string(),
                        tailscale_udp_timeout: b
                            .opt("tailscale_udp_timeout")
                            .unwrap_or("")
                            .to_string(),
                        ipv6_support: b.opt("ipv6_support").unwrap_or("").trim().to_string(),
                        source_macs: collect_normalized_lladdrs(
                            b.clean_tokens(&["source_macs", "source_mac_address"])
                                .iter()
                                .chain(source_ip_tokens.iter()),
                        ),
                        source_policies: b.clean_tokens(&["source_policies", "source_policy"]),
                        resolved_policy_macs: Vec::new(),
                        unresolved_source_policies: Vec::new(),
                        source_hostnames: b.clean_tokens(&["source_hostnames", "source_hostname"]),
                        override_address: b
                            .opt("override_address")
                            .unwrap_or("")
                            .trim()
                            .to_string(),
                        override_port: b
                            .opt("override_port")
                            .and_then(|s| s.trim().parse::<u16>().ok())
                            .unwrap_or(0),
                        udp_timeout: b.opt("udp_timeout").unwrap_or("").trim().to_string(),
                        clash_modes: b.clean_tokens(&["clash_modes", "clash_mode"]),
                        dns_domains: b.clean_tokens(&["dns_domains", "vpn_dns_domains"]),
                        mode_overrides: {
                            if let Some(raw_ov) = b
                                .opt("mode_overrides_json")
                                .or_else(|| b.opt("mode_overrides"))
                            {
                                parse_section_mode_overrides_json(raw_ov).unwrap_or_default()
                            } else if b.options.contains_key("mode_overrides_json")
                                || b.options.contains_key("mode_overrides")
                                || b.lists.contains_key("mode_overrides")
                            {
                                Vec::new()
                            } else {
                                prev_mode_overrides
                                    .get(&b.name)
                                    .cloned()
                                    .unwrap_or_default()
                            }
                        },
                    });
                    imported += 1;
                }
                #[cfg(feature = "server-inbounds")]
                "server" => {
                    let proto = b.opt("protocol").unwrap_or("vless").to_string();
                    let default_port_str = if proto == "wdtt" {
                        "46000"
                    } else if proto == "tailscale" {
                        "0"
                    } else if matches!(proto.as_str(), "awg" | "wireguard") {
                        "51820"
                    } else {
                        "443"
                    };
                    let default_port_num: u16 = if proto == "wdtt" {
                        46000
                    } else if proto == "tailscale" {
                        0
                    } else if matches!(proto.as_str(), "awg" | "wireguard") {
                        51820
                    } else {
                        443
                    };
                    let explicit_raw_port = b
                        .opt("listen_port")
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .or_else(|| {
                            if matches!(proto.as_str(), "awg" | "wireguard") {
                                b.opt("awg_server_port")
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                            } else {
                                None
                            }
                        });
                    let raw_port = explicit_raw_port.unwrap_or(default_port_str);
                    let listen_port = raw_port
                        .split(['-', ':', ',', ' ', '\t'])
                        .find(|s| !s.is_empty())
                        .and_then(|s| s.parse::<u16>().ok())
                        .unwrap_or(default_port_num);
                    let raw_port_is_multi = explicit_raw_port.is_some_and(|rp| {
                        rp.contains(['-', ':', ',']) || rp.chars().any(char::is_whitespace)
                    });
                    let mut listen_port_range = b
                        .opt("listen_port_range")
                        .map(|s| s.trim().to_string())
                        .unwrap_or_default();
                    if raw_port_is_multi {
                        listen_port_range = raw_port.to_string();
                    } else if proto.eq_ignore_ascii_case("mieru")
                        && explicit_raw_port.is_some()
                        && !listen_port_range.is_empty()
                        && !port_in_range_spec(listen_port, &listen_port_range)
                    {
                        listen_port_range.clear();
                    }
                    let label = b.opt("label").unwrap_or(&b.name).to_string();
                    let srv_uuid = b
                        .opt("server_uuid")
                        .or_else(|| b.opt("tewfai_uuid"))
                        .unwrap_or("")
                        .to_string();
                    let srv_pw = b
                        .opt("server_password")
                        .or_else(|| b.opt("password"))
                        .or_else(|| b.opt("tewfai_password"))
                        .unwrap_or("")
                        .to_string();
                    let flow = b.opt("vless_flow").unwrap_or("none").to_string();
                    let clients_managed = b.opt("clients_managed").is_some_and(parse_bool);

                    let parsed_from_json = b
                        .opt("clients_json")
                        .and_then(|raw_c| serde_json::from_str::<Vec<InboundClient>>(raw_c).ok());
                    let parsed_clients: Vec<InboundClient> = match parsed_from_json {
                        Some(v) if clients_managed || !v.is_empty() => v,
                        _ if clients_managed => Vec::new(),
                        _ => vec![InboundClient {
                            id: format!("cli-{}", b.name),
                            name: b.opt("server_username").unwrap_or(&label).to_string(),
                            enabled: true,
                            uuid: if srv_uuid.is_empty() {
                                crypto_gen::generate_uuid_v4()
                            } else {
                                srv_uuid.clone()
                            },
                            password: srv_pw.clone(),
                            flow: if flow == "none" {
                                String::new()
                            } else {
                                flow.clone()
                            },
                            sub_id: "default".to_string(),
                            up: 0,
                            down: 0,
                            total_limit_bytes: b
                                .opt("client_limit_bytes")
                                .and_then(|s| s.parse().ok())
                                .unwrap_or(0),
                            expiry_time: b
                                .opt("client_expiry_time")
                                .and_then(|s| s.parse().ok())
                                .unwrap_or(0),
                            ip_limit: b
                                .opt("client_ip_limit")
                                .and_then(|s| s.parse().ok())
                                .unwrap_or(0),
                            wg_public_key: b.opt("awg_peer_public_key").unwrap_or("").to_string(),
                            wg_private_key: b
                                .opt("awg_client_private_key")
                                .unwrap_or("")
                                .to_string(),
                            wg_client_ip: b
                                .csv_any(&[
                                    "awg_client_address",
                                    "awg_peer_allowed_ips",
                                    "awg_allowed_ips",
                                ])
                                .unwrap_or_else(|| "10.8.0.2/32".to_string()),
                        }],
                    };

                    let is_tailscale_proto = proto.eq_ignore_ascii_case("tailscale");
                    let is_json_inbound_proto = proto.eq_ignore_ascii_case("json_inbound");
                    let default_security = match proto.to_ascii_lowercase().as_str() {
                        "vless" => "reality",
                        "trojan" | "hysteria2" | "tuic" | "anytls" | "naive" | "fptn"
                        | "trusttunnel" | "tewfai" | "masque" | "openconnect" => "tls",
                        _ => "none",
                    };
                    let security = b
                        .opt("security")
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(default_security)
                        .to_string();
                    let socks_auth_enabled = match b.opt("socks_auth_enabled") {
                        Some(v) => parse_bool(v),
                        None => proto.eq_ignore_ascii_case("socks"),
                    };
                    let reality_short_id = b.csv_list("reality_short_id").join(",");
                    let awg_version = b
                        .opt("awg_version")
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| {
                            let has_v31 = b
                                .opt_any(&[
                                    "awg_rekey_after_time",
                                    "awg_rekey_timeout",
                                    "awg_reject_after_time",
                                    "awg_keepalive_timeout",
                                    "awg_max_handshake_attempts",
                                ])
                                .is_some()
                                || b.opt("awg_random_trailers").is_some_and(parse_bool)
                                || b.opt("awg_disable_cookies").is_some_and(parse_bool);
                            if has_v31 {
                                "3.1".to_string()
                            } else if b
                                .opt_any(&[
                                    "awg_header_protection_key",
                                    "awg_content_padding_addition",
                                ])
                                .is_some()
                            {
                                "3.0".to_string()
                            } else {
                                "2.0".to_string()
                            }
                        });
                    self.servers.push(InboundServer {
                        id: b.name.clone(),
                        enabled: b.opt("enabled").is_none_or(parse_bool),
                        label,
                        country: b.opt("server_country").unwrap_or("RU").to_string(),
                        protocol: proto,
                        listen: b.opt("listen").unwrap_or("0.0.0.0").to_string(),
                        listen_port,
                        listen_port_range,
                        public_host: b.opt("public_host").unwrap_or("").to_string(),
                        public_port: b
                            .opt("public_port")
                            .or_else(|| b.opt("external_port"))
                            .and_then(|s| s.trim().parse::<u16>().ok())
                            .unwrap_or(0),
                        open_firewall_port: if is_tailscale_proto || is_json_inbound_proto {
                            b.opt("open_firewall_port").is_some_and(parse_bool)
                        } else {
                            b.opt("open_firewall_port").is_none_or(parse_bool)
                        },
                        behind_reverse_proxy: b
                            .opt("behind_reverse_proxy")
                            .or_else(|| b.opt("reverse_proxy"))
                            .is_some_and(parse_bool),
                        routing_mode: b.opt("routing_mode").unwrap_or("rules").to_string(),
                        routing_section: b.opt("routing_section").unwrap_or("").to_string(),
                        security,
                        server_uuid: srv_uuid,
                        server_username: b.opt("server_username").unwrap_or("").to_string(),
                        password: srv_pw,
                        method: b
                            .opt("shadowsocks_method")
                            .or_else(|| b.opt("method"))
                            .unwrap_or("aes-128-gcm")
                            .to_string(),
                        vmess_alter_id: b
                            .opt("vmess_alter_id")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        socks_auth_enabled,
                        vless_flow: flow,
                        tls_server_name: b.opt("tls_server_name").unwrap_or("").to_string(),
                        tls_certificate_path: b
                            .opt("tls_certificate_path")
                            .unwrap_or("")
                            .to_string(),
                        tls_key_path: b.opt("tls_key_path").unwrap_or("").to_string(),
                        tls_alpn: b.list("tls_alpn"),
                        client_fingerprint: b
                            .opt("client_fingerprint")
                            .unwrap_or("chrome")
                            .to_string(),
                        reality_handshake_server: b
                            .opt("reality_handshake_server")
                            .unwrap_or("www.microsoft.com")
                            .to_string(),
                        reality_handshake_server_port: b
                            .opt("reality_handshake_server_port")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(443),
                        reality_private_key: b.opt("reality_private_key").unwrap_or("").to_string(),
                        reality_public_key: b.opt("reality_public_key").unwrap_or("").to_string(),
                        reality_short_id,
                        reality_max_time_difference: b
                            .opt("reality_max_time_difference")
                            .unwrap_or("")
                            .to_string(),
                        transport: b.opt("transport").unwrap_or("tcp").to_string(),
                        transport_path: b.opt("transport_path").unwrap_or("").to_string(),
                        transport_host: b.opt("transport_host").unwrap_or("").to_string(),
                        transport_xhttp_mode: b
                            .opt("transport_xhttp_mode")
                            .unwrap_or("")
                            .to_string(),
                        transport_hosts: b.list("transport_hosts"),
                        transport_service_name: b
                            .opt("transport_service_name")
                            .unwrap_or("")
                            .to_string(),
                        plugin: b.opt("plugin").unwrap_or("").to_string(),
                        plugin_opts: b.opt("plugin_opts").unwrap_or("").to_string(),
                        kcp_header_type: b.opt("kcp_header_type").unwrap_or("").to_string(),
                        kcp_seed: b.opt("kcp_seed").unwrap_or("").to_string(),
                        kcp_mtu: b.opt("kcp_mtu").and_then(|s| s.parse().ok()).unwrap_or(0),
                        kcp_tti: b.opt("kcp_tti").and_then(|s| s.parse().ok()).unwrap_or(0),
                        kcp_uplink_capacity: b
                            .opt("kcp_uplink_capacity")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        kcp_downlink_capacity: b
                            .opt("kcp_downlink_capacity")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        kcp_congestion: b.opt("kcp_congestion").is_some_and(parse_bool),
                        kcp_read_buffer_size: b
                            .opt("kcp_read_buffer_size")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        kcp_write_buffer_size: b
                            .opt("kcp_write_buffer_size")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        kcp_raw: b.opt("kcp_raw").is_some_and(parse_bool),
                        anytls_padding_scheme: b
                            .opt("anytls_padding_scheme")
                            .unwrap_or("")
                            .to_string(),
                        tewfai_uuid: b.opt("tewfai_uuid").unwrap_or("").to_string(),
                        tewfai_password: b.opt("tewfai_password").unwrap_or("").to_string(),
                        tewfai_inbound_transport: b
                            .opt("tewfai_inbound_transport")
                            .unwrap_or("tcp")
                            .to_string(),
                        tewfai_inner_cipher: b
                            .opt("tewfai_inner_cipher")
                            .unwrap_or("aes-256-gcm")
                            .to_string(),
                        tewfai_shaper_profile: b
                            .opt("tewfai_shaper_profile")
                            .unwrap_or("adaptive")
                            .to_string(),
                        tewfai_morph_profile: b
                            .opt("tewfai_morph_profile")
                            .unwrap_or("auto")
                            .to_string(),
                        tewfai_pqc_enabled: b.opt("tewfai_pqc_enabled").is_some_and(parse_bool),
                        tewfai_handover_enabled: b
                            .opt("tewfai_handover_enabled")
                            .is_some_and(parse_bool),
                        tewfai_fec_enabled: b.opt("tewfai_fec_enabled").is_some_and(parse_bool),
                        tewfai_shaper_enabled: b
                            .opt("tewfai_shaper_enabled")
                            .is_some_and(parse_bool),
                        tewfai_mtu: b
                            .opt("tewfai_mtu")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        tewfai_max_streams: b
                            .opt("tewfai_max_streams")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        hysteria2_obfs_type: b.opt("hysteria2_obfs_type").unwrap_or("").to_string(),
                        hysteria2_obfs_password: b
                            .opt("hysteria2_obfs_password")
                            .unwrap_or("")
                            .to_string(),
                        hysteria2_up_mbps: b
                            .opt("hysteria2_up_mbps")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(100),
                        hysteria2_down_mbps: b
                            .opt("hysteria2_down_mbps")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(100),
                        tuic_congestion_control: b
                            .opt("tuic_congestion_control")
                            .unwrap_or("bbr")
                            .to_string(),
                        shadowtls_handshake_server: b
                            .opt("shadowtls_handshake_server")
                            .unwrap_or("www.microsoft.com")
                            .to_string(),
                        shadowtls_handshake_server_port: b
                            .opt("shadowtls_handshake_server_port")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(443),
                        shadowtls_version: b
                            .opt("shadowtls_version")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(3),
                        shadowtls_detour: b.opt("shadowtls_detour").unwrap_or("").to_string(),
                        mieru_transport: b.opt("mieru_transport").unwrap_or("TCP").to_string(),
                        trusttunnel_quic: b.opt("trusttunnel_quic").is_some_and(parse_bool),
                        masque_ipv4_pool: b
                            .opt("masque_ipv4_pool")
                            .unwrap_or("172.16.0.0/24")
                            .to_string(),
                        masque_ipv6_pool: b.opt("masque_ipv6_pool").unwrap_or("").to_string(),
                        masque_mtu: b
                            .opt("masque_mtu")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(1400),
                        openconnect_cookie: b.opt("openconnect_cookie").unwrap_or("").to_string(),
                        openconnect_flavor: b
                            .opt("openconnect_flavor")
                            .unwrap_or("anyconnect")
                            .to_string(),
                        openconnect_user_agent: b
                            .opt("openconnect_user_agent")
                            .unwrap_or("")
                            .to_string(),
                        openconnect_local_hostname: b
                            .opt("openconnect_local_hostname")
                            .unwrap_or("")
                            .to_string(),
                        openconnect_urlpath: b.opt("openconnect_urlpath").unwrap_or("").to_string(),
                        openconnect_address: b
                            .opt("openconnect_address")
                            .unwrap_or("172.16.1.2/24")
                            .to_string(),
                        openconnect_mtu: b
                            .opt("openconnect_mtu")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(1400),
                        openconnect_ip: b.opt("openconnect_ip").is_some_and(parse_bool),
                        openconnect_esp: b.opt("openconnect_esp").is_some_and(parse_bool),
                        openconnect_dtls: b.opt("openconnect_dtls").is_some_and(parse_bool),
                        mtproto_secret: b.opt("mtproto_secret").unwrap_or("").to_string(),
                        mtproto_adtag: b
                            .opt("mtproto_adtag")
                            .or_else(|| b.opt("adtag"))
                            .unwrap_or("")
                            .to_string(),
                        mtproto_faketls: b
                            .opt("mtproto_faketls")
                            .unwrap_or("google.com")
                            .to_string(),
                        mtproto_telegram_ws: b.opt("mtproto_telegram_ws").is_some_and(parse_bool),
                        mtproto_padding: b.opt("mtproto_padding").is_some_and(parse_bool),
                        mtproto_concurrency: b
                            .opt("mtproto_concurrency")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        mtproto_domain_fronting_port: b
                            .opt("mtproto_domain_fronting_port")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        mtproto_domain_fronting_ip: b
                            .opt("mtproto_domain_fronting_ip")
                            .unwrap_or("")
                            .to_string(),
                        mtproto_domain_fronting_proxy_protocol: b
                            .opt("mtproto_domain_fronting_proxy_protocol")
                            .is_some_and(parse_bool),
                        mtproto_prefer_ip: b.opt("mtproto_prefer_ip").unwrap_or("").to_string(),
                        mtproto_auto_update: b.opt("mtproto_auto_update").is_some_and(parse_bool),
                        mtproto_allow_fallback_on_unknown_dc: b
                            .opt("mtproto_allow_fallback_on_unknown_dc")
                            .map(parse_bool)
                            .unwrap_or(true),
                        mtproto_tolerate_time_skewness: b
                            .opt("mtproto_tolerate_time_skewness")
                            .map(|raw| {
                                let t = raw.trim().to_ascii_lowercase();
                                !t.is_empty() && !matches!(t.as_str(), "0" | "false" | "no" | "off")
                            })
                            .unwrap_or(true),
                        mtproto_idle_timeout: b
                            .opt("mtproto_idle_timeout")
                            .unwrap_or("")
                            .to_string(),
                        mtproto_handshake_timeout: b
                            .opt("mtproto_handshake_timeout")
                            .unwrap_or("")
                            .to_string(),
                        awg_version,
                        awg_mtu: b
                            .opt("awg_mtu")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(1280),
                        awg_local_address: b
                            .csv_any(&["awg_local_address"])
                            .unwrap_or_else(|| "10.8.0.1/24".to_string()),
                        awg_client_address: b
                            .csv_any(&[
                                "awg_client_address",
                                "awg_peer_allowed_ips",
                                "awg_allowed_ips",
                            ])
                            .unwrap_or_else(|| "10.8.0.2/32".to_string()),
                        awg_dns: b.opt("awg_dns").unwrap_or("1.1.1.1").to_string(),
                        awg_jc: b.opt("awg_jc").and_then(|s| s.parse().ok()).unwrap_or(4),
                        awg_jmin: b.opt("awg_jmin").and_then(|s| s.parse().ok()).unwrap_or(40),
                        awg_jmax: b.opt("awg_jmax").and_then(|s| s.parse().ok()).unwrap_or(70),
                        awg_s1: b.opt("awg_s1").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_s2: b.opt("awg_s2").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_s3: b.opt("awg_s3").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_s4: b.opt("awg_s4").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_h1: b
                            .opt("awg_h1")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("1")
                            .to_string(),
                        awg_h2: b
                            .opt("awg_h2")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("2")
                            .to_string(),
                        awg_h3: b
                            .opt("awg_h3")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("3")
                            .to_string(),
                        awg_h4: b
                            .opt("awg_h4")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("4")
                            .to_string(),
                        awg_i1: b.opt("awg_i1").unwrap_or("").to_string(),
                        awg_i2: b.opt("awg_i2").unwrap_or("").to_string(),
                        awg_i3: b.opt("awg_i3").unwrap_or("").to_string(),
                        awg_i4: b.opt("awg_i4").unwrap_or("").to_string(),
                        awg_i5: b.opt("awg_i5").unwrap_or("").to_string(),
                        awg_j1: b.opt("awg_j1").unwrap_or("").to_string(),
                        awg_j2: b.opt("awg_j2").unwrap_or("").to_string(),
                        awg_j3: b.opt("awg_j3").unwrap_or("").to_string(),
                        awg_itime: b.opt("awg_itime").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_header_protection_key: b
                            .opt("awg_header_protection_key")
                            .unwrap_or("")
                            .to_string(),
                        awg_content_padding_addition: b
                            .opt("awg_content_padding_addition")
                            .unwrap_or("")
                            .to_string(),
                        awg_random_trailers: b.opt("awg_random_trailers").is_some_and(parse_bool),
                        awg_disable_cookies: b.opt("awg_disable_cookies").is_some_and(parse_bool),
                        awg_rekey_after_time: b
                            .opt("awg_rekey_after_time")
                            .unwrap_or("")
                            .to_string(),
                        awg_rekey_timeout: b.opt("awg_rekey_timeout").unwrap_or("").to_string(),
                        awg_reject_after_time: b
                            .opt("awg_reject_after_time")
                            .unwrap_or("")
                            .to_string(),
                        awg_keepalive_timeout: b
                            .opt("awg_keepalive_timeout")
                            .unwrap_or("")
                            .to_string(),
                        awg_max_handshake_attempts: b
                            .opt("awg_max_handshake_attempts")
                            .unwrap_or("")
                            .to_string(),
                        awg_keepalive: b
                            .opt("awg_keepalive")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(25),
                        awg_private_key: b.opt("awg_private_key").unwrap_or("").to_string(),
                        awg_server_public_key: b
                            .opt("awg_server_public_key")
                            .unwrap_or("")
                            .to_string(),
                        awg_client_private_key: b
                            .opt("awg_client_private_key")
                            .unwrap_or("")
                            .to_string(),
                        awg_peer_public_key: b.opt("awg_peer_public_key").unwrap_or("").to_string(),
                        awg_preshared_key: b.opt("awg_preshared_key").unwrap_or("").to_string(),
                        tailscale_auth_key: b.opt("tailscale_auth_key").unwrap_or("").to_string(),
                        tailscale_control_url: b
                            .opt("tailscale_control_url")
                            .unwrap_or("")
                            .to_string(),
                        tailscale_hostname: b.opt("tailscale_hostname").unwrap_or("").to_string(),
                        tailscale_advertise_exit_node: b
                            .opt("tailscale_advertise_exit_node")
                            .is_some_and(parse_bool),
                        tailscale_advertise_routes: b.csv_list("tailscale_advertise_routes"),
                        tailscale_accept_routes: b
                            .opt("tailscale_accept_routes")
                            .is_some_and(parse_bool),
                        tailscale_mode: b.opt("tailscale_mode").unwrap_or("").to_string(),
                        tailscale_auto_firewall: b
                            .opt("tailscale_auto_firewall")
                            .is_some_and(parse_bool),
                        tailscale_masquerade: b.opt("tailscale_masquerade").is_some_and(parse_bool),
                        tailscale_use_exit_node: b
                            .opt("tailscale_use_exit_node")
                            .or_else(|| b.opt("tailscale_exit_node"))
                            .unwrap_or("")
                            .to_string(),
                        tailscale_ephemeral: b.opt("tailscale_ephemeral").is_some_and(parse_bool),
                        tailscale_exit_node_allow_lan_access: b
                            .opt("tailscale_exit_node_allow_lan_access")
                            .is_some_and(parse_bool),
                        tailscale_accept_dns: b.opt("tailscale_accept_dns").is_none_or(parse_bool),
                        tailscale_accept_default_resolvers: b
                            .opt("tailscale_accept_default_resolvers")
                            .is_none_or(parse_bool),
                        tailscale_relay_server_port: b
                            .opt("tailscale_relay_server_port")
                            .unwrap_or("")
                            .to_string(),
                        tailscale_relay_server_static_endpoints: b
                            .csv_list("tailscale_relay_server_static_endpoints"),
                        tailscale_system_interface: b
                            .opt("tailscale_system_interface")
                            .is_some_and(parse_bool),
                        tailscale_system_interface_name: b
                            .opt("tailscale_system_interface_name")
                            .unwrap_or("")
                            .to_string(),
                        tailscale_system_interface_mtu: b
                            .opt("tailscale_system_interface_mtu")
                            .unwrap_or("")
                            .to_string(),
                        tailscale_udp_timeout: b
                            .opt("tailscale_udp_timeout")
                            .unwrap_or("")
                            .to_string(),
                        isolate_lan_for_users: b
                            .opt("isolate_lan_for_users")
                            .is_some_and(parse_bool),
                        isolated_users: b.list("isolated_users"),
                        isolated_subnets: b.list("isolated_subnets"),
                        wdtt_mode: b.opt("wdtt_mode").unwrap_or("").to_string(),
                        wdtt_obfs: b.opt("wdtt_obfs").unwrap_or("").to_string(),
                        wdtt_raw_port: b
                            .opt("wdtt_raw_port")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        wdtt_network: b.opt("wdtt_network").unwrap_or("").to_string(),
                        wdtt_ipv4_pool: b.opt("wdtt_ipv4_pool").unwrap_or("").to_string(),
                        wdtt_raw_ipv4_pool: b.opt("wdtt_raw_ipv4_pool").unwrap_or("").to_string(),
                        wdtt_client_dns: b.opt("wdtt_client_dns").unwrap_or("").to_string(),
                        wdtt_mtu: b.opt("wdtt_mtu").and_then(|s| s.parse().ok()).unwrap_or(0),
                        clients_managed,
                        clients: parsed_clients,
                        inbound_json: b.opt("inbound_json").unwrap_or("").to_string(),
                    });
                    imported += 1;
                }
                #[cfg(feature = "parental")]
                "profile" | "parental_profile" => {
                    let mut device_ips = b.list("device_ip");
                    for extra in b.list("device_ips") {
                        if !device_ips.contains(&extra) {
                            device_ips.push(extra);
                        }
                    }
                    for extra in b.list("devices") {
                        if !device_ips.contains(&extra) {
                            device_ips.push(extra);
                        }
                    }
                    self.profiles.push(ParentalProfile {
                        id: b.name.clone(),
                        enabled: b.opt("enabled").is_none_or(parse_bool),
                        label: b
                            .opt("label")
                            .or_else(|| b.opt("name"))
                            .unwrap_or(&b.name)
                            .to_string(),
                        avatar: b.opt("avatar").unwrap_or("").to_string(),
                        device_ips,
                        safe_search: b.opt("safe_search").is_some_and(parse_bool),
                        block_doh: b.opt("block_doh").is_some_and(parse_bool),
                        daily_quota_minutes: b
                            .opt("daily_quota_minutes")
                            .or_else(|| b.opt("daily_limit_minutes"))
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        used_minutes_today: b
                            .opt("used_minutes_today")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        paused_until_unix: b
                            .opt("paused_until_unix")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        blocked_categories: b.list("blocked_categories"),
                        blocked_domains: b.list("blocked_domains"),
                        schedule_ref: b
                            .opt("schedule_ref")
                            .or_else(|| b.opt("schedule"))
                            .unwrap_or("")
                            .to_string(),
                        notify: b.opt("notify").is_some_and(parse_bool),
                    });
                    imported += 1;
                }
                #[cfg(feature = "parental")]
                "schedule" | "parental_schedule" => {
                    let mut profile_refs = b.list("profile");
                    for extra in b.list("profile_refs") {
                        if !profile_refs.contains(&extra) {
                            profile_refs.push(extra);
                        }
                    }
                    let mut device_ips = b.list("device_ip");
                    for extra in b.list("device_ips") {
                        if !device_ips.contains(&extra) {
                            device_ips.push(extra);
                        }
                    }
                    self.schedules.push(ScheduleRule {
                        id: b.name.clone(),
                        enabled: b.opt("enabled").is_none_or(parse_bool),
                        label: b
                            .opt("label")
                            .or_else(|| b.opt("name"))
                            .unwrap_or(&b.name)
                            .to_string(),
                        profile_refs,
                        device_ips,
                        target: b
                            .opt("target")
                            .or_else(|| b.opt("target_id"))
                            .unwrap_or("")
                            .to_string(),
                        sections: b.list("sections"),
                        action: b.opt("action").unwrap_or("block").to_string(),
                        time_mode: b.opt("time_mode").unwrap_or("range").to_string(),
                        start_time: b.opt("start_time").unwrap_or("").to_string(),
                        end_time: b.opt("end_time").unwrap_or("").to_string(),
                        days: b.list("days"),
                        daily_quota_minutes: b
                            .opt("daily_quota_minutes")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        blocked_domains: b.list("blocked_domains"),
                        blocked_categories: b.list("blocked_categories"),
                        mode: b.opt("mode").unwrap_or("").to_string(),
                        dns_level: b.opt("dns_level").unwrap_or("").to_string(),
                        notify: b.opt("notify").is_some_and(parse_bool),
                    });
                    imported += 1;
                }
                #[cfg(feature = "parental")]
                "guest_mode" => {
                    self.guest_mode = GuestModeConfig {
                        enabled: b.opt("enabled").is_some_and(parse_bool),
                        mode: b.opt("mode").unwrap_or("selected").to_string(),
                        guest_devices: b.list("guest_devices"),
                        trusted_devices: b.list("trusted_devices"),
                        isolate_lan: b.opt("isolate_lan").is_none_or(parse_bool),
                        block_router_admin: b.opt("block_router_admin").is_none_or(parse_bool),
                        allow_proxy: b.opt("allow_proxy").is_none_or(parse_bool),
                        daily_time_limit: b
                            .opt("daily_time_limit")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        daily_traffic_limit: b
                            .opt("daily_traffic_limit")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        bandwidth_limit_mbps: b
                            .opt("bandwidth_limit_mbps")
                            .or_else(|| b.opt("bandwidth_limit"))
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        allowed_ports: b
                            .list("allowed_ports")
                            .into_iter()
                            .filter_map(|p| p.parse::<u16>().ok())
                            .collect(),
                        allowed_domains: b.list("allowed_domains"),
                        landing_url: b.opt("landing_url").unwrap_or("").to_string(),
                        start_time: b.opt("start_time").unwrap_or("").to_string(),
                        end_time: b.opt("end_time").unwrap_or("").to_string(),
                        days: b.list("days"),
                        notify: b.opt("notify").is_some_and(parse_bool),
                    };
                    imported += 1;
                }
                _ => {}
            }
        }
        for b in blocks {
            if b.kind != "section" {
                continue;
            }
            let refs = b.list("outbound_source_refs");
            let allow_generic = refs.len() == 1;
            for ref_id in &refs {
                let Some(src) = self.outbound_sources.iter_mut().find(|s| s.id == *ref_id) else {
                    continue;
                };
                let ref_matches_type = ref_id.starts_with("src_")
                    && ref_id[4..].split('_').next().is_some_and(|prefix| {
                        prefix.eq_ignore_ascii_case(&src.source_type)
                            || (prefix.eq_ignore_ascii_case("wg") && src.source_type == "wireguard")
                    });
                if allow_generic || ref_matches_type {
                    fill_outbound_source_from_uci_block(src, b, true, allow_generic);
                }
            }
        }
        let mut legacy_balancer_aliases: HashMap<String, String> = HashMap::new();
        imported += self.import_balancer_blocks_from_uci(
            blocks,
            &mut balancer_section_links,
            &mut legacy_balancer_aliases,
        );
        imported += self.apply_legacy_priority_and_links_migration(
            blocks,
            &balancer_section_links,
            &legacy_balancer_aliases,
        );
        self.reconcile_masque_node_renames(&prev_sources);
        self.apply_relax_probe_intervals_v1();
        self.apply_fail_closed_auto_defaults();
        self.apply_selective_tproxy_default_v1();
        self.apply_ai_lists_1_8();
        self.apply_strip_redundant_composite_parent_domains_v1();
        self.apply_separate_condition_domains_v1(None);
        self.apply_section_condition_operator_default_or_v1();
        imported
    }

    #[inline(never)]
    fn import_balancer_blocks_from_uci(
        &mut self,
        blocks: &[LegacyUciBlock],
        balancer_section_links: &mut Vec<(String, Vec<String>)>,
        legacy_balancer_aliases: &mut HashMap<String, String>,
    ) -> usize {
        let parse_bool = |v: &str| v == "1" || v.eq_ignore_ascii_case("true") || v == "yes";
        let mut imported = 0usize;

        let parse_one = |b: &LegacyUciBlock,
                         bal_id: String,
                         bal_name: String,
                         balancer_type: String| {
            let check_interval = b
                .opt("check_interval")
                .or_else(|| b.opt("interval"))
                .map(parse_duration_secs)
                .unwrap_or(180);
            let default_mode = if balancer_type.eq_ignore_ascii_case("priority") {
                "priority"
            } else {
                "least_test"
            };
            let balancer_mode = if balancer_type.eq_ignore_ascii_case("priority") {
                "priority".to_string()
            } else {
                b.opt("mode").unwrap_or(default_mode).to_string()
            };
            let default_interrupt =
                default_balancer_interrupt_exist_connections(&balancer_type, &balancer_mode);
            let default_pick_fastest = balancer_type.eq_ignore_ascii_case("priority");
            let (detect_server_country, detect_server_country_mode) =
                parse_detect_server_country_uci(b.opt("detect_server_country"));
            Box::new(BalancerConfig {
                id: bal_id,
                enabled: b.opt("enabled").is_none_or(parse_bool),
                name: bal_name,
                balancer_type,
                mode: balancer_mode,
                testing_url: b
                    .opt("testing_url")
                    .or_else(|| b.opt("health_url"))
                    .or_else(|| b.opt("url"))
                    .unwrap_or("https://www.gstatic.com/generate_204")
                    .to_string(),
                testing_urls: b.list("testing_urls"),
                expected_status_by_url: parse_expected_status_by_url_list(
                    &b.list("expected_status_by_url"),
                ),
                multi_url_strategy: b
                    .opt("multi_url_strategy")
                    .or_else(|| b.opt("url_aggregation"))
                    .unwrap_or("")
                    .to_string(),
                check_interval,
                check_interval_jitter: b
                    .opt("check_interval_jitter")
                    .and_then(|s| s.trim().trim_end_matches('%').trim().parse().ok())
                    .unwrap_or(0),
                urltest_active_check_interval: b
                    .opt("urltest_active_check_interval")
                    .or_else(|| {
                        if b.kind == "urltest" {
                            b.opt("interval")
                        } else {
                            None
                        }
                    })
                    .unwrap_or("")
                    .to_string(),
                idle_timeout: b.opt("idle_timeout").unwrap_or("").to_string(),
                tolerance: b
                    .opt("tolerance")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(50),
                sticky_hash: b
                    .opt("sticky_hash")
                    .or_else(|| b.opt("sticky_hash_field"))
                    .unwrap_or("")
                    .to_string(),
                quota_mib: b.opt("quota_mib").and_then(|s| s.parse().ok()).unwrap_or(0),
                fallback_section: b.opt("fallback_section").unwrap_or("").to_string(),
                balancer_pool: b.list("balancer_pool"),
                passive_check: b.opt("passive_check").is_none_or(parse_bool),
                early_abort: b
                    .opt("early_abort")
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty() && s != "auto")
                    .map(|s| parse_bool(&s)),
                early_abort_threshold: b
                    .opt("early_abort_threshold")
                    .and_then(|s| s.trim().parse().ok())
                    .unwrap_or(0),
                early_abort_quarantine: b
                    .opt("early_abort_quarantine")
                    .unwrap_or("")
                    .trim()
                    .to_string(),
                interrupt_exist_connections: b
                    .opt("interrupt_exist_connections")
                    .map(parse_bool)
                    .unwrap_or(default_interrupt),
                health_urls: b.list("health_urls"),
                active_check_interval: if default_pick_fastest {
                    b.opt("active_check_interval").unwrap_or("15s").to_string()
                } else {
                    b.opt("active_check_interval").unwrap_or("").to_string()
                },
                check_timeout: b.opt("check_timeout").unwrap_or("2s").to_string(),
                recovery_check_interval: b
                    .opt("recovery_check_interval")
                    .unwrap_or("30s")
                    .to_string(),
                pick_fastest: b
                    .opt("pick_fastest")
                    .map(parse_bool)
                    .unwrap_or(default_pick_fastest),
                switch_to_faster_same_priority: b
                    .opt("switch_to_faster_same_priority")
                    .is_some_and(parse_bool),
                fastest_check_interval: b
                    .opt("fastest_check_interval")
                    .unwrap_or("10m")
                    .to_string(),
                filter_mode: b.opt("filter_mode").unwrap_or("").to_string(),
                detect_server_country,
                detect_server_country_mode,
                pin_dashboard: b.opt("pin_dashboard").is_some_and(parse_bool),
                include_proxy_parameters: b.opt("include_proxy_parameters").is_some_and(parse_bool),
                exclude_proxy_parameters: b.opt("exclude_proxy_parameters").is_some_and(parse_bool),
                include_prefixes: b.list("include_prefixes"),
                include_country_flags: b.merge_lists("include_countries", "include_country_flags"),
                include_servers: b.merge_raw_lists("include_outbounds", "include_servers"),
                include_regex: b.raw_list("include_regex"),
                include_name_regex: b.opt("include_name_regex").unwrap_or("").to_string(),
                include_protocols: b.list("include_protocols"),
                include_transports: b.list("include_transports"),
                include_security_types: b
                    .merge_lists("include_securities", "include_security_types"),
                include_ports: b.list("include_ports"),
                exclude_prefixes: b.list("exclude_prefixes"),
                exclude_country_flags: b.merge_lists("exclude_countries", "exclude_country_flags"),
                exclude_servers: b.merge_raw_lists("exclude_outbounds", "exclude_servers"),
                exclude_regex: b.raw_list("exclude_regex"),
                exclude_name_regex: b.opt("exclude_name_regex").unwrap_or("").to_string(),
                exclude_protocols: b.list("exclude_protocols"),
                exclude_transports: b.list("exclude_transports"),
                exclude_security_types: b
                    .merge_lists("exclude_securities", "exclude_security_types"),
                exclude_ports: b.list("exclude_ports"),
                outbound_group_levels: b.list("outbound_group_levels"),
                ..Default::default()
            })
        };

        // Pass A: import canonical 2.0 `balancer` blocks first so legacy blocks never shadow or duplicate them.
        for b in blocks.iter().filter(|b| b.kind == "balancer") {
            let balancer_type = b.opt("balancer_type").unwrap_or("urltest").to_string();
            let bal_name = b.opt("name").unwrap_or(&b.name).to_string();
            let sec_ref = b.opt("section").unwrap_or("").trim();
            let bal_id = if !b.name.trim().is_empty() {
                b.name.clone()
            } else if sec_ref.is_empty() {
                format!(
                    "bal_{}",
                    bal_name.trim().to_ascii_lowercase().replace(' ', "_")
                )
            } else {
                format!("bal_{sec_ref}_{bal_name}")
            };
            let sec_links = b.list("section");
            if let Some(existing) = self.balancers.iter().find(|e| e.id == bal_id) {
                if !sec_links.is_empty() {
                    balancer_section_links.push((existing.id.clone(), sec_links));
                }
                continue;
            }
            balancer_section_links.push((bal_id.clone(), sec_links));
            self.balancers
                .push(*parse_one(b, bal_id, bal_name, balancer_type));
            imported += 1;
        }

        // Pass B: import legacy `urltest` / `priority_group` only if no equivalent balancer already exists (#731).
        for b in blocks
            .iter()
            .filter(|b| matches!(b.kind.as_str(), "urltest" | "priority_group"))
        {
            let default_btype = if b.kind == "priority_group" {
                "priority"
            } else {
                "urltest"
            };
            let balancer_type = b.opt("balancer_type").unwrap_or(default_btype).to_string();
            let bal_name = b.opt("name").unwrap_or(&b.name).to_string();
            let sec_ref = b.opt("section").unwrap_or("").trim();
            let sec_links = b.list("section");
            let expected_id = if sec_ref.is_empty() {
                format!(
                    "bal_{}",
                    bal_name.trim().to_ascii_lowercase().replace(' ', "_")
                )
            } else {
                format!("bal_{sec_ref}_{bal_name}")
            };
            let norm_name = bal_name.trim();
            let canonical_id = self
                .balancers
                .iter()
                .find(|existing| {
                    (!b.name.is_empty() && existing.id == b.name)
                        || existing.id == expected_id
                        || (existing.balancer_type.eq_ignore_ascii_case(&balancer_type)
                            && !norm_name.is_empty()
                            && existing.name.trim().eq_ignore_ascii_case(norm_name))
                })
                .map(|existing| existing.id.clone());

            if let Some(canon_id) = canonical_id {
                if !b.name.is_empty() && b.name != canon_id {
                    legacy_balancer_aliases.insert(b.name.clone(), canon_id.clone());
                }
                if !sec_links.is_empty() {
                    balancer_section_links.push((canon_id, sec_links));
                }
                continue;
            }

            let bal_id = if b.kind == "urltest" && (b.name.is_empty() || b.name.starts_with("cfg"))
            {
                expected_id
            } else if !b.name.trim().is_empty() {
                b.name.clone()
            } else {
                expected_id
            };
            balancer_section_links.push((bal_id.clone(), sec_links));
            self.balancers
                .push(*parse_one(b, bal_id, bal_name, balancer_type));
            imported += 1;
        }

        imported
    }

    #[inline(never)]
    fn apply_legacy_priority_and_links_migration(
        &mut self,
        blocks: &[LegacyUciBlock],
        balancer_section_links: &[(String, Vec<String>)],
        legacy_balancer_aliases: &HashMap<String, String>,
    ) -> usize {
        let mut added = 0usize;
        let push_unique = |vec: &mut Vec<String>, item: String| {
            if !item.is_empty() && !vec.contains(&item) {
                vec.push(item);
            }
        };

        // 1. Migrate inline section `selector_proxy_links` / `proxy_links` into an OutboundSource.
        for b in blocks.iter().filter(|b| b.kind == "section") {
            let mut links: Vec<String> = Vec::new();
            let mut push_lines = |raw: &str| {
                for line in raw.lines() {
                    let t = line.trim();
                    if !t.is_empty() && !t.starts_with('#') {
                        push_unique(&mut links, t.to_string());
                    }
                }
            };
            for key in ["selector_proxy_links", "proxy_links"] {
                for item in b.raw_list(key) {
                    push_lines(&item);
                }
            }
            for key in ["selector_proxy_links_text", "proxy_links_text"] {
                if let Some(raw) = b.opt(key) {
                    push_lines(raw);
                }
            }
            if links.is_empty() {
                continue;
            }
            let Some(sec_idx) = self.sections.iter().position(|s| s.id == b.name) else {
                continue;
            };
            let existing_src_id = self.sections[sec_idx]
                .outbound_source_refs
                .iter()
                .find(|rid| {
                    self.outbound_sources.iter().any(|s| {
                        s.id == **rid && matches!(s.source_type.as_str(), "links" | "selector")
                    })
                })
                .cloned();
            if let Some(src_id) = existing_src_id {
                if let Some(src) = self.outbound_sources.iter_mut().find(|s| s.id == src_id) {
                    for l in links {
                        push_unique(&mut src.proxy_links, l);
                    }
                }
                continue;
            }
            let src_id = format!("src_{}_links", b.name);
            let sec_label = self.sections[sec_idx].label.clone();
            if let Some(src) = self.outbound_sources.iter_mut().find(|s| s.id == src_id) {
                for l in links {
                    push_unique(&mut src.proxy_links, l);
                }
            } else {
                self.outbound_sources.push(OutboundSource {
                    id: src_id.clone(),
                    enabled: true,
                    name: format!("{sec_label} (links)"),
                    source_type: "links".to_string(),
                    proxy_links: links,
                    ..Default::default()
                });
                added += 1;
            }
            push_unique(&mut self.sections[sec_idx].outbound_source_refs, src_id);
        }

        // 1b. Migrate legacy `subscription_url` & `section_interface` blocks + inline section sources.
        for b in blocks.iter().filter(|b| b.kind == "subscription_url") {
            let Some(url) = b.opt("url").map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            let sec_id = b.opt("section").map(str::trim).unwrap_or("");
            let sub_name = b
                .opt("name")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(url);
            let sub_enabled = b.opt("enabled").is_none_or(parse_uci_bool);
            let sub_prefix = b.opt("prefix").map(str::trim).unwrap_or("");
            let src_id = if !b.name.is_empty() && b.name != "subscription_url" {
                format!("src_{}", b.name)
            } else {
                format!(
                    "src_sub_{}",
                    sec_id.to_ascii_lowercase().replace([' ', '-'], "_")
                )
            };
            if let Some(existing) = self.outbound_sources.iter_mut().find(|s| {
                s.id == src_id
                    || s.subscription_urls
                        .iter()
                        .any(|u| u.trim().eq_ignore_ascii_case(url))
            }) {
                push_unique(&mut existing.subscription_urls, url.to_string());
                let exist_id = existing.id.clone();
                if let Some(sec) = self.sections.iter_mut().find(|s| s.id == sec_id) {
                    push_unique(&mut sec.outbound_source_refs, exist_id);
                }
            } else {
                self.outbound_sources.push(OutboundSource {
                    id: src_id.clone(),
                    enabled: sub_enabled,
                    name: sub_name.to_string(),
                    source_type: "subscription".to_string(),
                    subscription_urls: vec![url.to_string()],
                    prefix_nodes: !sub_prefix.is_empty(),
                    node_prefix: sub_prefix.to_string(),
                    ..Default::default()
                });
                added += 1;
                if let Some(sec) = self.sections.iter_mut().find(|s| s.id == sec_id) {
                    push_unique(&mut sec.outbound_source_refs, src_id);
                }
            }
        }
        for b in blocks.iter().filter(|b| b.kind == "section_interface") {
            let Some(sec_id) = b.opt("section").map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            let Some(iface) = b
                .opt("interface")
                .or_else(|| b.opt("name"))
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            if let Some(sec) = self.sections.iter_mut().find(|s| s.id == sec_id) {
                push_unique(&mut sec.interfaces, iface.to_string());
            }
        }
        for b in blocks.iter().filter(|b| b.kind == "section") {
            let Some(sec_idx) = self.sections.iter().position(|s| s.id == b.name) else {
                continue;
            };
            let sec_label = self.sections[sec_idx].label.clone();
            let sub_urls: Vec<String> = b
                .clean_tokens(&["subscription_urls", "subscription_url", "url"])
                .into_iter()
                .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
                .collect();
            if !sub_urls.is_empty() && self.sections[sec_idx].outbound_source_refs.is_empty() {
                let src_id = format!("src_{}_sub", b.name);
                if !self.outbound_sources.iter().any(|s| s.id == src_id) {
                    self.outbound_sources.push(OutboundSource {
                        id: src_id.clone(),
                        enabled: true,
                        name: format!("{sec_label} (subscription)"),
                        source_type: "subscription".to_string(),
                        subscription_urls: sub_urls,
                        ..Default::default()
                    });
                    added += 1;
                }
                push_unique(&mut self.sections[sec_idx].outbound_source_refs, src_id);
            }
            let raw_ojs = b.raw_list("outbound_jsons");
            if !raw_ojs.is_empty()
                && !self.sections[sec_idx]
                    .outbound_source_refs
                    .iter()
                    .any(|rid| {
                        self.outbound_sources
                            .iter()
                            .any(|s| s.id == *rid && s.source_type == "outbound_json")
                    })
            {
                let src_id = format!("src_{}_json", b.name);
                if !self.outbound_sources.iter().any(|s| s.id == src_id) {
                    self.outbound_sources.push(OutboundSource {
                        id: src_id.clone(),
                        enabled: true,
                        name: format!("{sec_label} (JSON)"),
                        source_type: "outbound_json".to_string(),
                        outbound_jsons: raw_ojs,
                        ..Default::default()
                    });
                    added += 1;
                }
                push_unique(&mut self.sections[sec_idx].outbound_source_refs, src_id);
            }
            let amnezia_raw = b.raw_list("amnezia_configs");
            if !amnezia_raw.is_empty()
                && !self.sections[sec_idx]
                    .outbound_source_refs
                    .iter()
                    .any(|rid| {
                        self.outbound_sources
                            .iter()
                            .any(|s| s.id == *rid && s.source_type == "amnezia")
                    })
            {
                let src_id = format!("src_{}_awg", b.name);
                if !self.outbound_sources.iter().any(|s| s.id == src_id) {
                    self.outbound_sources.push(OutboundSource {
                        id: src_id.clone(),
                        enabled: true,
                        name: format!("{sec_label} (Amnezia)"),
                        source_type: "amnezia".to_string(),
                        amnezia_configs: amnezia_raw,
                        ..Default::default()
                    });
                    added += 1;
                }
                push_unique(&mut self.sections[sec_idx].outbound_source_refs, src_id);
            }
        }

        // 2. Link `balancer` / `urltest` / `priority_group` blocks with `option section` to section.balancer_refs.
        for (bal_id, sec_refs) in balancer_section_links {
            if !self.balancers.iter().any(|bal| bal.id == *bal_id) {
                continue;
            }
            for sec_id in sec_refs {
                if let Some(sec) = self.sections.iter_mut().find(|s| s.id == *sec_id) {
                    push_unique(&mut sec.balancer_refs, bal_id.clone());
                }
            }
        }

        // 3. Import legacy `priority_level` blocks into ordered OutboundGroup + balancer levels (#459).
        let mut levels_by_group: Vec<(usize, i64, &LegacyUciBlock)> = blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| b.kind == "priority_level")
            .map(|(idx, b)| {
                let order = b
                    .opt("order")
                    .and_then(|v| v.trim().parse::<i64>().ok())
                    .unwrap_or(0);
                (idx, order, b)
            })
            .collect();
        levels_by_group.sort_by_key(|(idx, order, _)| (*order, *idx));

        for (_, _, b) in levels_by_group {
            let raw_group_id = b.opt("group").map(str::trim).unwrap_or("");
            if raw_group_id.is_empty() {
                continue;
            }
            let group_id = legacy_balancer_aliases
                .get(raw_group_id)
                .map(String::as_str)
                .unwrap_or(raw_group_id);
            let Some(bal_idx) = self.balancers.iter().position(|bal| bal.id == group_id) else {
                continue;
            };
            let mut linked_sec_ids: Vec<String> = Vec::new();
            for (bid, srefs) in balancer_section_links {
                if bid == group_id || bid == raw_group_id {
                    for sid in srefs {
                        push_unique(&mut linked_sec_ids, sid.clone());
                    }
                }
            }
            for sec in &self.sections {
                if sec.balancer_refs.iter().any(|bid| bid == group_id) {
                    push_unique(&mut linked_sec_ids, sec.id.clone());
                }
            }
            let mut linked_source_refs: Vec<String> = Vec::new();
            for sid in &linked_sec_ids {
                if let Some(sec) = self.sections.iter().find(|s| s.id == *sid) {
                    for sref in &sec.outbound_source_refs {
                        push_unique(&mut linked_source_refs, sref.clone());
                    }
                }
            }

            let lvl_enabled = b.opt("enabled").is_none_or(parse_uci_bool);
            let is_direct = b.opt("direct").is_some_and(parse_uci_bool);
            let lvl_name = b.opt("name").unwrap_or(&b.name).to_string();

            let mut include_countries = b.merge_lists("include_countries", "country");
            for c in b.list("include_country_flags") {
                push_unique(&mut include_countries, c);
            }
            let exclude_countries = b.merge_lists("exclude_countries", "exclude_country_flags");
            let mut include_servers = b.merge_raw_lists("include_outbounds", "server_name");
            for s in b.raw_list("include_servers") {
                push_unique(&mut include_servers, s);
            }
            let exclude_servers = b.merge_raw_lists("exclude_outbounds", "exclude_servers");
            let mut include_regex = b.raw_list("include_regex");
            for r in b.raw_list("regex") {
                push_unique(&mut include_regex, r);
            }
            let exclude_regex = b.raw_list("exclude_regex");
            let include_name_regex = b.opt("include_name_regex").unwrap_or("").to_string();
            let exclude_name_regex = b.opt("exclude_name_regex").unwrap_or("").to_string();
            let include_prefixes = b.list("include_prefixes");
            let exclude_prefixes = b.list("exclude_prefixes");
            let include_protocols = b.list("include_protocols");
            let exclude_protocols = b.list("exclude_protocols");
            let include_transports = b.list("include_transports");
            let exclude_transports = b.list("exclude_transports");
            let include_security_types =
                b.merge_lists("include_securities", "include_security_types");
            let exclude_security_types =
                b.merge_lists("exclude_securities", "exclude_security_types");
            let include_ports = b.list("include_ports");
            let exclude_ports = b.list("exclude_ports");
            let include_proxy_parameters = b
                .opt("include_proxy_parameters")
                .is_some_and(parse_uci_bool);
            let exclude_proxy_parameters = b
                .opt("exclude_proxy_parameters")
                .is_some_and(parse_uci_bool);
            let (detect_server_country, detect_server_country_mode) =
                parse_detect_server_country_uci(b.opt("detect_server_country"));

            let has_inc = !include_countries.is_empty()
                || !include_servers.is_empty()
                || !include_regex.is_empty()
                || !include_name_regex.is_empty()
                || !include_prefixes.is_empty()
                || !include_protocols.is_empty()
                || !include_transports.is_empty()
                || !include_security_types.is_empty()
                || !include_ports.is_empty();
            let has_exc = !exclude_countries.is_empty()
                || !exclude_servers.is_empty()
                || !exclude_regex.is_empty()
                || !exclude_name_regex.is_empty()
                || !exclude_prefixes.is_empty()
                || !exclude_protocols.is_empty()
                || !exclude_transports.is_empty()
                || !exclude_security_types.is_empty()
                || !exclude_ports.is_empty();
            let filter_mode = b
                .opt("filter_mode")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    if has_inc && has_exc {
                        "mixed".to_string()
                    } else if has_exc {
                        "exclude".to_string()
                    } else {
                        "include".to_string()
                    }
                });

            if !self.balancers[bal_idx]
                .priority_levels
                .iter()
                .any(|lvl| lvl.name == lvl_name)
            {
                self.balancers[bal_idx]
                    .priority_levels
                    .push(PriorityLevelConfig {
                        name: lvl_name.clone(),
                        direct: is_direct,
                        filter_mode: filter_mode.clone(),
                        include_countries: include_countries.clone(),
                        exclude_countries: exclude_countries.clone(),
                        include_servers: include_servers.clone(),
                        exclude_servers: exclude_servers.clone(),
                        include_regex: include_regex.join("\n"),
                        exclude_regex: exclude_regex.join("\n"),
                    });
            }

            if is_direct {
                if lvl_enabled {
                    push_unique(
                        &mut self.balancers[bal_idx].outbound_group_levels,
                        "direct".to_string(),
                    );
                }
                added += 1;
                continue;
            }

            let grp = OutboundGroup {
                id: b.name.clone(),
                enabled: lvl_enabled,
                name: lvl_name,
                source_refs: linked_source_refs,
                filter_mode,
                detect_server_country,
                detect_server_country_mode,
                include_proxy_parameters,
                exclude_proxy_parameters,
                include_prefixes,
                include_country_flags: include_countries,
                include_servers,
                include_regex,
                include_name_regex,
                include_protocols,
                include_transports,
                include_security_types,
                include_ports,
                exclude_prefixes,
                exclude_country_flags: exclude_countries,
                exclude_servers,
                exclude_regex,
                exclude_name_regex,
                exclude_protocols,
                exclude_transports,
                exclude_security_types,
                exclude_ports,
                ..Default::default()
            };
            if let Some(existing) = self.outbound_groups.iter_mut().find(|g| g.id == grp.id) {
                *existing = grp;
            } else {
                self.outbound_groups.push(grp);
            }
            if lvl_enabled {
                push_unique(
                    &mut self.balancers[bal_idx].outbound_group_levels,
                    b.name.clone(),
                );
                for sid in &linked_sec_ids {
                    if let Some(sec) = self.sections.iter_mut().find(|s| s.id == *sid) {
                        push_unique(&mut sec.outbound_group_refs, b.name.clone());
                    }
                }
            }
            added += 1;
        }
        added
    }

    /// Propagates MASQUE node renames across section/balancer/group references and persisted
    /// Dashboard selection (`active_selected_tag`) when `masque_configs` entries are renamed.
    pub fn reconcile_masque_node_renames(
        &mut self,
        prev_sources: &HashMap<String, OutboundSource>,
    ) {
        #[derive(Clone)]
        struct MasqueSnapshotEntry {
            raw_name: String,
            eff_tag: String,
            identity_key: String,
        }

        fn norm_key_b64(raw: &str) -> String {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return String::new();
            }
            if trimmed.contains("-----BEGIN") {
                trimmed
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty() && !l.starts_with("-----"))
                    .collect::<Vec<_>>()
                    .concat()
            } else {
                trimmed.split_whitespace().collect::<Vec<_>>().concat()
            }
        }

        fn extract_snapshot(src: &OutboundSource) -> Vec<MasqueSnapshotEntry> {
            let pfx = if src.prefix_nodes {
                src.node_prefix.trim()
            } else {
                ""
            };
            let mut out = Vec::new();
            for (idx, raw) in src.masque_configs.iter().enumerate() {
                let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(raw.trim()) else {
                    continue;
                };
                let fallback = if idx == 0 {
                    format!("masque-{}", src.id)
                } else {
                    format!("masque-{}-{idx}", src.id)
                };
                let raw_name = obj
                    .get("tag")
                    .or_else(|| obj.get("name"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&fallback)
                    .to_string();
                let eff_tag = if !pfx.is_empty() && !raw_name.starts_with(pfx) {
                    format!("{pfx} {raw_name}")
                } else {
                    raw_name.clone()
                };
                let ep = obj
                    .get("server")
                    .or_else(|| obj.get("endpoint_v4"))
                    .or_else(|| obj.get("endpoint_v6"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                let port = obj
                    .get("server_port")
                    .or_else(|| obj.get("port"))
                    .or_else(|| obj.get("endpoint_port"))
                    .and_then(|v| {
                        v.as_u64()
                            .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
                    })
                    .unwrap_or(443);
                let priv_k = obj
                    .get("private_key")
                    .and_then(Value::as_str)
                    .map(norm_key_b64)
                    .unwrap_or_default();
                let pub_k = obj
                    .get("public_key")
                    .or_else(|| obj.get("endpoint_pub_key"))
                    .and_then(Value::as_str)
                    .map(norm_key_b64)
                    .unwrap_or_default();
                let ip4 = obj
                    .get("ip")
                    .or_else(|| obj.get("ipv4"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let ip6 = obj
                    .get("ipv6")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let identity_key = format!("{ep}|{port}|{priv_k}|{pub_k}|{ip4}|{ip6}");
                out.push(MasqueSnapshotEntry {
                    raw_name,
                    eff_tag,
                    identity_key,
                });
            }
            out
        }

        let mut renames: HashMap<String, String> = HashMap::new();
        for new_src in &self.outbound_sources {
            if new_src.source_type != "masque" || new_src.masque_configs.is_empty() {
                continue;
            }
            let Some(prev_src) = prev_sources.get(&new_src.id) else {
                continue;
            };
            if prev_src.source_type != "masque" || prev_src.masque_configs.is_empty() {
                continue;
            }
            let old_entries = extract_snapshot(prev_src);
            let new_entries = extract_snapshot(new_src);
            if old_entries.is_empty() || new_entries.is_empty() {
                continue;
            }

            let old_eff_set: std::collections::HashSet<&str> =
                old_entries.iter().map(|e| e.eff_tag.as_str()).collect();
            let new_raw_set: std::collections::HashSet<&str> =
                new_entries.iter().map(|e| e.raw_name.as_str()).collect();
            let new_eff_set: std::collections::HashSet<&str> =
                new_entries.iter().map(|e| e.eff_tag.as_str()).collect();

            let mut old_by_id: HashMap<&str, Vec<&MasqueSnapshotEntry>> = HashMap::new();
            for e in &old_entries {
                old_by_id
                    .entry(e.identity_key.as_str())
                    .or_default()
                    .push(e);
            }
            let mut new_by_id: HashMap<&str, Vec<&MasqueSnapshotEntry>> = HashMap::new();
            for e in &new_entries {
                new_by_id
                    .entry(e.identity_key.as_str())
                    .or_default()
                    .push(e);
            }

            let mut record_pair = |o: &MasqueSnapshotEntry, n: &MasqueSnapshotEntry| {
                if o.eff_tag != n.eff_tag
                    && !new_eff_set.contains(o.eff_tag.as_str())
                    && new_eff_set.contains(n.eff_tag.as_str())
                {
                    renames.insert(o.eff_tag.clone(), n.eff_tag.clone());
                }
                if o.raw_name != n.raw_name
                    && !new_raw_set.contains(o.raw_name.as_str())
                    && new_raw_set.contains(n.raw_name.as_str())
                {
                    renames.insert(o.raw_name.clone(), n.raw_name.clone());
                }
            };

            for (id_key, olds) in &old_by_id {
                if olds.len() == 1
                    && let Some(news) = new_by_id.get(id_key)
                    && news.len() == 1
                {
                    record_pair(olds[0], news[0]);
                }
            }

            // Positional fallback when a single entry changed both name and endpoint/key simultaneously.
            if old_entries.len() == new_entries.len() {
                let changed_indices: Vec<usize> = old_entries
                    .iter()
                    .zip(new_entries.iter())
                    .enumerate()
                    .filter(|(_, (o, n))| {
                        o.eff_tag != n.eff_tag
                            && !new_eff_set.contains(o.eff_tag.as_str())
                            && !old_eff_set.contains(n.eff_tag.as_str())
                            && !new_by_id.contains_key(o.identity_key.as_str())
                            && !old_by_id.contains_key(n.identity_key.as_str())
                    })
                    .map(|(i, _)| i)
                    .collect();
                if changed_indices.len() == 1 {
                    let idx = changed_indices[0];
                    record_pair(&old_entries[idx], &new_entries[idx]);
                }
            }
        }

        if renames.is_empty() {
            return;
        }

        let rewrite_ref = |raw: &str| -> Option<String> {
            let trimmed = raw.trim();
            if let Some(inner) = trimmed.strip_prefix("srv:") {
                renames
                    .get(inner.trim())
                    .map(|mapped| format!("srv:{mapped}"))
            } else {
                renames.get(trimmed).cloned()
            }
        };
        let rewrite_vec = |list: &mut Vec<String>| -> bool {
            let mut changed = false;
            for item in list.iter_mut() {
                if let Some(next) = rewrite_ref(item) {
                    *item = next;
                    changed = true;
                }
            }
            changed
        };
        let rewrite_val_list = |val: &mut Value| -> bool {
            match val {
                Value::Array(arr) => {
                    let mut changed = false;
                    for item in arr.iter_mut() {
                        if let Some(s) = item.as_str()
                            && let Some(next) = rewrite_ref(s)
                        {
                            *item = Value::String(next);
                            changed = true;
                        }
                    }
                    changed
                }
                Value::String(s) => {
                    if let Some(next) = rewrite_ref(s) {
                        *s = next;
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            }
        };

        for sec in &mut self.sections {
            if !sec.active_selected_tag.trim().is_empty()
                && let Some(next) = rewrite_ref(&sec.active_selected_tag)
            {
                sec.active_selected_tag = next;
            }
            rewrite_vec(&mut sec.outbound_group_levels);
            rewrite_vec(&mut sec.dashboard_include_outbounds);
            rewrite_vec(&mut sec.dashboard_exclude_outbounds);
            for rule in &mut sec.server_domain_rules {
                if let Some((lhs, rhs)) = rule.split_once('=')
                    && let Some(mapped) = renames.get(lhs.trim())
                {
                    *rule = format!("{mapped}={rhs}");
                }
            }
            if !sec.balancer_settings.trim().is_empty()
                && let Ok(Value::Object(mut root)) =
                    serde_json::from_str::<Value>(sec.balancer_settings.trim())
            {
                let mut changed = false;
                for cfg in root.values_mut() {
                    if let Some(cfg_map) = cfg.as_object_mut() {
                        for key in [
                            "outbound_group_levels",
                            "include_outbounds",
                            "exclude_outbounds",
                            "include_servers",
                            "exclude_servers",
                        ] {
                            if let Some(v) = cfg_map.get_mut(key)
                                && rewrite_val_list(v)
                            {
                                changed = true;
                            }
                        }
                    }
                }
                if changed && let Ok(serialized) = serde_json::to_string(&Value::Object(root)) {
                    sec.balancer_settings = serialized;
                }
            }
        }

        for bal in &mut self.balancers {
            rewrite_vec(&mut bal.outbound_group_levels);
            rewrite_vec(&mut bal.include_servers);
            rewrite_vec(&mut bal.exclude_servers);
            rewrite_vec(&mut bal.balancer_pool);
            for lvl in &mut bal.priority_levels {
                rewrite_vec(&mut lvl.include_servers);
                rewrite_vec(&mut lvl.exclude_servers);
            }
        }

        for grp in &mut self.outbound_groups {
            rewrite_vec(&mut grp.include_servers);
            rewrite_vec(&mut grp.exclude_servers);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn struct_to_json_section<T: Serialize>(
    kind: &str,
    name: &str,
    idx: usize,
    item: &T,
    rename_keys: &[(&str, &str)],
    skip_keys: &[&str],
    extra_omit_existing: &[&str],
    existing_obj: Option<&serde_json::Map<String, Value>>,
    extra_fields: &[(&str, Value)],
) -> Value {
    let mut obj = serde_json::Map::new();
    obj.insert(".anonymous".to_string(), json!(false));
    obj.insert(".type".to_string(), json!(kind));
    obj.insert(".name".to_string(), json!(name));
    obj.insert(".index".to_string(), json!(idx));

    let mut owned_keys: std::collections::HashSet<String> = std::collections::HashSet::new();
    owned_keys.insert("id".to_string());
    for &k in skip_keys {
        owned_keys.insert(k.to_string());
    }
    for &k in extra_omit_existing {
        owned_keys.insert(k.to_string());
    }

    if let Ok(Value::Object(raw_map)) = serde_json::to_value(item) {
        for (k, v) in raw_map {
            owned_keys.insert(k.clone());
            if k == "id" || skip_keys.contains(&k.as_str()) {
                continue;
            }
            let out_key = rename_keys
                .iter()
                .find(|(from, _)| *from == k.as_str())
                .map(|(_, to)| *to)
                .unwrap_or(k.as_str());
            owned_keys.insert(out_key.to_string());

            match v {
                Value::Bool(b) => {
                    obj.insert(
                        out_key.to_string(),
                        Value::String(if b { "1" } else { "0" }.to_string()),
                    );
                }
                Value::Number(n) => {
                    let omit_zero = n.as_u64() == Some(0)
                        && matches!(
                            out_key,
                            "desync_repeats"
                                | "desync_ttl"
                                | "desync_fake_ttl"
                                | "desync_split_delay_ms"
                                | "desync_seqovl"
                                | "desync_wsize"
                                | "desync_udplen"
                                | "desync_udp_repeats"
                                | "desync_udp_fake_ttl"
                                | "server_port"
                                | "quota_mib"
                                | "daily_quota_minutes"
                                | "daily_time_limit"
                                | "daily_traffic_limit"
                                | "bandwidth_limit_mbps"
                                | "wg_mtu"
                                | "warp_mtu"
                                | "awg_itime"
                                | "early_abort_threshold"
                        );
                    if !omit_zero {
                        obj.insert(out_key.to_string(), Value::String(n.to_string()));
                    }
                }
                Value::String(s) => {
                    if !s.is_empty() {
                        obj.insert(out_key.to_string(), Value::String(s));
                    }
                }
                Value::Array(arr) => {
                    if !arr.is_empty() {
                        let all_scalar = arr.iter().all(|el| {
                            matches!(el, Value::String(_) | Value::Bool(_) | Value::Number(_))
                        });
                        if all_scalar {
                            let converted: Vec<Value> = arr
                                .into_iter()
                                .filter_map(|el| match el {
                                    Value::String(s) => Some(Value::String(s)),
                                    Value::Number(n) => Some(Value::String(n.to_string())),
                                    Value::Bool(b) => {
                                        Some(Value::String(if b { "1" } else { "0" }.to_string()))
                                    }
                                    _ => None,
                                })
                                .collect();
                            if !converted.is_empty() {
                                obj.insert(out_key.to_string(), Value::Array(converted));
                            }
                        } else {
                            obj.insert(out_key.to_string(), Value::Array(arr));
                        }
                    }
                }
                Value::Object(m) => {
                    if !m.is_empty() {
                        obj.insert(out_key.to_string(), Value::Object(m));
                    }
                }
                Value::Null => {}
            }
        }
    }

    for (ek, ev) in extra_fields {
        owned_keys.insert((*ek).to_string());
        if !matches!(ev, Value::Null) {
            obj.insert((*ek).to_string(), ev.clone());
        }
    }

    // Preserve frontend-only keys (e.g. `ui_prefs_json`) present in `existing_obj`.
    if let Some(ex) = existing_obj {
        for (ek, ev) in ex {
            if ek.starts_with('.') || owned_keys.contains(ek) {
                continue;
            }
            obj.insert(ek.clone(), ev.clone());
        }
    }

    Value::Object(obj)
}

/// Reverse-converts `RouterStoreData` (`tachyon.json`) back into a UCI-compatible
/// `config_sections.json` map (`Value::Object`), preserving frontend-only fields
/// (such as `ui_prefs_json`) and non-managed custom section types from `existing`.
#[cfg(any(
    not(feature = "server-inbounds"),
    not(feature = "parental"),
    not(feature = "tg-bot")
))]
fn json_passthrough_section(
    stype: &str,
    name: &str,
    idx: usize,
    raw: &Value,
    existing: Option<&serde_json::Map<String, Value>>,
) -> Value {
    let mut map = serde_json::Map::new();
    if let Some(ex) = existing {
        for (k, v) in ex {
            map.insert(k.clone(), v.clone());
        }
    }
    if let Some(obj) = raw.as_object() {
        for (k, v) in obj {
            map.insert(k.clone(), v.clone());
        }
    }
    map.insert(".type".to_string(), json!(stype));
    map.insert(".name".to_string(), json!(name));
    map.insert(".index".to_string(), json!(idx));
    map.insert(".anonymous".to_string(), json!(false));
    Value::Object(map)
}

pub fn sync_store_to_json_sections(store: &RouterStoreData, existing: Option<&Value>) -> Value {
    let existing_map = existing.and_then(Value::as_object);
    let mut out = serde_json::Map::new();
    let mut idx = 0usize;

    let existing_obj = |key: &str| -> Option<&serde_json::Map<String, Value>> {
        existing_map
            .and_then(|m| m.get(key))
            .and_then(Value::as_object)
    };

    let has_main_sec = store.sections.iter().any(|s| s.id == "Main");
    let mut settings_extra: Vec<(&str, Value)> = Vec::new();
    if !store.applied_migrations.is_empty() {
        settings_extra.push(("applied_migrations", json!(store.applied_migrations)));
    }
    let quic_mode = store.settings.disable_quic_mode.trim().to_ascii_lowercase();
    let eff_disable_quic = match quic_mode.as_str() {
        "tunneled" | "proxied" => "tunneled",
        "all" => "all",
        _ if store.settings.disable_quic => "all",
        _ => "off",
    };
    settings_extra.push(("disable_quic", json!(eff_disable_quic)));
    let eff_mode = |mode: &str, flag: bool| -> &'static str {
        if flag {
            "1"
        } else if mode.trim().eq_ignore_ascii_case("0") {
            "0"
        } else {
            "auto"
        }
    };
    settings_extra.push((
        "dns_intercept_all",
        json!(eff_mode(
            &store.settings.dns_intercept_all_mode,
            store.settings.dns_intercept_all,
        )),
    ));
    settings_extra.push((
        "webrtc_leak_protect",
        json!(eff_mode(
            &store.settings.webrtc_leak_protect_mode,
            store.settings.webrtc_leak_protect,
        )),
    ));
    let mut settings_skip: Vec<&str> = vec![
        "admin_pass_hash",
        "admin_pass_salt",
        "session_secret",
        "panel_auth_enabled",
        "panel_auth_mode",
        "dns_intercept_all_mode",
        "webrtc_leak_protect_mode",
        "disable_quic",
        "disable_quic_mode",
        "routing_profiles",
        "webrtc_stun_exceptions",
    ];
    if !store.settings.routing_profiles.is_empty()
        && let Ok(serialized) = serde_json::to_string(&store.settings.routing_profiles)
    {
        settings_extra.push(("routing_profiles_json", Value::String(serialized)));
    } else {
        settings_extra.push(("routing_profiles_json", Value::Null));
    }
    if !store.settings.webrtc_stun_exceptions.is_empty()
        && let Ok(serialized) = serde_json::to_string(&store.settings.webrtc_stun_exceptions)
    {
        settings_extra.push(("webrtc_stun_exceptions_json", Value::String(serialized)));
    } else {
        settings_extra.push(("webrtc_stun_exceptions_json", Value::Null));
    }
    if !has_main_sec {
        if store.settings.download_lists_via_proxy_section == "Main" {
            settings_skip.push("download_lists_via_proxy_section");
        }
        if store.settings.download_components_via_proxy_section == "Main" {
            settings_skip.push("download_components_via_proxy_section");
        }
        if store.settings.default_tunnel_section == "Main" {
            settings_skip.push("default_tunnel_section");
        }
    }
    out.insert(
        "settings".to_string(),
        struct_to_json_section(
            "settings",
            "settings",
            idx,
            &store.settings,
            &[
                ("dns_servers", "dns_server"),
                ("bootstrap_dns_servers", "bootstrap_dns_server"),
                ("dns_fallback_servers", "dns_fallback_server"),
                ("show_tab_server", "show_tab_servers"),
                ("show_tab_profile", "show_tab_profiles"),
                ("show_tab_schedule", "show_tab_parental"),
            ],
            &settings_skip,
            &[],
            existing_obj("settings"),
            &settings_extra,
        ),
    );
    idx += 1;

    #[cfg(feature = "tg-bot")]
    out.insert(
        "telegram".to_string(),
        struct_to_json_section(
            "telegram",
            "telegram",
            idx,
            &store.telegram,
            &[],
            &["managed_routers"],
            &[],
            existing_obj("telegram"),
            &[],
        ),
    );
    #[cfg(not(feature = "tg-bot"))]
    out.insert(
        "telegram".to_string(),
        json_passthrough_section(
            "telegram",
            "telegram",
            idx,
            &store.telegram,
            existing_obj("telegram"),
        ),
    );
    idx += 1;

    #[cfg(feature = "parental")]
    out.insert(
        "guest_mode".to_string(),
        struct_to_json_section(
            "guest_mode",
            "guest_mode",
            idx,
            &store.guest_mode,
            &[],
            &[],
            &[],
            existing_obj("guest_mode"),
            &[],
        ),
    );
    #[cfg(not(feature = "parental"))]
    out.insert(
        "guest_mode".to_string(),
        json_passthrough_section(
            "guest_mode",
            "guest_mode",
            idx,
            &store.guest_mode,
            existing_obj("guest_mode"),
        ),
    );
    idx += 1;

    for sec in &store.sections {
        if sec.id.trim().is_empty() {
            continue;
        }
        let ex_obj = existing_obj(&sec.id);
        let mut domain_extra =
            resolve_json_domain_field(ex_obj, sec.domains_raw.as_deref(), &sec.domains)
                .into_iter()
                .map(|val| ("domain", val))
                .collect::<Vec<_>>();
        if let Some(ip_val) =
            resolve_json_subnet_field(ex_obj, sec.user_subnets_raw.as_deref(), &sec.user_subnets)
        {
            domain_extra.push(("ip_cidr", ip_val));
        }
        if !sec.mode_overrides.is_empty()
            && let Ok(serialized) = serde_json::to_string(&sec.mode_overrides)
        {
            domain_extra.push(("mode_overrides_json", Value::String(serialized)));
        } else {
            domain_extra.push(("mode_overrides_json", Value::Null));
        }
        let is_desync_sec = matches!(
            sec.connection_type.as_str(),
            "desync" | "zapret" | "zapret2"
        ) || matches!(sec.action.as_str(), "desync" | "zapret" | "zapret2");
        let sec_skip: &[&str] = if is_desync_sec {
            &[
                "domains",
                "domains_raw",
                "user_subnets",
                "user_subnets_raw",
                "mode_overrides",
            ]
        } else {
            &[
                "domains",
                "domains_raw",
                "user_subnets",
                "user_subnets_raw",
                "mode_overrides",
                "nfqws2_opt",
                "nfqws_opt",
                "byedpi_cmd_opts",
            ]
        };
        let sec_omit: &[&str] = if is_desync_sec {
            &[
                "domain",
                "domains",
                "domains_raw",
                "user_subnets",
                "user_subnets_raw",
                "ip_cidr",
                "ip_cidr_text",
                "ip_cidrs",
                "subnets",
                "domain_suffix",
                "domain_suffix_text",
                "domain_text",
                "domain_keyword",
                "domain_regex",
                "user_domains_text",
            ]
        } else {
            &[
                "domain",
                "domains",
                "domains_raw",
                "user_subnets",
                "user_subnets_raw",
                "ip_cidr",
                "ip_cidr_text",
                "ip_cidrs",
                "subnets",
                "domain_suffix",
                "domain_suffix_text",
                "domain_text",
                "domain_keyword",
                "domain_regex",
                "user_domains_text",
                "nfqws2_opt",
                "nfqws_opt",
                "byedpi_cmd_opts",
            ]
        };
        out.insert(
            sec.id.clone(),
            struct_to_json_section(
                "section",
                &sec.id,
                idx,
                sec,
                &[
                    ("rule_set_urls", "rule_set"),
                    ("geoip_codes", "geoip_country"),
                    ("routed_dns_servers", "routed_dns_server"),
                    ("dns_servers", "dns_server"),
                    ("exclude_domains", "excluded_domains"),
                    ("fptn_access_token", "access_token"),
                    ("fptn_sni", "sni"),
                    ("fptn_bypass_method", "bypass_method"),
                    ("fptn_preferred_server", "preferred_server"),
                ],
                sec_skip,
                sec_omit,
                ex_obj,
                &domain_extra,
            ),
        );
        idx += 1;
    }

    for cond in &store.conditions {
        if cond.id.trim().is_empty() {
            continue;
        }
        let ex_obj = existing_obj(&cond.id);
        let mut cond_extra =
            resolve_json_domain_field(ex_obj, cond.domains_raw.as_deref(), &cond.domains)
                .into_iter()
                .map(|val| ("domain", val))
                .collect::<Vec<_>>();
        if let Some(ip_val) =
            resolve_json_subnet_field(ex_obj, cond.user_subnets_raw.as_deref(), &cond.user_subnets)
        {
            cond_extra.push(("ip_cidr", ip_val));
        }
        let ctype_lc = cond.condition_type.trim().to_ascii_lowercase();
        let composite_op = match ctype_lc.as_str() {
            "all" | "and" => Some("and"),
            "any" | "or" => Some("or"),
            "not" => Some("not"),
            "composite" => Some(
                ex_obj
                    .and_then(|o| o.get("operator"))
                    .and_then(Value::as_str)
                    .unwrap_or("and"),
            ),
            _ => None,
        };
        if let Some(op) = composite_op {
            cond_extra.push(("condition_type", json!("composite")));
            cond_extra.push(("operator", json!(op)));
        }
        if !cond.children.is_empty() {
            cond_extra.push(("members", json!(cond.children)));
        }
        out.insert(
            cond.id.clone(),
            struct_to_json_section(
                "condition",
                &cond.id,
                idx,
                cond,
                &[
                    ("remote_domain_lists", "rule_set"),
                    ("remote_subnet_lists", "domain_ip_lists"),
                    ("geoip_codes", "geoip_country"),
                    ("client_ips", "source_ip_cidr"),
                    ("exclude_client_ips", "excluded_ips"),
                    ("exclude_domains", "excluded_domains"),
                ],
                &["domains", "domains_raw", "user_subnets", "user_subnets_raw"],
                &[
                    "domain",
                    "domains",
                    "domains_raw",
                    "user_subnets",
                    "user_subnets_raw",
                    "ip_cidr",
                    "ip_cidr_text",
                    "ip_cidrs",
                    "subnets",
                    "domain_suffix",
                    "domain_suffix_text",
                    "domain_text",
                    "domain_keyword",
                    "domain_regex",
                    "user_domains_text",
                    "members",
                    "operator",
                ],
                ex_obj,
                &cond_extra,
            ),
        );
        idx += 1;
    }

    for src in &store.outbound_sources {
        if src.id.trim().is_empty() {
            continue;
        }
        let mut src_extra: Vec<(&str, Value)> = Vec::new();
        if src.source_type == "fptn" && src.sni.trim().is_empty() && !src.fptn_sni.trim().is_empty()
        {
            src_extra.push(("sni", json!(src.fptn_sni.trim())));
        }
        if !src.sni.trim().is_empty() {
            src_extra.push(("sni", json!(src.sni.trim())));
            src_extra.push(("tls_sni", json!(src.sni.trim())));
        } else if !src.tls_sni.trim().is_empty() {
            src_extra.push(("sni", json!(src.tls_sni.trim())));
            src_extra.push(("tls_sni", json!(src.tls_sni.trim())));
        }
        if matches!(
            src.source_type.trim().to_ascii_lowercase().as_str(),
            "custom_json" | "json"
        ) {
            src_extra.push(("source_type", json!("outbound_json")));
            if src.outbound_jsons.is_empty() && !src.custom_json.trim().is_empty() {
                src_extra.push(("outbound_jsons", json!([src.custom_json.trim()])));
            }
        }
        let is_awg_src = src.source_type.eq_ignore_ascii_case("awg")
            || src.source_type.eq_ignore_ascii_case("wireguard");
        let is_warp_src = src.source_type.eq_ignore_ascii_case("warp");
        if is_awg_src {
            let normalized = crate::config_gen::normalize_wg_local_addresses(
                std::slice::from_ref(&src.wg_local_address),
                "",
            );
            let addrs: Vec<Value> = normalized.into_iter().map(|s| json!(s)).collect();
            if !addrs.is_empty() {
                src_extra.push(("awg_local_address", Value::Array(addrs)));
            }
            if !src.wg_reserved.trim().is_empty() {
                src_extra.push(("awg_reserved", json!(src.wg_reserved.trim())));
            }
            if !src.wg_private_key.trim().is_empty() {
                src_extra.push(("awg_private_key", json!(src.wg_private_key.trim())));
            }
            if !src.wg_peer_public_key.trim().is_empty() {
                src_extra.push(("awg_peer_public_key", json!(src.wg_peer_public_key.trim())));
            }
            if !src.wg_preshared_key.trim().is_empty() {
                src_extra.push(("awg_preshared_key", json!(src.wg_preshared_key.trim())));
            }
            let (ep_host, ep_port) = split_wg_endpoint_host_port(&src.wg_endpoint);
            if !ep_host.is_empty() {
                src_extra.push(("awg_server_address", json!(ep_host)));
            }
            if let Some(port) = ep_port {
                src_extra.push(("awg_server_port", json!(port)));
            }
            if src.wg_mtu > 0 {
                src_extra.push(("awg_mtu", json!(src.wg_mtu.to_string())));
            }
        }
        if is_warp_src {
            let normalized = if !src.warp_local_address.trim().is_empty() {
                let mut cand = vec![src.warp_local_address.clone()];
                if !src.warp_local_address.contains(':') && !src.warp_ipv6.trim().is_empty() {
                    cand.push(src.warp_ipv6.clone());
                }
                crate::config_gen::normalize_wg_local_addresses(&cand, "")
            } else if !src.warp_ipv4.trim().is_empty() || !src.warp_ipv6.trim().is_empty() {
                crate::config_gen::normalize_wg_local_addresses(
                    &[src.warp_ipv4.clone(), src.warp_ipv6.clone()],
                    "",
                )
            } else {
                crate::config_gen::normalize_wg_local_addresses(
                    std::slice::from_ref(&src.wg_local_address),
                    "",
                )
            };
            if !normalized.is_empty() {
                src_extra.push((
                    "warp_local_address",
                    Value::Array(normalized.into_iter().map(|s| json!(s)).collect()),
                ));
            }
        }
        let is_desync_src = matches!(
            src.source_type.trim().to_ascii_lowercase().as_str(),
            "desync" | "zapret" | "zapret2"
        );
        let src_skip: &[&str] = if is_desync_src {
            &["cached_nodes", "warp_local_address"]
        } else {
            &[
                "cached_nodes",
                "warp_local_address",
                "nfqws2_opt",
                "nfqws_opt",
                "byedpi_cmd_opts",
            ]
        };
        let src_omit: &[&str] = if is_desync_src {
            &["url", "awg_local_address", "warp_local_address"]
        } else if is_awg_src {
            &[
                "url",
                "nfqws2_opt",
                "nfqws_opt",
                "byedpi_cmd_opts",
                "awg_local_address",
                "awg_reserved",
                "awg_private_key",
                "awg_peer_public_key",
                "awg_preshared_key",
                "awg_server_address",
                "awg_server_port",
                "awg_mtu",
                "warp_local_address",
            ]
        } else if is_warp_src {
            &[
                "url",
                "nfqws2_opt",
                "nfqws_opt",
                "byedpi_cmd_opts",
                "warp_local_address",
                "awg_local_address",
            ]
        } else {
            &[
                "url",
                "nfqws2_opt",
                "nfqws_opt",
                "byedpi_cmd_opts",
                "warp_auto_protocol",
                "warp_auto_count",
                "warp_auto_interval_mins",
                "warp_auto_replace_degraded",
                "warp_auto_scanner",
                "warp_auto_sni",
                "warp_auto_awg_jc",
                "warp_auto_awg_jmin",
                "warp_auto_awg_jmax",
                "warp_auto_awg_s1",
                "warp_auto_awg_s2",
                "warp_auto_awg_s3",
                "warp_auto_awg_s4",
                "warp_auto_awg_h1",
                "warp_auto_awg_h2",
                "warp_auto_awg_h3",
                "warp_auto_awg_h4",
                "warp_auto_awg_mtu",
                "warp_auto_awg_j1",
                "warp_auto_awg_j2",
                "warp_auto_awg_j3",
                "warp_auto_awg_i1",
                "warp_auto_awg_i2",
                "warp_auto_awg_i3",
                "warp_auto_awg_i4",
                "warp_auto_awg_i5",
                "warp_auto_custom_targets",
                "warp_auto_conservative",
                "warp_auto_pinned_slots",
                "warp_auto_include_colos",
                "warp_auto_exclude_colos",
                "warp_auto_include_colo_countries",
                "warp_auto_exclude_colo_countries",
                "warp_auto_include_exit_countries",
                "warp_auto_exclude_exit_countries",
                "warp_auto_min_data_kb",
                "warp_auto_check_youtube",
                "warp_auto_check_discord",
                "warp_auto_check_telegram",
                "warp_auto_check_custom_url",
                "warp_auto_services",
                "warp_auto_match_mode",
                "warp_auto_resource_tier",
                "awg_local_address",
                "warp_local_address",
            ]
        };
        out.insert(
            src.id.clone(),
            struct_to_json_section(
                "outbound_source",
                &src.id,
                idx,
                src,
                &[
                    ("fptn_access_token", "access_token"),
                    ("fptn_bypass_method", "bypass_method"),
                    ("fptn_preferred_server", "preferred_server"),
                    ("desync_ttl", "desync_fake_ttl"),
                    ("desync_quic_fake", "desync_udp_fake"),
                ],
                src_skip,
                src_omit,
                existing_obj(&src.id),
                &src_extra,
            ),
        );
        idx += 1;
    }

    let filter_rename_keys = [
        ("include_country_flags", "include_countries"),
        ("exclude_country_flags", "exclude_countries"),
        ("include_servers", "include_outbounds"),
        ("exclude_servers", "exclude_outbounds"),
        ("include_security_types", "include_securities"),
        ("exclude_security_types", "exclude_securities"),
    ];

    for bal in &store.balancers {
        if bal.id.trim().is_empty() {
            continue;
        }
        let mut bal_extra: Vec<(&str, Value)> = Vec::new();
        if bal.check_interval > 0 {
            let formatted = if bal.check_interval.is_multiple_of(60) {
                format!("{}m", bal.check_interval / 60)
            } else {
                format!("{}s", bal.check_interval)
            };
            bal_extra.push(("check_interval", json!(formatted)));
        }
        if bal.check_interval_jitter > 0 {
            bal_extra.push((
                "check_interval_jitter",
                json!(format!("{}%", bal.check_interval_jitter)),
            ));
        }
        let expected_status_uci = format_expected_status_by_url_uci(&bal.expected_status_by_url);
        if !expected_status_uci.is_empty() {
            bal_extra.push(("expected_status_by_url", json!(expected_status_uci)));
        }
        bal_extra.push((
            "detect_server_country",
            json!(format_detect_server_country_uci(
                bal.detect_server_country,
                &bal.detect_server_country_mode
            )),
        ));
        let is_priority_bal = bal.balancer_type.eq_ignore_ascii_case("priority");
        let bal_skip: &[&str] = if is_priority_bal {
            &[
                "check_interval",
                "check_interval_jitter",
                "detect_server_country",
                "detect_server_country_mode",
                "expected_status_by_url",
            ]
        } else {
            &[
                "check_interval",
                "check_interval_jitter",
                "detect_server_country",
                "detect_server_country_mode",
                "expected_status_by_url",
                "active_check_interval",
            ]
        };
        let bal_omit: &[&str] = if is_priority_bal {
            &["section"]
        } else {
            &["section", "active_check_interval"]
        };
        out.insert(
            bal.id.clone(),
            struct_to_json_section(
                "balancer",
                &bal.id,
                idx,
                bal,
                &filter_rename_keys,
                bal_skip,
                bal_omit,
                existing_obj(&bal.id),
                &bal_extra,
            ),
        );
        idx += 1;
    }

    for grp in &store.outbound_groups {
        if grp.id.trim().is_empty() {
            continue;
        }
        let grp_extra = [(
            "detect_server_country",
            json!(format_detect_server_country_uci(
                grp.detect_server_country,
                &grp.detect_server_country_mode
            )),
        )];
        out.insert(
            grp.id.clone(),
            struct_to_json_section(
                "outbound_group",
                &grp.id,
                idx,
                grp,
                &filter_rename_keys,
                &["detect_server_country", "detect_server_country_mode"],
                &[],
                existing_obj(&grp.id),
                &grp_extra,
            ),
        );
        idx += 1;
    }

    #[cfg(feature = "server-inbounds")]
    for srv in &store.servers {
        if srv.id.trim().is_empty() {
            continue;
        }
        let srv_skip: &[&str] = if srv.public_port == 0 {
            &["public_port", "clients"]
        } else {
            &["clients"]
        };
        let clients_json = serde_json::to_string(&srv.clients).unwrap_or_else(|_| "[]".to_string());
        let srv_extra: Vec<(&str, Value)> = if srv.clients_managed || !srv.clients.is_empty() {
            vec![
                ("clients_json", Value::String(clients_json)),
                (
                    "clients_managed",
                    Value::String(if srv.clients_managed { "1" } else { "0" }.to_string()),
                ),
            ]
        } else {
            Vec::new()
        };
        let srv_rename_keys: &[(&str, &str)] = &[
            ("password", "server_password"),
            ("method", "shadowsocks_method"),
            ("country", "server_country"),
            ("tailscale_use_exit_node", "tailscale_exit_node"),
        ];
        out.insert(
            srv.id.clone(),
            struct_to_json_section(
                "server",
                &srv.id,
                idx,
                srv,
                srv_rename_keys,
                srv_skip,
                &[],
                existing_obj(&srv.id),
                &srv_extra,
            ),
        );
        idx += 1;
    }
    #[cfg(not(feature = "server-inbounds"))]
    for srv in &store.servers {
        let id = srv.get("id").and_then(Value::as_str).unwrap_or("").trim();
        if id.is_empty() {
            continue;
        }
        out.insert(
            id.to_string(),
            json_passthrough_section("server", id, idx, srv, existing_obj(id)),
        );
        idx += 1;
    }

    #[cfg(feature = "parental")]
    for prof in &store.profiles {
        if prof.id.trim().is_empty() {
            continue;
        }
        out.insert(
            prof.id.clone(),
            struct_to_json_section(
                "profile",
                &prof.id,
                idx,
                prof,
                &[],
                &[],
                &[],
                existing_obj(&prof.id),
                &[],
            ),
        );
        idx += 1;
    }
    #[cfg(not(feature = "parental"))]
    for prof in &store.profiles {
        let id = prof.get("id").and_then(Value::as_str).unwrap_or("").trim();
        if id.is_empty() {
            continue;
        }
        out.insert(
            id.to_string(),
            json_passthrough_section("profile", id, idx, prof, existing_obj(id)),
        );
        idx += 1;
    }

    #[cfg(feature = "parental")]
    for sched in &store.schedules {
        if sched.id.trim().is_empty() {
            continue;
        }
        out.insert(
            sched.id.clone(),
            struct_to_json_section(
                "schedule",
                &sched.id,
                idx,
                sched,
                &[],
                &[],
                &[],
                existing_obj(&sched.id),
                &[],
            ),
        );
        idx += 1;
    }
    #[cfg(not(feature = "parental"))]
    for sched in &store.schedules {
        let id = sched.get("id").and_then(Value::as_str).unwrap_or("").trim();
        if id.is_empty() {
            continue;
        }
        out.insert(
            id.to_string(),
            json_passthrough_section("schedule", id, idx, sched, existing_obj(id)),
        );
        idx += 1;
    }

    if let Some(ex_map) = existing_map {
        for (k, v) in ex_map {
            if out.contains_key(k) {
                continue;
            }
            let Some(obj) = v.as_object() else {
                continue;
            };
            let stype = obj.get(".type").and_then(Value::as_str).unwrap_or("");
            let is_managed = matches!(
                stype,
                "settings"
                    | "telegram"
                    | "guest_mode"
                    | "section"
                    | "condition"
                    | "outbound_source"
                    | "balancer"
                    | "urltest"
                    | "priority_group"
                    | "priority_level"
                    | "outbound_group"
                    | "server"
                    | "profile"
                    | "schedule"
                    | "parental_schedule"
            );
            if !is_managed && !stype.is_empty() {
                let mut cloned = obj.clone();
                cloned.insert(".index".to_string(), json!(idx));
                out.insert(k.clone(), Value::Object(cloned));
                idx += 1;
            }
        }
    }

    Value::Object(out)
}

struct LegacyUciBlock {
    kind: String,
    name: String,
    options: HashMap<String, String>,
    lists: HashMap<String, Vec<String>>,
}

pub(crate) fn url_encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
}

pub fn parse_csqtt_hashes_tokens<'a, I>(items: I) -> Vec<String>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut out = Vec::new();
    for raw in items {
        for part in raw.split([',', '|', ';', '+', '\r', '\n', '\t', ' ']) {
            let mut item = part.trim();
            if item.is_empty() {
                continue;
            }
            if let Some(join_idx) = item.rfind("/call/join/") {
                let tail = &item[join_idx + "/call/join/".len()..];
                item = tail
                    .split(['?', '#', '/'])
                    .next()
                    .map(str::trim)
                    .unwrap_or("");
            }
            if !item.is_empty() && !out.iter().any(|existing: &String| existing == item) {
                out.push(item.to_string());
            }
        }
    }
    out
}

fn valid_lladdr_separator(t: &str) -> Option<char> {
    if t.len() != 17 {
        return None;
    }
    let sep = match t.as_bytes()[2] {
        b':' => ':',
        b'-' => '-',
        _ => return None,
    };
    let mut count = 0usize;
    for part in t.split(sep) {
        if part.len() != 2 || !part.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        count += 1;
    }
    (count == 6).then_some(sep)
}

pub fn normalize_lladdr(s: &str) -> Option<String> {
    let t = s.trim();
    let sep = valid_lladdr_separator(t)?;
    let mut lower = t.to_ascii_lowercase();
    if sep == '-' {
        lower = lower.replace('-', ":");
    }
    Some(lower)
}

pub(crate) fn collect_normalized_lladdrs<'a, I>(tokens: I) -> Vec<String>
where
    I: IntoIterator<Item = &'a String>,
{
    let mut addrs = Vec::new();
    for t in tokens {
        if let Some(m) = normalize_lladdr(t)
            && !addrs.contains(&m)
        {
            addrs.push(m);
        }
    }
    addrs
}

pub fn is_mac_address(s: &str) -> bool {
    valid_lladdr_separator(s.trim()).is_some()
}

fn strip_uci_inline_comment(line: &str) -> &str {
    let mut s = line.trim();
    if let Some(idx) = s.find('#') {
        s = s[..idx].trim();
    }
    if s.starts_with("//") {
        return "";
    }
    if let Some(idx) = s.find("//")
        && s[..idx].ends_with(char::is_whitespace)
    {
        s = s[..idx].trim();
    }
    s
}

fn norm_domain_compare_key(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    lower
        .strip_prefix("domain:")
        .or_else(|| lower.strip_prefix("domain_suffix:"))
        .unwrap_or(&lower)
        .trim()
        .to_string()
}

fn push_clean_tokens_from_str(raw: &str, out: &mut Vec<String>) {
    let push_uniq = |tok: &str, out: &mut Vec<String>| {
        let trimmed = tok.trim();
        if !trimmed.is_empty() && !out.iter().any(|existing: &String| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    };
    for line in raw.lines() {
        let cleaned = strip_uci_inline_comment(line);
        if cleaned.is_empty() {
            continue;
        }
        let lower = cleaned.to_ascii_lowercase();
        if lower.starts_with("regex:") || lower.starts_with("domain_regex:") {
            // Preserve commas/spaces inside regex quantifiers/groups (e.g. `{1,3}`, `(a|b)`),
            // while still splitting separate tokens delimited by `,` / whitespace at depth 0.
            let mut paren = 0usize;
            let mut brace = 0usize;
            let mut bracket = 0usize;
            let mut escaped = false;
            let mut start = 0usize;
            for (idx, ch) in cleaned.char_indices() {
                if escaped {
                    escaped = false;
                    continue;
                }
                if ch == '\\' {
                    escaped = true;
                    continue;
                }
                match ch {
                    '(' if bracket == 0 => paren += 1,
                    ')' if bracket == 0 => paren = paren.saturating_sub(1),
                    '{' if bracket == 0 => brace += 1,
                    '}' if bracket == 0 => brace = brace.saturating_sub(1),
                    '[' => bracket += 1,
                    ']' => bracket = bracket.saturating_sub(1),
                    ',' | ' ' | '\t' if paren == 0 && brace == 0 && bracket == 0 => {
                        push_uniq(&cleaned[start..idx], out);
                        start = idx + ch.len_utf8();
                    }
                    _ => {}
                }
            }
            push_uniq(&cleaned[start..], out);
            continue;
        }
        for part in cleaned.split([',', ' ', '\t']) {
            push_uniq(part, out);
        }
    }
}

fn clean_domain_tokens_from_json_value(val: &Value) -> Vec<String> {
    let mut out = Vec::new();
    match val {
        Value::String(s) => push_clean_tokens_from_str(s, &mut out),
        Value::Array(arr) => {
            for item in arr {
                if let Some(s) = item.as_str() {
                    push_clean_tokens_from_str(s, &mut out);
                }
            }
        }
        _ => {}
    }
    out
}

fn extract_explicit_domain_tokens_with<F>(mut fetch_tokens: F) -> Vec<String>
where
    F: FnMut(&str) -> Vec<String>,
{
    let mut out = Vec::new();
    let mut push_unique = |tok: String| {
        if !tok.is_empty() && !out.iter().any(|existing: &String| existing == &tok) {
            out.push(tok);
        }
    };
    for key in [
        "domain",
        "domains",
        "domain_suffix",
        "domain_suffix_text",
        "domain_text",
    ] {
        for tok in fetch_tokens(key) {
            push_unique(tok);
        }
    }
    for tok in fetch_tokens("domain_keyword") {
        let low = tok.to_ascii_lowercase();
        let formatted = if low.starts_with("keyword:") || low.starts_with("domain_keyword:") {
            tok
        } else {
            format!("keyword:{tok}")
        };
        push_unique(formatted);
    }
    for tok in fetch_tokens("domain_regex") {
        let low = tok.to_ascii_lowercase();
        let formatted = if low.starts_with("regex:") || low.starts_with("domain_regex:") {
            tok
        } else {
            format!("regex:{tok}")
        };
        push_unique(formatted);
    }
    out
}

fn extract_explicit_domain_tokens_from_json_obj(
    obj: &serde_json::Map<String, Value>,
) -> Vec<String> {
    extract_explicit_domain_tokens_with(|key| {
        obj.get(key)
            .map(clean_domain_tokens_from_json_value)
            .unwrap_or_default()
    })
}

fn raw_lines_have_comments(raw: &str) -> bool {
    raw.lines().any(|line| {
        let t = line.trim();
        t.contains('#') || t.contains("//")
    })
}

fn resolve_json_domain_field(
    existing_obj: Option<&serde_json::Map<String, Value>>,
    stored_raw: Option<&str>,
    domains: &[String],
) -> Option<Value> {
    if domains.is_empty() {
        return None;
    }
    if let Some(ex_val) = existing_obj.and_then(|o| o.get("domain"))
        && clean_domain_tokens_from_json_value(ex_val) == domains
    {
        return Some(ex_val.clone());
    }
    if let Some(raw) = stored_raw {
        let mut parsed = Vec::new();
        push_clean_tokens_from_str(raw, &mut parsed);
        if parsed == domains {
            return Some(Value::String(raw.to_string()));
        }
    }
    Some(Value::String(domains.join("\n")))
}

fn resolve_json_subnet_field(
    existing_obj: Option<&serde_json::Map<String, Value>>,
    stored_raw: Option<&str>,
    subnets: &[String],
) -> Option<Value> {
    if subnets.is_empty() {
        return None;
    }
    if let Some(ex_val) =
        existing_obj.and_then(|o| o.get("ip_cidr").or_else(|| o.get("user_subnets")))
        && clean_domain_tokens_from_json_value(ex_val) == subnets
        && matches!(ex_val, Value::String(s) if raw_lines_have_comments(s))
    {
        return Some(ex_val.clone());
    }
    if let Some(raw) = stored_raw {
        let mut parsed = Vec::new();
        push_clean_tokens_from_str(raw, &mut parsed);
        if parsed == subnets {
            return Some(Value::String(raw.to_string()));
        }
    }
    Some(Value::String(subnets.join("\n")))
}

fn source_type_server_key(stype: &str) -> Option<&'static str> {
    match stype {
        "anytls" => Some("anytls_server"),
        "naive" => Some("naive_server"),
        "mieru" => Some("mieru_server"),
        "trusttunnel" => Some("trusttunnel_server"),
        "tewfai" => Some("tewfai_server"),
        "masque" => Some("masque_server"),
        "openconnect" => Some("openconnect_server"),
        "shadowtls" => Some("shadowtls_server"),
        "snell" => Some("snell_server"),
        "openvpn" => Some("openvpn_server"),
        "mtproto" => Some("mtproto_server"),
        _ => None,
    }
}

fn source_type_port_keys(stype: &str) -> &'static [&'static str] {
    match stype {
        "anytls" => &["anytls_server_port", "anytls_port"],
        "naive" => &["naive_server_port", "naive_port"],
        "mieru" => &["mieru_server_port", "mieru_port"],
        "trusttunnel" => &["trusttunnel_server_port", "trusttunnel_port"],
        "tewfai" => &["tewfai_server_port", "tewfai_port"],
        "masque" => &["masque_server_port", "masque_port"],
        "openconnect" => &["openconnect_server_port", "openconnect_port"],
        "shadowtls" => &["shadowtls_server_port", "shadowtls_port"],
        "snell" => &["snell_server_port", "snell_port"],
        "openvpn" => &["openvpn_server_port", "openvpn_port"],
        "mtproto" => &["mtproto_port"],
        _ => &[],
    }
}

fn extract_uci_source_port_specs(
    b: &LegacyUciBlock,
    stype: &str,
    from_section: bool,
    allow_generic: bool,
) -> (u16, Vec<String>) {
    let mut ports: Vec<String> = Vec::new();
    let list_keys: &[&str] = if !from_section || stype == "mieru" {
        if allow_generic || !from_section {
            &["server_ports", "mieru_server_ports", "mieru_port_bindings"]
        } else {
            &["mieru_server_ports", "mieru_port_bindings"]
        }
    } else if allow_generic {
        &["server_ports"]
    } else {
        &[]
    };
    for key in list_keys {
        for item in b.list(key) {
            let norm = item.trim().replace(':', "-");
            if !norm.is_empty() && !ports.contains(&norm) {
                ports.push(norm);
            }
        }
    }
    let mut scalar_keys: Vec<&'static str> = Vec::new();
    if !from_section || allow_generic {
        scalar_keys.extend_from_slice(&["server_port", "port"]);
    }
    if from_section {
        scalar_keys.extend_from_slice(source_type_port_keys(stype));
    } else {
        scalar_keys.extend_from_slice(&[
            "anytls_server_port",
            "anytls_port",
            "naive_server_port",
            "naive_port",
            "mieru_server_port",
            "mieru_port",
            "trusttunnel_server_port",
            "trusttunnel_port",
            "tewfai_server_port",
            "tewfai_port",
            "masque_server_port",
            "masque_port",
            "openconnect_server_port",
            "openconnect_port",
            "shadowtls_server_port",
            "shadowtls_port",
            "snell_server_port",
            "snell_port",
            "openvpn_server_port",
            "openvpn_port",
            "mtproto_port",
        ]);
    }
    let mut single_port: u16 = 0;
    for key in scalar_keys {
        if let Some(raw) = b.opt(key) {
            let t = raw.trim();
            if t.is_empty() {
                continue;
            }
            if let Ok(p) = t.parse::<u16>()
                && p > 0
            {
                if single_port == 0 {
                    single_port = p;
                }
            } else if stype == "mieru" {
                for tok in t.split(|c: char| c == ',' || c.is_whitespace()) {
                    let norm = tok.trim().replace(':', "-");
                    if !norm.is_empty() && !ports.contains(&norm) {
                        ports.push(norm);
                    }
                }
            }
        }
    }
    (single_port, ports)
}

fn split_wg_endpoint_host_port(endpoint: &str) -> (String, Option<String>) {
    let trimmed = endpoint.trim();
    if trimmed.is_empty() {
        return (String::new(), None);
    }
    if let Some(after_open) = trimmed.strip_prefix('[')
        && let Some((host, tail)) = after_open.split_once(']')
    {
        let port = tail
            .strip_prefix(':')
            .map(str::trim)
            .filter(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
            .map(str::to_string);
        return (host.trim().to_string(), port);
    }
    if trimmed.matches(':').count() == 1
        && let Some((host, port)) = trimmed.rsplit_once(':')
    {
        let h = host.trim();
        let p = port.trim();
        if !h.is_empty() && !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) {
            return (h.to_string(), Some(p.to_string()));
        }
    }
    (trimmed.to_string(), None)
}

fn extract_uci_wg_endpoint(b: &LegacyUciBlock, prefer_awg: bool) -> String {
    if prefer_awg && b.options.contains_key("awg_endpoint") {
        return b
            .opt("awg_endpoint")
            .map(str::trim)
            .unwrap_or("")
            .to_string();
    }
    if prefer_awg
        && (b.options.contains_key("awg_server_address")
            || b.options.contains_key("awg_server_port"))
    {
        let host = b.opt("awg_server_address").map(str::trim).unwrap_or("");
        if host.is_empty() {
            return String::new();
        }
        let port = b.opt_nonzero_u16(&["awg_server_port", "wg_server_port", "server_port", "port"]);
        return if port > 0 {
            if host.contains(':') && !host.starts_with('[') {
                format!("[{host}]:{port}")
            } else {
                format!("{host}:{port}")
            }
        } else {
            host.to_string()
        };
    }
    if let Some(ep) = b.opt_any(if prefer_awg {
        &["awg_endpoint", "wg_endpoint"]
    } else {
        &["wg_endpoint", "awg_endpoint"]
    }) {
        return ep.to_string();
    }
    let Some(host) = b.opt_any(if prefer_awg {
        &["awg_server_address", "wg_server", "wg_server_address"]
    } else {
        &["wg_server", "wg_server_address", "awg_server_address"]
    }) else {
        return String::new();
    };
    let port = b.opt_nonzero_u16(if prefer_awg {
        &["awg_server_port", "wg_server_port", "server_port", "port"]
    } else {
        &["wg_server_port", "awg_server_port", "server_port", "port"]
    });
    if port > 0 {
        if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]:{port}")
        } else {
            format!("{host}:{port}")
        }
    } else {
        host.to_string()
    }
}

fn fill_outbound_source_from_uci_block(
    src: &mut OutboundSource,
    b: &LegacyUciBlock,
    from_section: bool,
    allow_generic: bool,
) {
    let st = src.source_type.as_str();
    if src.server.trim().is_empty() {
        let mut keys: Vec<&'static str> = Vec::new();
        if !from_section || allow_generic {
            keys.extend_from_slice(&["server", "server_address"]);
        }
        if let Some(k) = source_type_server_key(st) {
            keys.push(k);
        }
        if !from_section {
            keys.extend_from_slice(&[
                "anytls_server",
                "naive_server",
                "mieru_server",
                "trusttunnel_server",
                "tewfai_server",
                "masque_server",
                "openconnect_server",
                "shadowtls_server",
                "snell_server",
                "openvpn_server",
                "mtproto_server",
            ]);
        }
        if let Some(v) = b.opt_any(&keys) {
            src.server = v.to_string();
        }
    }
    if src.server_port == 0 && src.server_ports.is_empty() {
        let (p, ps) = extract_uci_source_port_specs(b, st, from_section, allow_generic);
        src.server_port = p;
        src.server_ports = ps;
    } else if src.server_ports.is_empty() {
        let (_, ps) = extract_uci_source_port_specs(b, st, from_section, allow_generic);
        src.server_ports = ps;
    }
    if src.username.is_empty() && st != "tewfai" {
        let mut keys: Vec<&'static str> = Vec::new();
        if !from_section || allow_generic {
            keys.extend_from_slice(&["username", "user"]);
        }
        match st {
            "naive" => keys.push("naive_username"),
            "mieru" => keys.push("mieru_username"),
            "trusttunnel" => keys.push("trusttunnel_username"),
            "openconnect" => keys.extend_from_slice(&["openconnect_username", "openconnect_user"]),
            "openvpn" => keys.extend_from_slice(&["openvpn_username", "openvpn_user"]),
            _ if !from_section => keys.extend_from_slice(&[
                "naive_username",
                "mieru_username",
                "trusttunnel_username",
                "openconnect_username",
                "openconnect_user",
                "openvpn_username",
                "openvpn_user",
            ]),
            _ => {}
        }
        if let Some(v) = b.opt_any(&keys) {
            src.username = v.to_string();
        }
    }
    if src.password.is_empty() {
        let mut keys: Vec<&'static str> = Vec::new();
        if !from_section || allow_generic {
            keys.push("password");
        }
        match st {
            "anytls" => keys.push("anytls_password"),
            "naive" => keys.push("naive_password"),
            "mieru" => keys.push("mieru_password"),
            "trusttunnel" => keys.push("trusttunnel_password"),
            "tewfai" => keys.push("tewfai_password"),
            "openconnect" => keys.push("openconnect_password"),
            "openvpn" => keys.push("openvpn_password"),
            "shadowtls" => keys.push("shadowtls_password"),
            "masque" => keys.push("masque_access_token"),
            _ if !from_section => keys.extend_from_slice(&[
                "anytls_password",
                "naive_password",
                "mieru_password",
                "trusttunnel_password",
                "tewfai_password",
                "openconnect_password",
                "openvpn_password",
                "shadowtls_password",
                "masque_access_token",
            ]),
            _ => {}
        }
        if let Some(v) = b.opt_any(&keys) {
            src.password = v.to_string();
        }
    }
    if src.psk.is_empty() {
        let mut keys: Vec<&'static str> = Vec::new();
        if !from_section || allow_generic {
            keys.push("psk");
        }
        if !from_section || st == "snell" {
            keys.push("snell_psk");
        }
        if let Some(v) = b.opt_any(&keys) {
            src.psk = v.to_string();
        }
    }
    if src.uuid.is_empty() {
        let mut keys: Vec<&'static str> = Vec::new();
        if !from_section || allow_generic {
            keys.push("uuid");
        }
        if !from_section || st == "tewfai" {
            keys.push("tewfai_uuid");
        }
        if st == "tewfai" {
            // Legacy 1.x connection wizard saved TewFai UUID under `tewfai_username` / `username`.
            keys.push("tewfai_username");
            if !from_section || allow_generic {
                keys.extend_from_slice(&["username", "user"]);
            }
        }
        if let Some(v) = b.opt_any(&keys) {
            src.uuid = v.to_string();
        }
    }
    if st == "tewfai" && !src.username.is_empty() {
        if src.uuid.is_empty() {
            src.uuid = std::mem::take(&mut src.username);
        } else {
            src.username.clear();
        }
    }
    if !src.sni.trim().is_empty() {
        src.tls_sni = src.sni.trim().to_string();
    } else if src.tls_sni.is_empty() {
        let mut keys: Vec<&'static str> = Vec::new();
        if !from_section || allow_generic {
            keys.extend_from_slice(&["sni", "tls_sni", "tls_server_name"]);
        }
        match st {
            "anytls" => keys.push("anytls_sni"),
            "naive" => keys.push("naive_sni"),
            "trusttunnel" => keys.push("trusttunnel_sni"),
            "tewfai" => keys.push("tewfai_sni"),
            "masque" => keys.push("masque_sni"),
            "openconnect" => keys.push("openconnect_sni"),
            "shadowtls" => keys.push("shadowtls_sni"),
            _ if !from_section => keys.extend_from_slice(&[
                "anytls_sni",
                "naive_sni",
                "trusttunnel_sni",
                "tewfai_sni",
                "masque_sni",
                "openconnect_sni",
                "shadowtls_sni",
            ]),
            _ => {}
        }
        if let Some(v) = b.opt_any(&keys) {
            src.tls_sni = v.to_string();
            if src.sni.is_empty() {
                src.sni = v.to_string();
            }
        }
    } else if src.sni.is_empty() {
        src.sni = src.tls_sni.trim().to_string();
    }
    if !src.tls_insecure {
        let mut keys: Vec<&'static str> = Vec::new();
        if !from_section || allow_generic {
            keys.push("tls_insecure");
        }
        match st {
            "anytls" => keys.push("anytls_insecure"),
            "trusttunnel" => keys.push("trusttunnel_insecure"),
            "tewfai" => keys.push("tewfai_insecure"),
            "masque" => keys.push("masque_insecure"),
            "openconnect" => keys.push("openconnect_insecure"),
            "shadowtls" => keys.push("shadowtls_insecure"),
            _ if !from_section => keys.extend_from_slice(&[
                "anytls_insecure",
                "trusttunnel_insecure",
                "tewfai_insecure",
                "masque_insecure",
                "openconnect_insecure",
                "shadowtls_insecure",
            ]),
            _ => {}
        }
        if b.bool_any(&keys) {
            src.tls_insecure = true;
        }
    }
    if !from_section || matches!(st, "wireguard" | "awg" | "warp") {
        let prefer_awg = st == "awg";
        if src.wg_endpoint.trim().is_empty() {
            let ep = extract_uci_wg_endpoint(b, prefer_awg);
            if !ep.is_empty() {
                src.wg_endpoint = ep;
            }
        }
        if src.wg_private_key.is_empty() {
            if prefer_awg && b.options.contains_key("awg_private_key") {
                src.wg_private_key = b
                    .opt("awg_private_key")
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string();
            } else if let Some(v) = b.opt_any(if prefer_awg {
                &["awg_private_key", "wg_private_key", "private_key"]
            } else {
                &["wg_private_key", "awg_private_key", "private_key"]
            }) {
                src.wg_private_key = v.to_string();
            }
        }
        if src.wg_peer_public_key.is_empty() {
            if prefer_awg && b.options.contains_key("awg_peer_public_key") {
                src.wg_peer_public_key = b
                    .opt("awg_peer_public_key")
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string();
            } else if let Some(v) = b.opt_any(if prefer_awg {
                &[
                    "awg_peer_public_key",
                    "awg_public_key",
                    "wg_peer_public_key",
                    "peer_public_key",
                ]
            } else {
                &[
                    "wg_peer_public_key",
                    "awg_peer_public_key",
                    "awg_public_key",
                    "peer_public_key",
                ]
            }) {
                src.wg_peer_public_key = v.to_string();
            }
        }
        if src.wg_preshared_key.is_empty() {
            if prefer_awg && b.options.contains_key("awg_preshared_key") {
                src.wg_preshared_key = b
                    .opt("awg_preshared_key")
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string();
            } else if let Some(v) = b.opt_any(if prefer_awg {
                &["awg_preshared_key", "wg_preshared_key", "preshared_key"]
            } else {
                &["wg_preshared_key", "awg_preshared_key", "preshared_key"]
            }) {
                src.wg_preshared_key = v.to_string();
            }
        }
        if src.wg_local_address.is_empty() {
            let raw_addrs = if st == "awg"
                && (b.lists.contains_key("awg_local_address")
                    || b.options.contains_key("awg_local_address"))
            {
                b.csv_list("awg_local_address")
            } else {
                let keys: &[&str] = if st == "awg" {
                    &[
                        "awg_local_address",
                        "wg_local_address",
                        "awg_address",
                        "local_address",
                    ]
                } else if st == "warp" {
                    &[
                        "warp_local_address",
                        "wg_local_address",
                        "awg_local_address",
                        "awg_address",
                        "local_address",
                    ]
                } else {
                    &[
                        "wg_local_address",
                        "awg_local_address",
                        "awg_address",
                        "local_address",
                    ]
                };
                b.csv_list_any(keys)
            };
            if !raw_addrs.is_empty() {
                src.wg_local_address =
                    crate::config_gen::normalize_wg_local_addresses(&raw_addrs, "").join(", ");
            }
        }
        if src.wg_reserved.is_empty() {
            if st == "awg"
                && (b.lists.contains_key("awg_reserved") || b.options.contains_key("awg_reserved"))
            {
                src.wg_reserved = b.csv_list("awg_reserved").join(", ");
            } else {
                let keys: &[&str] = if st == "awg" {
                    &["awg_reserved", "wg_reserved", "reserved"]
                } else {
                    &["wg_reserved", "awg_reserved", "reserved"]
                };
                if let Some(v) = b.csv_any(keys) {
                    src.wg_reserved = v;
                }
            }
        }
        if src.wg_mtu == 0 {
            if prefer_awg && b.options.contains_key("awg_mtu") {
                src.wg_mtu = b
                    .opt("awg_mtu")
                    .and_then(|v| v.trim().parse::<u16>().ok())
                    .unwrap_or(0);
            } else {
                src.wg_mtu = b.opt_nonzero_u16(if prefer_awg {
                    &["awg_mtu", "wg_mtu", "mtu"]
                } else {
                    &["wg_mtu", "awg_mtu", "mtu"]
                });
            }
        }
        if src.awg_version.is_empty()
            && let Some(v) = b.opt_any(&["awg_version"])
        {
            src.awg_version = v.to_string();
        }
        if src.awg_keepalive.is_empty()
            && let Some(v) = b.opt_any(&[
                "awg_keepalive",
                "keepalive",
                "persistent_keepalive",
                "persistent_keepalive_interval",
            ])
        {
            src.awg_keepalive = v.to_string();
        }
        if src.awg_jc == 0 {
            src.awg_jc = b.opt_u16(&["awg_jc", "jc"]);
        }
        if src.awg_jmin == 0 {
            src.awg_jmin = b.opt_u16(&["awg_jmin", "jmin"]);
        }
        if src.awg_jmax == 0 {
            src.awg_jmax = b.opt_u16(&["awg_jmax", "jmax"]);
        }
        if src.awg_s1 == 0 {
            src.awg_s1 = b.opt_u16(&["awg_s1", "s1"]);
        }
        if src.awg_s2 == 0 {
            src.awg_s2 = b.opt_u16(&["awg_s2", "s2"]);
        }
        if src.awg_s3 == 0 {
            src.awg_s3 = b.opt_u16(&["awg_s3", "s3"]);
        }
        if src.awg_s4 == 0 {
            src.awg_s4 = b.opt_u16(&["awg_s4", "s4"]);
        }
        if src.awg_h1.is_empty()
            && let Some(v) = b.opt_any(&["awg_h1", "h1"])
        {
            src.awg_h1 = v.to_string();
        }
        if src.awg_h2.is_empty()
            && let Some(v) = b.opt_any(&["awg_h2", "h2"])
        {
            src.awg_h2 = v.to_string();
        }
        if src.awg_h3.is_empty()
            && let Some(v) = b.opt_any(&["awg_h3", "h3"])
        {
            src.awg_h3 = v.to_string();
        }
        if src.awg_h4.is_empty()
            && let Some(v) = b.opt_any(&["awg_h4", "h4"])
        {
            src.awg_h4 = v.to_string();
        }
        if src.awg_i1.is_empty()
            && let Some(v) = b.opt_any(&["awg_i1", "i1"])
        {
            src.awg_i1 = v.to_string();
        }
        if src.awg_i2.is_empty()
            && let Some(v) = b.opt_any(&["awg_i2", "i2"])
        {
            src.awg_i2 = v.to_string();
        }
        if src.awg_i3.is_empty()
            && let Some(v) = b.opt_any(&["awg_i3", "i3"])
        {
            src.awg_i3 = v.to_string();
        }
        if src.awg_i4.is_empty()
            && let Some(v) = b.opt_any(&["awg_i4", "i4"])
        {
            src.awg_i4 = v.to_string();
        }
        if src.awg_i5.is_empty()
            && let Some(v) = b.opt_any(&["awg_i5", "i5"])
        {
            src.awg_i5 = v.to_string();
        }
        if src.awg_j1.is_empty()
            && let Some(v) = b.opt_any(&["awg_j1", "j1"])
        {
            src.awg_j1 = v.to_string();
        }
        if src.awg_j2.is_empty()
            && let Some(v) = b.opt_any(&["awg_j2", "j2"])
        {
            src.awg_j2 = v.to_string();
        }
        if src.awg_j3.is_empty()
            && let Some(v) = b.opt_any(&["awg_j3", "j3"])
        {
            src.awg_j3 = v.to_string();
        }
        if src.awg_itime == 0
            && let Some(v) = b.opt_any(&["awg_itime", "itime"])
            && let Ok(n) = v.trim().parse::<u32>()
        {
            src.awg_itime = n;
        }
        if src.awg_header_protection_key.is_empty()
            && let Some(v) = b.opt_any(&["awg_header_protection_key", "header_protection_key"])
        {
            src.awg_header_protection_key = v.to_string();
        }
        if src.awg_content_padding_addition.is_empty()
            && let Some(v) =
                b.opt_any(&["awg_content_padding_addition", "content_padding_addition"])
        {
            src.awg_content_padding_addition = v.to_string();
        }
        if !src.awg_random_trailers && b.bool_any(&["awg_random_trailers", "random_trailers"]) {
            src.awg_random_trailers = true;
        }
        if !src.awg_disable_cookies && b.bool_any(&["awg_disable_cookies", "disable_cookies"]) {
            src.awg_disable_cookies = true;
        }
        if src.awg_rekey_after_time.is_empty()
            && let Some(v) = b.opt_any(&["awg_rekey_after_time", "rekey_after_time"])
        {
            src.awg_rekey_after_time = v.to_string();
        }
        if src.awg_rekey_timeout.is_empty()
            && let Some(v) = b.opt_any(&["awg_rekey_timeout", "rekey_timeout"])
        {
            src.awg_rekey_timeout = v.to_string();
        }
        if src.awg_reject_after_time.is_empty()
            && let Some(v) = b.opt_any(&["awg_reject_after_time", "reject_after_time"])
        {
            src.awg_reject_after_time = v.to_string();
        }
        if src.awg_keepalive_timeout.is_empty()
            && let Some(v) = b.opt_any(&["awg_keepalive_timeout", "keepalive_timeout"])
        {
            src.awg_keepalive_timeout = v.to_string();
        }
        if src.awg_max_handshake_attempts.is_empty()
            && let Some(v) = b.opt_any(&["awg_max_handshake_attempts", "max_handshake_attempts"])
        {
            src.awg_max_handshake_attempts = v.to_string();
        }
    }
    if matches!(st, "warp" | "masque") {
        if src.warp_private_key.is_empty()
            && let Some(v) = b.opt_any(&["warp_private_key", "awg_private_key"])
        {
            src.warp_private_key = v.to_string();
        }
        if src.warp_server.is_empty()
            && let Some(v) = b.opt_any(&["warp_server", "warp_endpoint_host"])
        {
            src.warp_server = v.to_string();
        }
        if src.warp_server_port == 0 {
            src.warp_server_port = b.opt_u16(&["warp_server_port"]);
        }
    }
    if st == "warp" {
        if b.lists.contains_key("warp_local_address")
            || b.options.contains_key("warp_local_address")
        {
            let mut addrs = b.csv_list("warp_local_address");
            if !b.lists.contains_key("warp_local_address")
                && !b.options.contains_key("warp_ipv4")
                && !addrs.is_empty()
                && !src.warp_ipv6.trim().is_empty()
                && !addrs.iter().any(|a| a.contains(':'))
            {
                addrs.push(src.warp_ipv6.clone());
            }
            let normalized = crate::config_gen::normalize_wg_local_addresses(&addrs, "");
            src.warp_local_address = normalized.join(", ");
            src.warp_ipv4 = normalized
                .iter()
                .filter(|a| !a.contains(':'))
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            src.warp_ipv6 = normalized
                .iter()
                .filter(|a| a.contains(':'))
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            src.wg_local_address = src.warp_local_address.clone();
        } else if src.warp_ipv4.trim().is_empty()
            && src.warp_ipv6.trim().is_empty()
            && !src.wg_local_address.trim().is_empty()
        {
            let normalized = crate::config_gen::normalize_wg_local_addresses(
                std::slice::from_ref(&src.wg_local_address),
                "",
            );
            src.warp_local_address = normalized.join(", ");
            src.warp_ipv4 = normalized
                .iter()
                .filter(|a| !a.contains(':'))
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            src.warp_ipv6 = normalized
                .iter()
                .filter(|a| a.contains(':'))
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
        } else if !src.warp_ipv4.trim().is_empty() || !src.warp_ipv6.trim().is_empty() {
            let normalized = crate::config_gen::normalize_wg_local_addresses(
                &[src.warp_ipv4.clone(), src.warp_ipv6.clone()],
                "",
            );
            if !normalized.is_empty() {
                src.warp_local_address = normalized.join(", ");
                if src.wg_local_address.trim().is_empty() {
                    src.wg_local_address = src.warp_local_address.clone();
                }
            }
        }
    }
    if (!from_section || st == "mieru")
        && src.mieru_transport.is_empty()
        && let Some(v) = b.opt_any(&["mieru_transport"])
    {
        src.mieru_transport = v.to_string();
    }
    if (!from_section || st == "naive")
        && !src.naive_udp_over_tcp
        && b.bool_any(&["naive_udp_over_tcp", "naive_uot"])
    {
        src.naive_udp_over_tcp = true;
    }
    if (!from_section || st == "masque")
        && src.masque_local_address.is_empty()
        && let Some(v) = b.opt_any(&["masque_local_address", "masque_ip"])
    {
        src.masque_local_address = v.to_string();
    }
    if !from_section || st == "openconnect" {
        if src.openconnect_protocol.is_empty()
            && let Some(v) = b.opt_any(&["openconnect_protocol", "openconnect_flavor"])
        {
            src.openconnect_protocol = v.to_string();
        }
        if src.openconnect_servercert.is_empty()
            && let Some(v) = b.opt_any(&["openconnect_servercert", "openconnect_server_cert_pin"])
        {
            src.openconnect_servercert = v.to_string();
        }
        if !src.openconnect_no_dtls
            && b.opt("openconnect_no_dtls")
                .map(parse_uci_bool)
                .unwrap_or_else(|| {
                    b.opt("openconnect_dtls")
                        .is_some_and(|v| !parse_uci_bool(v))
                })
        {
            src.openconnect_no_dtls = true;
        }
        if !src.openconnect_hip_report
            && b.opt("openconnect_hip_report").is_some_and(parse_uci_bool)
        {
            src.openconnect_hip_report = true;
        }
    }
    if !from_section || st == "openvpn" {
        if src.openvpn_proto.is_empty()
            && let Some(v) = b.opt_any(&["openvpn_proto"])
        {
            src.openvpn_proto = v.to_string();
        }
        if src.openvpn_cipher.is_empty()
            && let Some(v) = b.opt_any(&["openvpn_cipher"])
        {
            src.openvpn_cipher = v.to_string();
        }
        if src.openvpn_auth.is_empty()
            && let Some(v) = b.opt_any(&["openvpn_auth"])
        {
            src.openvpn_auth = v.to_string();
        }
        if src.openvpn_mtu == 0 {
            let mtu = b.opt_u16(&["openvpn_mtu"]);
            if mtu > 0 {
                src.openvpn_mtu = mtu;
            }
        }
        if src.openvpn_ca.is_empty()
            && let Some(v) = b.opt_any(&["openvpn_ca"])
        {
            src.openvpn_ca = v.to_string();
        }
        if src.openvpn_cert.is_empty()
            && let Some(v) = b.opt_any(&["openvpn_cert"])
        {
            src.openvpn_cert = v.to_string();
        }
        if src.openvpn_key.is_empty()
            && let Some(v) = b.opt_any(&["openvpn_key"])
        {
            src.openvpn_key = v.to_string();
        }
        if src.openvpn_tls_auth.is_empty()
            && let Some(v) = b.opt_any(&["openvpn_tls_auth"])
        {
            src.openvpn_tls_auth = v.to_string();
        }
        if src.openvpn_tls_crypt.is_empty()
            && let Some(v) = b.opt_any(&["openvpn_tls_crypt"])
        {
            src.openvpn_tls_crypt = v.to_string();
        }
        if src.openvpn_key_direction.is_empty()
            && let Some(v) = b.opt_any(&["openvpn_key_direction"])
        {
            src.openvpn_key_direction = v.to_string();
        }
        if src.openvpn_config.is_empty()
            && let Some(v) = b.opt_any(&["openvpn_config"])
        {
            src.openvpn_config = v.to_string();
        }
    }
    if (!from_section || st == "openvpn" || st == "openconnect") && src.vpn_dns_domains.is_empty() {
        let doms = b.clean_tokens(&["vpn_dns_domains", "dns_domains"]);
        if !doms.is_empty() {
            src.vpn_dns_domains = doms;
        }
    }
    if (!from_section || st == "openvpn" || st == "openconnect")
        && !src.vpn_disable_default_resolvers
        && b.opt("vpn_accept_default_resolvers")
            .is_some_and(|v| !parse_uci_bool(v))
    {
        src.vpn_disable_default_resolvers = true;
    }
    if !from_section || st == "tewfai" {
        if src.tewfai_transport.is_empty() {
            let list = b.list("tewfai_transport");
            if !list.is_empty() {
                src.tewfai_transport = list.join(",");
            }
        }
        if src.tewfai_inner_cipher.is_empty()
            && let Some(v) = b.opt_any(&["tewfai_inner_cipher"])
        {
            src.tewfai_inner_cipher = v.to_string();
        }
        if src.tewfai_morph_profile.is_empty()
            && let Some(v) = b.opt_any(&["tewfai_morph_profile"])
        {
            src.tewfai_morph_profile = v.to_string();
        }
        if !src.tewfai_desync_enabled && b.opt("tewfai_desync_enabled").is_some_and(parse_uci_bool)
        {
            src.tewfai_desync_enabled = true;
        }
    }
}

fn parse_uci_bool(v: &str) -> bool {
    let t = v.trim();
    t == "1" || t.eq_ignore_ascii_case("true") || t.eq_ignore_ascii_case("yes")
}

impl LegacyUciBlock {
    fn opt(&self, key: &str) -> Option<&str> {
        self.options.get(key).map(String::as_str).or_else(|| {
            self.lists
                .get(key)
                .and_then(|v| v.first())
                .map(String::as_str)
        })
    }
    fn opt_any(&self, keys: &[&str]) -> Option<&str> {
        keys.iter()
            .find_map(|k| self.opt(k).map(str::trim).filter(|v| !v.is_empty()))
    }
    fn csv_any(&self, keys: &[&str]) -> Option<String> {
        for &k in keys {
            let items = self.csv_list(k);
            if !items.is_empty() {
                return Some(items.join(", "));
            }
        }
        None
    }
    fn bool_any(&self, keys: &[&str]) -> bool {
        keys.iter().any(|k| self.opt(k).is_some_and(parse_uci_bool))
    }
    fn opt_u16(&self, keys: &[&str]) -> u16 {
        keys.iter()
            .find_map(|k| self.opt(k).and_then(|v| v.trim().parse::<u16>().ok()))
            .unwrap_or(0)
    }
    fn opt_nonzero_u16(&self, keys: &[&str]) -> u16 {
        keys.iter()
            .find_map(|k| {
                self.opt(k)
                    .and_then(|v| v.trim().parse::<u16>().ok())
                    .filter(|&n| n > 0)
            })
            .unwrap_or(0)
    }
    fn csv_list_any(&self, keys: &[&str]) -> Vec<String> {
        keys.iter()
            .map(|k| self.csv_list(k))
            .find(|v| !v.is_empty())
            .unwrap_or_default()
    }
    fn opt_str(&self, key: &str) -> String {
        self.opt(key).unwrap_or("").to_string()
    }
    fn excluded_domain_tokens(&self) -> Vec<String> {
        let is_truthy = |s: &str| {
            matches!(
                s.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        };
        let text_mode = self
            .opt("excluded_domains_text_mode")
            .or_else(|| self.opt("conditions_text_mode"))
            .is_some_and(is_truthy);
        let text_vals = self.clean_tokens(&["excluded_domains_text", "exclude_domains_text"]);
        if text_mode && !text_vals.is_empty() {
            return text_vals;
        }
        let list_vals = self.clean_tokens(&["exclude_domains", "excluded_domains"]);
        if !list_vals.is_empty() {
            list_vals
        } else {
            text_vals
        }
    }
    fn community_subnets_and_lists(&self) -> (bool, Vec<String>) {
        let mut enabled = true;
        let mut extra_lists = Vec::new();
        for tok in self.clean_tokens(&["community_subnets"]) {
            let lc = tok.to_ascii_lowercase();
            if matches!(
                lc.as_str(),
                "0" | "1" | "true" | "false" | "yes" | "no" | "on" | "off"
            ) {
                enabled = matches!(lc.as_str(), "1" | "true" | "yes" | "on");
            } else if !extra_lists.iter().any(|x| x == &tok) {
                extra_lists.push(tok);
            }
        }
        (enabled, extra_lists)
    }
    fn desync_keep_socket_str(&self) -> String {
        let raw = self.opt_str("desync_udp_keep_socket");
        let trimmed = raw.trim();
        match trimmed.to_ascii_lowercase().as_str() {
            "" => String::new(),
            "1" | "true" | "yes" | "on" => "1".to_string(),
            "0" | "false" | "no" | "off" => "0".to_string(),
            _ => trimmed.to_string(),
        }
    }
    fn list(&self, key: &str) -> Vec<String> {
        if let Some(l) = self.lists.get(key) {
            return l.clone();
        }
        if let Some(s) = self.options.get(key) {
            return s
                .split_whitespace()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(String::from)
                .collect();
        }
        Vec::new()
    }
    fn merge_lists(&self, primary: &str, legacy: &str) -> Vec<String> {
        let mut out = self.list(primary);
        for item in self.list(legacy) {
            if !out.contains(&item) {
                out.push(item);
            }
        }
        out
    }
    fn merge_raw_lists(&self, primary: &str, legacy: &str) -> Vec<String> {
        let mut out = self.raw_list(primary);
        for item in self.raw_list(legacy) {
            if !out.contains(&item) {
                out.push(item);
            }
        }
        out
    }
    fn raw_list(&self, key: &str) -> Vec<String> {
        if let Some(l) = self.lists.get(key) {
            return l.clone();
        }
        if let Some(s) = self.options.get(key) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return vec![trimmed.to_string()];
            }
        }
        Vec::new()
    }
    fn csv_list(&self, key: &str) -> Vec<String> {
        let mut out = Vec::new();
        let sources: Vec<String> = if let Some(l) = self.lists.get(key) {
            l.clone()
        } else if let Some(s) = self.options.get(key) {
            vec![s.clone()]
        } else {
            return out;
        };
        for raw in sources {
            for part in raw.split([',', ' ', '\t', '\r', '\n']) {
                let item = part.trim();
                if !item.is_empty() && !out.iter().any(|existing: &String| existing == item) {
                    out.push(item.to_string());
                }
            }
        }
        out
    }
    fn clean_tokens(&self, keys: &[&str]) -> Vec<String> {
        let mut out = Vec::new();
        for &key in keys {
            for raw in self
                .lists
                .get(key)
                .into_iter()
                .flatten()
                .chain(self.options.get(key))
            {
                push_clean_tokens_from_str(raw, &mut out);
            }
        }
        out
    }
    fn explicit_domain_tokens(&self) -> Vec<String> {
        extract_explicit_domain_tokens_with(|key| self.clean_tokens(&[key]))
    }
    fn explicit_subnet_tokens(&self) -> Vec<String> {
        if self.lists.contains_key("ip_cidr")
            || self.options.contains_key("ip_cidr")
            || self.lists.contains_key("ip_cidr_text")
            || self.options.contains_key("ip_cidr_text")
        {
            self.clean_tokens(&["ip_cidr", "ip_cidr_text"])
        } else {
            self.clean_tokens(&["user_subnets", "ip_cidrs", "subnets"])
        }
    }
    fn raw_text_with_comments(&self, keys: &[&str], expected_tokens: &[String]) -> Option<String> {
        if expected_tokens.is_empty() {
            return None;
        }
        for &key in keys {
            let candidate = if let Some(arr) = self.lists.get(key)
                && !arr.is_empty()
            {
                Some(arr.join("\n"))
            } else {
                self.options.get(key).cloned()
            };
            if let Some(raw) = candidate
                && raw_lines_have_comments(&raw)
            {
                let mut parsed = Vec::new();
                push_clean_tokens_from_str(&raw, &mut parsed);
                if parsed == expected_tokens {
                    return Some(raw);
                }
            }
        }
        None
    }
}

/// Parse legacy UCI configuration text into a JSON sections map (`Map<String, Value>`)
/// preserving multiline option values (`domain`, `ip_cidr`, `nfqws2_opt`, etc.).
pub fn parse_uci_text_to_json_sections(raw: &str) -> serde_json::Map<String, Value> {
    let blocks = parse_legacy_uci_blocks(raw);
    let mut out = serde_json::Map::new();
    for (idx, b) in blocks.into_iter().enumerate() {
        let anonymous = b.name == b.kind;
        let sname = if anonymous && out.contains_key(&b.name) {
            format!("cfg{:02x}{}", idx + 1, b.kind)
        } else {
            b.name.clone()
        };
        let mut sec_obj = serde_json::Map::new();
        sec_obj.insert(".anonymous".to_string(), json!(anonymous));
        sec_obj.insert(".type".to_string(), json!(b.kind));
        sec_obj.insert(".name".to_string(), json!(sname.clone()));
        sec_obj.insert(".index".to_string(), json!(idx));
        for (k, v) in b.options {
            sec_obj.insert(k, Value::String(v));
        }
        for (k, arr) in b.lists {
            sec_obj.insert(
                k,
                Value::Array(arr.into_iter().map(Value::String).collect()),
            );
        }
        out.insert(sname, Value::Object(sec_obj));
    }
    out
}

fn parse_uci_single_quoted(after_open: &str) -> Option<String> {
    let mut acc = String::new();
    let mut rest = after_open;
    loop {
        let pos = rest.find('\'')?;
        acc.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        if let Some(escaped_tail) = after.strip_prefix("\\''") {
            acc.push('\'');
            rest = escaped_tail;
            continue;
        }
        let trailing = after.trim();
        if trailing.is_empty() || trailing.starts_with('#') {
            return Some(acc);
        }
        // Embedded unescaped single quote followed by literal text: keep going until closing quote.
        acc.push('\'');
        rest = after;
    }
}

fn strip_unquoted_uci_comment(raw: &str) -> &str {
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'#' && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            return raw[..i].trim_end();
        }
        i += 1;
    }
    raw.trim_end()
}

fn parse_legacy_uci_blocks(raw: &str) -> Vec<LegacyUciBlock> {
    let mut blocks: Vec<LegacyUciBlock> = Vec::new();
    let mut current: Option<LegacyUciBlock> = None;
    let mut multiline_key: Option<(bool, String, String)> = None;

    for raw_line in raw.lines() {
        let line = raw_line.trim_end_matches('\r');
        if let Some((is_list, ref key, ref mut acc)) = multiline_key {
            if let Some(closing) = parse_uci_single_quoted(line) {
                acc.push('\n');
                acc.push_str(&closing);
                let val = acc.clone();
                let k = key.clone();
                multiline_key = None;
                if let Some(ref mut cur) = current {
                    if is_list {
                        cur.lists.entry(k).or_default().push(val);
                    } else {
                        cur.options.insert(k, val);
                    }
                }
            } else {
                acc.push('\n');
                acc.push_str(line);
            }
            continue;
        }

        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("config ") {
            if let Some(prev) = current.take() {
                blocks.push(prev);
            }
            let mut parts = rest.split_whitespace();
            let kind = parts.next().unwrap_or("").trim().to_string();
            let name = parts
                .next()
                .unwrap_or(&kind)
                .trim_matches(['\'', '"'])
                .to_string();
            current = Some(LegacyUciBlock {
                kind,
                name,
                options: HashMap::new(),
                lists: HashMap::new(),
            });
            continue;
        }

        let (is_list, rest) = if let Some(r) = trimmed.strip_prefix("option ") {
            (false, r)
        } else if let Some(r) = trimmed.strip_prefix("list ") {
            (true, r)
        } else {
            continue;
        };

        let mut parts = rest.splitn(2, char::is_whitespace);
        let key = parts.next().unwrap_or("").trim().to_string();
        let raw_val = parts.next().unwrap_or("").trim();

        if let Some(after_open) = raw_val.strip_prefix('\'') {
            if let Some(val) = parse_uci_single_quoted(after_open) {
                if let Some(ref mut cur) = current {
                    if is_list {
                        cur.lists.entry(key).or_default().push(val);
                    } else {
                        cur.options.insert(key, val);
                    }
                }
            } else {
                multiline_key = Some((is_list, key, after_open.to_string()));
            }
        } else {
            let stripped = strip_unquoted_uci_comment(raw_val);
            let val = stripped.trim_matches('"').to_string();
            if let Some(ref mut cur) = current {
                if is_list {
                    cur.lists.entry(key).or_default().push(val);
                } else {
                    cur.options.insert(key, val);
                }
            }
        }
    }
    if let Some(prev) = current.take() {
        blocks.push(prev);
    }
    blocks
}

fn parse_duration_secs(s: &str) -> u32 {
    let t = s.trim();
    if let Some(m) = t.strip_suffix('m').and_then(|v| v.parse::<u32>().ok()) {
        return m * 60;
    }
    if let Some(h) = t.strip_suffix('h').and_then(|v| v.parse::<u32>().ok()) {
        return h * 3600;
    }
    if let Some(sec) = t.strip_suffix('s').and_then(|v| v.parse::<u32>().ok()) {
        return sec;
    }
    t.parse::<u32>().unwrap_or(180)
}

fn normalize_sub_cache_url(raw: &str) -> &str {
    raw.trim().trim_end_matches('/')
}

fn cache_stem_matches_source(
    cache_dir: &Path,
    stem: &str,
    src: &OutboundSource,
    norm_urls: &[&str],
) -> bool {
    let url_path = cache_dir.join(format!("{stem}.url"));
    if let Ok(raw_url) = std::fs::read_to_string(&url_path) {
        let u = normalize_sub_cache_url(&raw_url);
        if !u.is_empty() {
            return norm_urls.contains(&u);
        }
    }
    stem == src.id
        || (!src.name.is_empty() && stem == src.name)
        || stem.starts_with(&format!("{}-", src.id))
        || (!src.name.is_empty() && stem.starts_with(&format!("{}-", src.name)))
}

pub fn load_cached_subscription_nodes_from(src: &mut OutboundSource, cache_dir: &Path) {
    if src.source_type != "subscription" {
        return;
    }
    let Ok(rd) = std::fs::read_dir(cache_dir) else {
        return;
    };
    let mut paths: Vec<std::path::PathBuf> = rd.flatten().map(|e| e.path()).collect();
    paths.sort();

    let norm_urls: Vec<&str> = src
        .subscription_urls
        .iter()
        .map(|u| normalize_sub_cache_url(u))
        .filter(|u| !u.is_empty())
        .collect();
    let mut seen_tags: std::collections::HashSet<String> =
        src.cached_nodes.iter().map(|n| n.tag.clone()).collect();

    for path in paths {
        let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if let Some(stem) = fname.strip_suffix(".metadata.json") {
            if cache_stem_matches_source(cache_dir, stem, src, &norm_urls)
                && let Ok(raw) = std::fs::read_to_string(&path)
                && let Ok(v) = serde_json::from_str::<Value>(&raw)
            {
                if let Some(t) = v.get("title").and_then(Value::as_str) {
                    src.sub_title = decode_sub_header_value(t);
                }
                if let Some(u) = v.get("supportUrl").and_then(Value::as_str) {
                    src.sub_support_url = u.to_string();
                }
                if let Some(u) = v.get("webPageUrl").and_then(Value::as_str) {
                    src.sub_web_page_url = u.to_string();
                }
                if let Some(a) = v.get("announce").and_then(Value::as_str) {
                    src.sub_announce = decode_sub_header_value(a);
                }
            }
            continue;
        }
        if fname.ends_with(".meta.json") {
            continue;
        }
        let Some(stem) = fname.strip_suffix(".json") else {
            continue;
        };
        if !cache_stem_matches_source(cache_dir, stem, src, &norm_urls) {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let Some(arr) = v.get("outbounds").and_then(Value::as_array) else {
            continue;
        };
        for item in arr {
            let tag = item
                .get("tag")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let proto = item
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("vless")
                .to_string();
            let server = item
                .get("server")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let mut server_port =
                item.get("server_port").and_then(Value::as_u64).unwrap_or(0) as u16;
            if server_port == 0 {
                server_port = item
                    .get("server_ports")
                    .and_then(Value::as_array)
                    .and_then(|arr| arr.first())
                    .and_then(Value::as_str)
                    .and_then(|s| s.split(['-', ':']).next())
                    .and_then(|p| p.trim().parse::<u16>().ok())
                    .unwrap_or(443);
            }
            if tag.is_empty() || server.is_empty() || !seen_tags.insert(tag.clone()) {
                continue;
            }
            let raw_uri = item
                .get("share_link")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let mut outbound_json = item.clone();
            if let Some(obj) = outbound_json.as_object_mut() {
                obj.remove("share_link");
            }
            let country = crate::geo::detect_country_code(&tag);
            src.cached_nodes.push(ParsedProxyNode {
                tag,
                protocol: proto,
                server,
                server_port,
                country,
                raw_uri,
                outbound_json,
            });
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventRecord {
    pub timestamp: i64,
    #[serde(default)]
    pub seq: u64,
    pub level: String,
    pub subsystem: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HoneypotHit {
    pub timestamp: i64,
    pub ip: String,
    pub path: String,
    pub reason: String,
    pub banned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobRecord {
    pub id: String,
    pub kind: String,
    pub status: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub progress_pct: u8,
    pub logs: Vec<String>,
    pub result: Value,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ThroughputSample {
    pub ts: i64,
    pub rx_bps: u64,
    pub tx_bps: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OutboundHealthEntry {
    pub tag: String,
    pub kind: String,
    pub dial_ok: u64,
    pub dial_fail: u64,
    pub ewma_handshake_ms: u64,
    pub last_err_class: String,
    pub last_err_detail: String,
    #[serde(default)]
    pub wg_up: Option<bool>,
    #[serde(default)]
    pub wg_last_handshake_age_secs: Option<u64>,
    #[serde(default)]
    pub selected: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct OutboundDialDelta {
    pub prev_ok: u64,
    pub prev_fail: u64,
    pub dial_ok_delta: u64,
    pub dial_fail_delta: u64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct GroupSelectionHistory {
    pub last_selected: String,
    pub switch_timestamps: Vec<i64>,
    pub recent_targets: Vec<String>,
    pub last_seen_ts: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BlackboxSummary {
    pub id: String,
    pub timestamp: i64,
    pub reason: String,
    pub file_size_bytes: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IncidentRecord {
    pub id: String,
    pub timestamp: i64,
    pub subsystem: String,
    pub root_cause: String,
    pub fix_id: String,
    pub before_ok: bool,
    pub after_ok: bool,
    pub rolled_back: bool,
    pub outcome: String,
    pub detail: String,
    #[serde(default)]
    pub trigger: String,
    #[serde(default)]
    pub before_findings: usize,
    #[serde(default)]
    pub after_findings: usize,
    #[serde(default)]
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct LiveTelemetry {
    pub core_running: bool,
    pub core_pid: Option<u32>,
    pub core_identity: Option<ProcessIdentity>,
    pub core_version: String,
    #[serde(default)]
    pub core_edition: String,
    pub core_uptime_secs: u64,
    pub core_rss_bytes: u64,
    pub total_up_bps: u64,
    pub total_down_bps: u64,
    pub total_up_bytes: u64,
    pub total_down_bytes: u64,
    pub active_connections: usize,
    pub nft_table_active: bool,
    pub dns_healthy: bool,
    pub wan_healthy: bool,
    pub lkg_observing: bool,
    pub lkg_remaining_secs: u64,
    #[serde(default)]
    pub active_revision_id: String,
    #[serde(default)]
    pub last_auto_rollback_reason: String,
    #[serde(default)]
    pub last_auto_rollback_ts: i64,
    pub lan_devices: Vec<LanDevice>,
    /// Node tag -> latest RTT latency in ms (bounded to `MAX_NODE_LATENCIES`).
    pub node_latencies_ms: HashMap<String, u32>,
    /// Fixed ring of last 60 throughput points `(timestamp_sec, up_bps, down_bps)`.
    pub throughput_history: Vec<(i64, u64, u64)>,
    /// Fixed ring of last 60 throughput points `{ ts, rx_bps, tx_bps }` for UI chart.
    pub throughput: Vec<ThroughputSample>,
    /// Bounded recent core log lines (max `MAX_RECENT_LOGS`).
    pub recent_logs: Vec<String>,
    /// Bounded redacted event journal (max `MAX_EVENTS_RING`).
    pub events: Vec<EventRecord>,
    /// Monotonically increasing sequence counter for emitted events.
    #[serde(skip)]
    pub next_event_seq: u64,
    /// Bounded background jobs (max `MAX_JOBS`).
    pub jobs: Vec<JobRecord>,
    /// Bounded honeypot hits (max `MAX_HONEYPOT_HITS`).
    pub honeypot_hits: Vec<HoneypotHit>,
    /// Bounded IP -> `(strike_count, ban_until_unix_sec)` (max `MAX_HONEYPOT_STRIKES`).
    #[serde(skip)]
    pub honeypot_ip_strikes: HashMap<String, (u32, i64)>,
    pub core_pressure_level: String,
    pub core_fd_open: u64,
    pub core_fd_limit: u64,
    pub core_reload_count: u64,
    pub core_pool_purges: u64,
    pub core_inbound_cap_drops: u64,
    pub fakeip_v4_used: u64,
    pub fakeip_v4_cap: u64,
    pub fakeip_evictions: u64,
    pub udp_nat_active: u64,
    pub udp_nat_evictions: u64,
    pub dns_cache_entries: u64,
    pub dns_cache_hits: u64,
    pub dns_cache_misses: u64,
    pub dns_upstream_errors: u64,
    pub desired_config_digest: String,
    pub applied_config_digest: String,
    pub config_drift: bool,
    #[serde(default)]
    pub safe_minimal_active: bool,
    pub core_binary_ok: bool,
    pub core_binary_error: String,
    pub wan_probe_ms: u64,
    pub dns_probe_ms: u64,
    pub wan_fail_streak: u32,
    pub dns_fail_streak: u32,
    pub core_fail_streak: u32,
    pub watchdog_state: String,
    pub watchdog_last_action: String,
    pub watchdog_last_action_ts: i64,
    pub watchdog_restarts_10m: u32,
    pub outbound_health: Vec<OutboundHealthEntry>,
    /// Always-on bounded per-outbound recent dial deltas (independent of `service_health_mode`).
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub outbound_deltas: HashMap<String, OutboundDialDelta>,
    /// Bounded rolling 10-minute `selected` transition tracker per outbound group.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub group_selection_history: HashMap<String, GroupSelectionHistory>,
    /// Last core identity observed by outbound delta/flap tracking to detect counter resets.
    #[serde(skip)]
    pub last_outbound_poll_core_pid: Option<u32>,
    #[serde(skip)]
    pub last_outbound_poll_uptime_secs: u64,
    pub anomalies_count: usize,
    pub recent_flight_failures: usize,
    pub blackboxes: Vec<BlackboxSummary>,
    pub incidents: Vec<IncidentRecord>,
    #[serde(default)]
    pub last_store_recovery_warning: Option<String>,
    #[serde(default)]
    pub emergency_bypass_active: bool,
    #[serde(default)]
    pub emergency_bypass_since: i64,
    #[serde(default)]
    pub emergency_bypass_reason: String,
    #[serde(default)]
    pub core_unresponsive_streak: u32,
    #[serde(default)]
    pub self_heal_last_tick: i64,
    #[serde(default)]
    pub self_heal_flash_writes_1h: u32,
    #[serde(default)]
    pub self_heal_actions_10m: u32,
    #[cfg(feature = "monitoring-full")]
    #[serde(default)]
    pub service_health: crate::service_health::ServiceHealthSummary,
    #[cfg(feature = "monitoring-full")]
    #[serde(default)]
    pub adaptive_probe_stats: crate::adaptive_probes::AdaptiveProbeStats,
}

impl LiveTelemetry {
    pub fn push_event(&mut self, level: &str, subsystem: &str, message: &str) {
        if self.events.len() >= MAX_EVENTS_RING {
            self.events.remove(0);
        }
        self.next_event_seq = self.next_event_seq.saturating_add(1);
        self.events.push(EventRecord {
            timestamp: unix_now_secs(),
            seq: self.next_event_seq,
            level: level.to_string(),
            subsystem: subsystem.to_string(),
            message: crypto_gen::redact_string(message),
        });
    }

    pub fn push_log(&mut self, line: &str) {
        if self.recent_logs.len() >= MAX_RECENT_LOGS {
            self.recent_logs.remove(0);
        }
        self.recent_logs.push(crypto_gen::redact_string(line));
    }

    pub fn start_job(&mut self, kind: &str, initial_msg: &str) -> String {
        if self.jobs.len() >= MAX_JOBS {
            self.jobs.remove(0);
        }
        let now = unix_now_secs();
        let id = format!("job-{now}-{}", crypto_gen::generate_hex(3));
        self.jobs.push(JobRecord {
            id: id.clone(),
            kind: kind.to_string(),
            status: "running".to_string(),
            created_at: now,
            updated_at: now,
            progress_pct: 10,
            logs: vec![initial_msg.to_string()],
            result: json!({}),
        });
        id
    }

    pub fn complete_job(&mut self, id: &str, ok: bool, msg: &str, result: Value) {
        let now = unix_now_secs();
        if let Some(j) = self.jobs.iter_mut().find(|j| j.id == id) {
            j.status = if ok {
                "completed".to_string()
            } else {
                "failed".to_string()
            };
            j.updated_at = now;
            j.progress_pct = 100;
            j.logs.push(msg.to_string());
            j.result = result;
        }
    }

    pub fn record_honeypot_hit(&mut self, ip: &str, path: &str, reason: &str) {
        let now = unix_now_secs();
        let is_loopback = ip == "127.0.0.1" || ip == "::1" || ip == "localhost" || ip == "unknown";

        // Evict expired strikes first and enforce hard capacity cap (`MAX_HONEYPOT_STRIKES`).
        if self.honeypot_ip_strikes.len() >= MAX_HONEYPOT_STRIKES {
            self.honeypot_ip_strikes
                .retain(|_, (_, until)| *until > now);
            if self.honeypot_ip_strikes.len() >= MAX_HONEYPOT_STRIKES
                && let Some(oldest_ip) = self
                    .honeypot_ip_strikes
                    .iter()
                    .min_by_key(|(_, (_, until))| *until)
                    .map(|(k, _)| k.clone())
            {
                self.honeypot_ip_strikes.remove(&oldest_ip);
            }
        }

        let entry = self
            .honeypot_ip_strikes
            .entry(ip.to_string())
            .or_insert((0, 0));
        entry.0 = entry.0.saturating_add(1);
        let banned = if !is_loopback && entry.0 >= 5 {
            entry.1 = now + 900;
            true
        } else {
            entry.1 > now
        };

        if self.honeypot_hits.len() >= MAX_HONEYPOT_HITS {
            self.honeypot_hits.remove(0);
        }
        self.honeypot_hits.push(HoneypotHit {
            timestamp: now,
            ip: ip.to_string(),
            path: path.to_string(),
            reason: reason.to_string(),
            banned,
        });
    }

    /// Update always-on per-outbound dial counter deltas and per-group `selected`
    /// transition history from a `/tachyon/health` snapshot.
    pub fn record_outbound_poll_at(
        &mut self,
        entries: &[OutboundHealthEntry],
        has_health_snapshot: bool,
        core_alive: bool,
        core_pid: Option<u32>,
        core_uptime_secs: u64,
        now: i64,
    ) {
        let pid_changed = match (self.last_outbound_poll_core_pid, core_pid) {
            (Some(prev), Some(curr)) => prev != curr,
            (Some(_), None) => true,
            _ => false,
        };
        let uptime_regressed = core_uptime_secs < self.last_outbound_poll_uptime_secs;
        if !core_alive || pid_changed || uptime_regressed {
            self.outbound_deltas.clear();
            self.group_selection_history.clear();
        }
        self.last_outbound_poll_core_pid = if core_alive { core_pid } else { None };
        self.last_outbound_poll_uptime_secs = if core_alive { core_uptime_secs } else { 0 };

        if !core_alive || !has_health_snapshot {
            return;
        }

        let active_tags: HashSet<&str> = entries
            .iter()
            .map(|e| e.tag.trim())
            .filter(|t| !t.is_empty())
            .collect();
        self.outbound_deltas
            .retain(|tag, _| active_tags.contains(tag.as_str()));

        for o in entries {
            let tag = o.tag.trim();
            if tag.is_empty() {
                continue;
            }
            if let Some(delta) = self.outbound_deltas.get_mut(tag) {
                if delta.updated_at > 0
                    && now.saturating_sub(delta.updated_at) > OUTBOUND_DELTA_TTL_SECS
                {
                    delta.dial_ok_delta = 0;
                    delta.dial_fail_delta = 0;
                }
                if o.dial_ok < delta.prev_ok || o.dial_fail < delta.prev_fail {
                    // Counter reset (e.g. core restart without PID change): re-seed baseline cleanly.
                    delta.prev_ok = o.dial_ok;
                    delta.prev_fail = o.dial_fail;
                    delta.dial_ok_delta = 0;
                    delta.dial_fail_delta = 0;
                    delta.updated_at = now;
                    continue;
                }
                let inc_ok = o.dial_ok - delta.prev_ok;
                let inc_fail = o.dial_fail - delta.prev_fail;
                delta.prev_ok = o.dial_ok;
                delta.prev_fail = o.dial_fail;
                if inc_ok > 0 || inc_fail > 0 {
                    if inc_fail > 0 {
                        if delta.dial_fail_delta == 0 {
                            // Start a fresh failure burst window so earlier healthy dials do not mask a sudden outage.
                            delta.dial_ok_delta = inc_ok;
                            delta.dial_fail_delta = inc_fail;
                        } else {
                            delta.dial_ok_delta = delta.dial_ok_delta.saturating_add(inc_ok);
                            delta.dial_fail_delta = delta.dial_fail_delta.saturating_add(inc_fail);
                        }
                    } else {
                        delta.dial_ok_delta = delta.dial_ok_delta.saturating_add(inc_ok);
                        if delta.dial_fail_delta == 0 || delta.dial_ok_delta > delta.dial_fail_delta
                        {
                            delta.dial_ok_delta = inc_ok;
                            delta.dial_fail_delta = 0;
                        }
                    }
                    delta.updated_at = now;
                }
            } else {
                if self.outbound_deltas.len() >= MAX_OUTBOUND_DELTA_ENTRIES
                    && let Some(evict_key) = self
                        .outbound_deltas
                        .iter()
                        .min_by_key(|(_, d)| d.updated_at)
                        .map(|(k, _)| k.clone())
                {
                    self.outbound_deltas.remove(&evict_key);
                }
                self.outbound_deltas.insert(
                    tag.to_string(),
                    OutboundDialDelta {
                        prev_ok: o.dial_ok,
                        prev_fail: o.dial_fail,
                        dial_ok_delta: 0,
                        dial_fail_delta: 0,
                        updated_at: now,
                    },
                );
            }
        }

        let active_groups: HashSet<&str> = entries
            .iter()
            .filter_map(|e| {
                let tag = e.tag.trim();
                let sel = e.selected.as_deref().map(str::trim).unwrap_or("");
                (!tag.is_empty() && !sel.is_empty()).then_some(tag)
            })
            .collect();
        self.group_selection_history
            .retain(|group, _| active_groups.contains(group.as_str()));

        for o in entries {
            let group = o.tag.trim();
            let sel = o.selected.as_deref().map(str::trim).unwrap_or("");
            if group.is_empty() || sel.is_empty() {
                continue;
            }
            if let Some(hist) = self.group_selection_history.get_mut(group) {
                hist.switch_timestamps.retain(|&ts| {
                    ts <= now.saturating_add(60) && now.saturating_sub(ts) <= GROUP_FLAP_WINDOW_SECS
                });
                if hist.last_selected.is_empty() {
                    hist.last_selected = sel.to_string();
                    hist.last_seen_ts = now;
                } else if hist.last_selected != sel {
                    if hist.recent_targets.is_empty() {
                        hist.recent_targets.push(hist.last_selected.clone());
                    }
                    if hist.recent_targets.len() >= MAX_GROUP_FLAP_RECENT_TARGETS {
                        let excess = hist.recent_targets.len() + 1 - MAX_GROUP_FLAP_RECENT_TARGETS;
                        hist.recent_targets.drain(..excess);
                    }
                    hist.recent_targets.push(sel.to_string());
                    if hist.switch_timestamps.len() >= MAX_GROUP_FLAP_EVENTS_PER_GROUP {
                        let excess =
                            hist.switch_timestamps.len() + 1 - MAX_GROUP_FLAP_EVENTS_PER_GROUP;
                        hist.switch_timestamps.drain(..excess);
                    }
                    hist.switch_timestamps.push(now);
                    hist.last_selected = sel.to_string();
                    hist.last_seen_ts = now;
                } else {
                    hist.last_seen_ts = now;
                }
            } else {
                if self.group_selection_history.len() >= MAX_GROUP_FLAP_GROUPS
                    && let Some(evict_key) = self
                        .group_selection_history
                        .iter()
                        .min_by_key(|(_, h)| (h.switch_timestamps.len(), h.last_seen_ts))
                        .map(|(k, _)| k.clone())
                {
                    self.group_selection_history.remove(&evict_key);
                }
                self.group_selection_history.insert(
                    group.to_string(),
                    GroupSelectionHistory {
                        last_selected: sel.to_string(),
                        switch_timestamps: Vec::new(),
                        recent_targets: Vec::new(),
                        last_seen_ts: now,
                    },
                );
            }
        }
    }
}

pub fn unix_now_u64() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiskFingerprint {
    pub mtime_ns: u64,
    pub len: u64,
    pub ino: u64,
}

pub fn file_disk_fingerprint(path: &Path) -> Option<DiskFingerprint> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX))
        .unwrap_or(0);
    let len = meta.len();
    #[cfg(unix)]
    let ino = {
        use std::os::unix::fs::MetadataExt;
        meta.ino()
    };
    #[cfg(not(unix))]
    let ino = 0u64;
    Some(DiskFingerprint { mtime_ns, len, ino })
}

pub fn file_mtime_ns(path: &Path) -> u64 {
    std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

fn file_sha256_hex(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    Some(crypto_gen::sha256_bytes_hex(&bytes))
}

fn is_json_value_empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(m) => m.is_empty(),
        _ => false,
    }
}

fn dedup_object_alias_keys(
    obj: &mut serde_json::Map<String, Value>,
    pairs: &[(&str, &[&str])],
) -> usize {
    let mut fixed = 0usize;
    for &(canonical, aliases) in pairs {
        let has_canonical = obj.contains_key(canonical);
        let present_aliases: Vec<&str> = aliases
            .iter()
            .copied()
            .filter(|a| obj.contains_key(*a))
            .collect();
        let total_present = usize::from(has_canonical) + present_aliases.len();
        if total_present <= 1 {
            continue;
        }
        let mut chosen = if has_canonical {
            obj.get(canonical).cloned()
        } else {
            None
        };
        for alias in present_aliases {
            if let Some(alias_val) = obj.remove(alias) {
                fixed += 1;
                if chosen.is_none()
                    || (chosen.as_ref().is_some_and(is_json_value_empty)
                        && !is_json_value_empty(&alias_val))
                {
                    chosen = Some(alias_val);
                }
            }
        }
        if let Some(val) = chosen {
            obj.insert(canonical.to_string(), val);
        }
    }
    fixed
}

/// Remove conflicting alias keys when both canonical and aliased field names are present
/// in the same JSON object (e.g. `label` + `name`), preventing strict `serde` duplicate-field failures.
pub fn sanitize_duplicate_alias_keys(val: &mut Value) -> usize {
    const SETTINGS_ALIASES: &[(&str, &[&str])] = &[
        ("accent_theme", &["theme_accent"]),
        ("smart_queue", &["sqm_enabled"]),
        ("isolate_p2p", &["torrent_isolation"]),
        ("game_console_optimizer", &["console_gaming_mode"]),
        ("torrserver_direct_enabled", &["torrserver_direct"]),
        ("snapshot_enabled", &["snapshot_enable"]),
        ("snapshot_max_count", &["snapshot_max"]),
    ];
    const SECTION_ALIASES: &[(&str, &[&str])] = &[
        ("label", &["name"]),
        ("connection_type", &["action_mode"]),
        ("outbound_source_refs", &["source_refs"]),
        ("exclude_domains", &["excluded_domains"]),
        ("fully_routed_ips", &["client_ips"]),
        ("routed_dns_servers", &["routed_dns_server"]),
        ("dns_upstream_mode", &["dns_query_mode"]),
        ("active_selected_tag", &["selected_node_tag"]),
        ("tailscale_use_exit_node", &["tailscale_exit_node"]),
    ];
    const CONDITION_ALIASES: &[(&str, &[&str])] = &[
        ("name", &["label"]),
        ("condition_type", &["operator"]),
        ("children", &["members", "condition_refs"]),
        ("exclude_domains", &["excluded_domains"]),
        ("user_subnets", &["ip_cidrs"]),
    ];
    const SOURCE_ALIASES: &[(&str, &[&str])] = &[
        ("name", &["display_name", "label"]),
        ("tailscale_use_exit_node", &["tailscale_exit_node"]),
        ("wg_reserved", &["awg_reserved"]),
    ];
    const BALANCER_ALIASES: &[(&str, &[&str])] = &[
        ("name", &["label"]),
        ("testing_url", &["probe_url"]),
        ("check_interval", &["interval_secs"]),
        ("tolerance", &["tolerance_ms"]),
        ("sticky_hash", &["sticky_hash_field"]),
    ];
    const GROUP_ALIASES: &[(&str, &[&str])] = &[("name", &["display_name", "label"])];
    const SERVER_ALIASES: &[(&str, &[&str])] = &[
        ("label", &["name"]),
        ("country", &["server_country"]),
        ("public_port", &["external_port"]),
        ("behind_reverse_proxy", &["reverse_proxy"]),
        ("server_uuid", &["client_uuid"]),
        ("password", &["server_password"]),
        ("method", &["ss_method", "shadowsocks_method"]),
        ("tls_server_name", &["tls_domain"]),
        ("reality_handshake_server", &["reality_sni"]),
        ("mtproto_adtag", &["adtag"]),
        ("tailscale_use_exit_node", &["tailscale_exit_node"]),
    ];
    const PROFILE_ALIASES: &[(&str, &[&str])] = &[
        ("label", &["name"]),
        ("device_ips", &["device_macs", "device_ip"]),
        ("blocked_domains", &["custom_blocked_domains"]),
        ("schedule_ref", &["schedule_window"]),
    ];
    const SCHEDULE_ALIASES: &[(&str, &[&str])] = &[
        ("label", &["name"]),
        ("profile_refs", &["profile"]),
        ("device_ips", &["device_ip"]),
        ("target", &["target_id"]),
    ];
    const TELEGRAM_ALIASES: &[(&str, &[&str])] = &[
        ("admin_ids", &["allowed_chat_ids", "admin_id"]),
        ("poll_interval", &["polling_interval"]),
        (
            "notify_crash",
            &["notify_on_core_restart", "notify_core_crash"],
        ),
        (
            "notify_server_switch",
            &["notify_on_wan_drop", "notify_wan_failover"],
        ),
    ];

    let Some(root) = val.as_object_mut() else {
        return 0;
    };
    let mut fixed = 0usize;

    if let Some(obj) = root.get_mut("settings").and_then(Value::as_object_mut) {
        fixed += dedup_object_alias_keys(obj, SETTINGS_ALIASES);
    }
    if let Some(obj) = root.get_mut("telegram").and_then(Value::as_object_mut) {
        fixed += dedup_object_alias_keys(obj, TELEGRAM_ALIASES);
    }

    type ArrayAliasSpec<'a> = (&'a str, &'a [(&'a str, &'a [&'a str])]);
    let array_specs: &[ArrayAliasSpec<'_>] = &[
        ("sections", SECTION_ALIASES),
        ("conditions", CONDITION_ALIASES),
        ("outbound_sources", SOURCE_ALIASES),
        ("balancers", BALANCER_ALIASES),
        ("outbound_groups", GROUP_ALIASES),
        ("servers", SERVER_ALIASES),
        ("profiles", PROFILE_ALIASES),
        ("schedules", SCHEDULE_ALIASES),
    ];
    for &(arr_key, pairs) in array_specs {
        if let Some(arr) = root.get_mut(arr_key).and_then(Value::as_array_mut) {
            for item in arr.iter_mut() {
                if let Some(obj) = item.as_object_mut() {
                    fixed += dedup_object_alias_keys(obj, pairs);
                }
            }
        }
    }

    fixed
}

/// Map a raw `disable_quic` spelling onto the stored pair (`disable_quic` flag plus
/// `disable_quic_mode`). The UI/UCI representation is the `off` / `tunneled` / `all`
/// enum written under the `disable_quic` key, while the store keeps a boolean flag
/// and a separate mode field. `None` marks a spelling neither the UI enum nor the
/// legacy flag form produces.
pub(crate) fn disable_quic_pair_from_raw(raw: &str) -> Option<(bool, Option<&'static str>)> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "off" | "0" | "false" | "no" => Some((false, Some("off"))),
        "tunneled" | "proxied" => Some((true, Some("tunneled"))),
        "all" => Some((true, Some("all"))),
        "1" | "true" | "on" | "yes" => Some((true, None)),
        _ => None,
    }
}

/// Resolve the effective `disable_quic_mode` for a flag-only `disable_quic` spelling:
/// mirror the UCI import precedence where a flag with an empty/`off` mode means `all`.
pub(crate) fn disable_quic_effective_mode(cur_mode: &str) -> String {
    let cur = cur_mode.trim().to_ascii_lowercase();
    if matches!(cur.as_str(), "" | "off") {
        "all".to_string()
    } else {
        cur
    }
}

/// Normalize a UI/UCI `disable_quic` enum string (`off` / `tunneled` / `all`) stored
/// under the boolean `settings.disable_quic` field into the flag + mode pair, so a
/// value the UI legitimately produces never fails store parsing (and never triggers
/// a known_good rollback). Returns true when the JSON value changed.
fn normalize_disable_quic_json(val: &mut Value) -> bool {
    let Some(settings) = val.get_mut("settings").and_then(Value::as_object_mut) else {
        return false;
    };
    let Some(Value::String(raw)) = settings.get("disable_quic") else {
        return false;
    };
    let raw = raw.clone();
    let (flag, mode) = disable_quic_pair_from_raw(&raw).unwrap_or((true, None));
    let eff_mode = match mode {
        Some(m) => m.to_string(),
        None => {
            let cur = settings
                .get("disable_quic_mode")
                .and_then(Value::as_str)
                .unwrap_or_default();
            disable_quic_effective_mode(cur)
        }
    };
    settings.insert("disable_quic".to_string(), Value::Bool(flag));
    settings.insert("disable_quic_mode".to_string(), Value::String(eff_mode));
    true
}

pub fn is_yaml_store_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("yaml") || ext.eq_ignore_ascii_case("yml"))
}

fn sub_cache_path_for(store_path: &Path) -> PathBuf {
    #[cfg(test)]
    {
        let stem = store_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("tachyon");
        store_path.with_file_name(format!(".{stem}.sub_cache.json"))
    }
    #[cfg(not(test))]
    {
        let _ = store_path;
        runtime_state_dir().join("sub_cache.json")
    }
}

fn hydrate_sub_cache_from_tmpfs(store_path: &Path, data: &mut RouterStoreData) {
    let cache_path = sub_cache_path_for(store_path);
    let Ok(raw) = std::fs::read_to_string(&cache_path) else {
        return;
    };
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) else {
        return;
    };
    for src in &mut data.outbound_sources {
        if src.cached_nodes.is_empty()
            && let Some(nodes_val) = map.get(&src.id)
            && let Ok(nodes) = serde_json::from_value::<Vec<ParsedProxyNode>>(nodes_val.clone())
        {
            src.cached_nodes = nodes;
        }
    }
}

fn build_control_plane_yaml_map(data: &RouterStoreData) -> serde_json::Map<String, Value> {
    let mut map = serde_json::Map::new();
    let router_obj = json!({
        "settings": data.settings,
        "sections": data.sections,
        "conditions": data.conditions,
        "outbound_sources": data.outbound_sources,
        "balancers": data.balancers,
        "outbound_groups": data.outbound_groups,
        "servers": data.servers,
        "applied_migrations": data.applied_migrations,
    });
    map.insert("router".to_string(), router_obj);
    map.insert(
        "devices".to_string(),
        serde_json::to_value(&data.device_registry).unwrap_or_else(|_| json!({})),
    );
    map.insert(
        "policies".to_string(),
        json!({
            "profiles": data.profiles,
            "schedules": data.schedules,
            "guest_mode": data.guest_mode,
        }),
    );
    map.insert(
        "telegram".to_string(),
        serde_json::to_value(&data.telegram).unwrap_or_else(|_| json!({})),
    );
    map
}

pub fn build_unified_tachyon_yaml_map(data: &RouterStoreData) -> serde_json::Map<String, Value> {
    let mut doc = match crate::config_gen::compile_core_config_v1_yaml_with_wan6(
        data,
        detect_wan6_runtime_available(),
    ) {
        Ok(Value::Object(m)) => m,
        _ => {
            let mut fallback = serde_json::Map::new();
            fallback.insert(
                "schema".to_string(),
                Value::String(crate::yaml_codec::SCHEMA_V1_ID.to_string()),
            );
            fallback
        }
    };

    for (k, v) in build_control_plane_yaml_map(data) {
        doc.insert(k, v);
    }
    doc
}

fn extract_router_store_value_from_v1(val: Value) -> Option<Value> {
    let obj = val.as_object()?;
    let router_obj = obj.get("router")?.as_object()?;
    let mut flat = router_obj.clone();
    if let Some(devices) = obj.get("devices") {
        flat.entry("device_registry".to_string())
            .or_insert_with(|| devices.clone());
    }
    if let Some(policies) = obj.get("policies").and_then(Value::as_object) {
        for key in ["profiles", "schedules", "guest_mode"] {
            if let Some(v) = policies.get(key) {
                flat.entry(key.to_string()).or_insert_with(|| v.clone());
            }
        }
    }
    if let Some(tg) = obj.get("telegram") {
        flat.entry("telegram".to_string())
            .or_insert_with(|| tg.clone());
    }
    Some(Value::Object(flat))
}

fn parse_store_value_tolerant(mut val: Value) -> anyhow::Result<(RouterStoreData, usize)> {
    if val
        .as_object()
        .is_some_and(|m| m.contains_key("router") && m.get("settings").is_none())
        && let Some(extracted) = extract_router_store_value_from_v1(val.clone())
    {
        val = extracted;
    } else if val.as_object().is_some_and(|m| {
        !m.contains_key("settings")
            && (m.get("schema").and_then(Value::as_str) == Some(crate::yaml_codec::SCHEMA_V1_ID)
                || m.contains_key("upstreams")
                || m.contains_key("listeners"))
    }) {
        // Minimal hand-authored `tachyon/v1` YAML without explicit `router:` control plane
        let base = RouterStoreData::empty_base();
        return Ok((base, 1));
    }

    let mut fixed = sanitize_duplicate_alias_keys(&mut val);
    fixed += usize::from(normalize_disable_quic_json(&mut val));
    let parsed = serde_json::from_value::<RouterStoreData>(val)?;
    Ok((parsed, fixed))
}

/// Parse `RouterStoreData` strictly first (JSON or `tachyon/v1` YAML); if that fails
/// due to duplicate keys or canonical+alias collisions, normalize via `serde_json::Value` and retry.
/// Returns `(parsed_store, normalized_count)` where `normalized_count > 0` indicates
/// duplicate/alias keys were cleaned up without losing user data.
pub fn parse_store_from_str_tolerant(raw: &str) -> anyhow::Result<(RouterStoreData, usize)> {
    let trimmed = raw.trim_start_matches('\u{FEFF}').trim_start();
    if trimmed.starts_with('{') {
        match serde_json::from_str::<RouterStoreData>(trimmed) {
            Ok(parsed) => Ok((parsed, 0)),
            Err(strict_err) => {
                let mut val = serde_json::from_str::<Value>(trimmed).map_err(|_| strict_err)?;
                let mut fixed = sanitize_duplicate_alias_keys(&mut val);
                fixed += usize::from(normalize_disable_quic_json(&mut val));
                let parsed = serde_json::from_value::<RouterStoreData>(val)?;
                Ok((parsed, fixed.max(1)))
            }
        }
    } else {
        let yaml_val = crate::yaml_codec::parse_yaml(raw)
            .map_err(|e| anyhow::anyhow!("YAML syntax error: {e}"))?;
        parse_store_value_tolerant(yaml_val)
    }
}

fn save_rejected_store_backup(path: &Path, corrupt_bytes: &[u8]) -> Option<PathBuf> {
    if corrupt_bytes.is_empty() {
        return None;
    }
    let base_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("tachyon.json");
    let corrupt_name = format!("{base_name}.corrupt");
    let corrupt_backup = path.with_file_name(&corrupt_name);
    let _ = crate::crypto_gen::write_file_if_changed(&corrupt_backup, corrupt_bytes);

    let ts = unix_now_u64();
    let rejected_prefix = format!("{base_name}.rejected.");
    let rejected_name = format!("{rejected_prefix}{ts}");
    let rejected_path = path.with_file_name(&rejected_name);
    let _ = crate::crypto_gen::write_file_if_changed(&rejected_path, corrupt_bytes);

    if let Some(parent) = path.parent()
        && let Ok(entries) = std::fs::read_dir(parent)
    {
        let mut rejected_files: Vec<(String, PathBuf)> = entries
            .flatten()
            .filter_map(|e| {
                let fname = e.file_name().to_string_lossy().to_string();
                fname
                    .starts_with(&rejected_prefix)
                    .then(|| (fname, e.path()))
            })
            .collect();
        rejected_files.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, old_path) in rejected_files.into_iter().skip(3) {
            let _ = std::fs::remove_file(old_path);
        }
    }
    Some(rejected_path)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PersistedWebSessionEntry {
    exp: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    user: String,
}

fn web_sessions_path_in(dir: &Path) -> PathBuf {
    dir.join("web-sessions.json")
}

pub(crate) fn load_web_sessions_in(
    dir: &Path,
    now: i64,
) -> (HashMap<String, i64>, HashMap<String, String>) {
    let mut sessions = HashMap::new();
    let mut users = HashMap::new();
    let Ok(raw) = std::fs::read_to_string(web_sessions_path_in(dir)) else {
        return (sessions, users);
    };
    let Ok(parsed) = serde_json::from_str::<HashMap<String, PersistedWebSessionEntry>>(&raw) else {
        return (sessions, users);
    };
    for (token, entry) in parsed {
        if token.is_empty() || entry.exp <= now {
            continue;
        }
        sessions.insert(token.clone(), entry.exp);
        if !entry.user.is_empty() {
            users.insert(token, entry.user);
        }
    }
    (sessions, users)
}

pub(crate) fn persist_web_sessions_in(
    dir: &Path,
    sessions: &HashMap<String, i64>,
    users: &HashMap<String, String>,
    now: i64,
) {
    let path = web_sessions_path_in(dir);
    let mut active: HashMap<&str, PersistedWebSessionEntry> = HashMap::new();
    for (token, &exp) in sessions {
        if token.is_empty() || exp <= now {
            continue;
        }
        active.insert(
            token.as_str(),
            PersistedWebSessionEntry {
                exp,
                user: users.get(token).cloned().unwrap_or_default(),
            },
        );
    }
    if active.is_empty() {
        let _ = std::fs::remove_file(&path);
        return;
    }
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let Ok(bytes) = serde_json::to_vec(&active) else {
        return;
    };
    let tmp_path = dir.join(format!("web-sessions.json.tmp.{}", std::process::id()));
    if std::fs::write(&tmp_path, &bytes).is_err() {
        let _ = std::fs::remove_file(&tmp_path);
        return;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o600));
    }
    if std::fs::rename(&tmp_path, &path).is_err() {
        let _ = std::fs::remove_file(&tmp_path);
    }
}

pub struct AppState {
    pub path: PathBuf,
    pub lkg_path: PathBuf,
    pub data: RwLock<RouterStoreData>,
    pub live: RwLock<LiveTelemetry>,
    /// Session token -> expiry unix timestamp (bounded to `MAX_SESSIONS`).
    pub sessions: RwLock<HashMap<String, i64>>,
    /// Session token -> authenticated username (for `/api/auth/status`).
    pub session_users: RwLock<HashMap<String, String>>,
    /// Random per-daemon runtime token for local CLI IPC forwarding (`X-Tachyon-Local-Token`).
    pub local_ipc_token: String,
    pub dirty: AtomicBool,
    pub last_telemetry_access_ts: PortableAtomicU64,
    pub last_disk_mtime_ns: PortableAtomicU64,
    pub last_disk_fingerprint: std::sync::RwLock<Option<DiskFingerprint>>,
    pub last_disk_sha256: std::sync::RwLock<String>,
    pub store_generation: PortableAtomicU64,
    #[cfg(test)]
    pub ui_dir_override: std::sync::RwLock<Option<PathBuf>>,
}

impl AppState {
    pub fn store_generation(&self) -> u64 {
        self.store_generation.load(Ordering::Acquire)
    }

    pub fn bump_generation(&self) -> u64 {
        self.store_generation.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn touch_telemetry_access(&self) {
        self.last_telemetry_access_ts
            .store(unix_now_u64(), Ordering::Release);
    }

    pub fn is_telemetry_active(&self, now_secs: u64, window_secs: u64) -> bool {
        let last = self.last_telemetry_access_ts.load(Ordering::Acquire);
        last != 0 && now_secs.saturating_sub(last) <= window_secs
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty.load(Ordering::Acquire)
    }

    pub async fn persist_sessions(&self) {
        let (sessions, users) = {
            // Canonical lock order (`sessions` -> `session_users`).
            let s = self.sessions.read().await.clone();
            let u = self.session_users.read().await.clone();
            (s, u)
        };
        #[cfg(not(test))]
        persist_web_sessions_in(&runtime_state_dir(), &sessions, &users, unix_now_secs());
        #[cfg(test)]
        let _ = (sessions, users);
    }

    pub fn refresh_disk_fingerprint(&self) {
        let fp = file_disk_fingerprint(&self.path);
        self.last_disk_mtime_ns
            .store(fp.map_or(0, |f| f.mtime_ns), Ordering::Release);
        if let Ok(mut guard) = self.last_disk_fingerprint.write() {
            *guard = fp;
        }
        if let Some(sha) = file_sha256_hex(&self.path)
            && let Ok(mut guard) = self.last_disk_sha256.write()
        {
            *guard = sha;
        }
    }

    pub fn is_disk_fingerprint_unchanged(&self) -> bool {
        let Some(cur_fp) = file_disk_fingerprint(&self.path) else {
            return false;
        };
        self.last_disk_fingerprint
            .read()
            .ok()
            .and_then(|g| *g)
            .is_some_and(|prev_fp| prev_fp == cur_fp)
    }

    pub fn is_disk_modified_externally(&self) -> bool {
        if !self.path.exists() {
            return false;
        }
        let Some(cur_sha) = file_sha256_hex(&self.path) else {
            return false;
        };
        let prev_sha = self
            .last_disk_sha256
            .read()
            .map(|g| g.clone())
            .unwrap_or_default();
        if prev_sha.is_empty() {
            let cur_mtime = file_mtime_ns(&self.path);
            let prev_mtime = self.last_disk_mtime_ns.load(Ordering::Acquire);
            return prev_mtime != 0 && cur_mtime != prev_mtime;
        }
        cur_sha != prev_sha
    }
}

fn try_load_store_raw_and_parsed(path: &Path) -> anyhow::Result<(String, RouterStoreData, usize)> {
    let raw = std::fs::read_to_string(path)?;
    let (parsed, normalized) = parse_store_from_str_tolerant(&raw)?;
    if normalized > 0 {
        eprintln!(
            "[tachyon] normalized {normalized} duplicate/alias key(s) in {} without losing store changes",
            path.display()
        );
    }
    Ok((raw, parsed, normalized))
}

fn recover_or_load_existing_store(
    path: &Path,
    lkg_path: &Path,
) -> anyhow::Result<(String, RouterStoreData, bool, Option<String>)> {
    match try_load_store_raw_and_parsed(path) {
        Ok((raw, parsed, normalized)) => Ok((raw, parsed, normalized > 0, None)),
        Err(primary_err) => {
            let rejected_path = std::fs::read(path)
                .ok()
                .and_then(|bytes| save_rejected_store_backup(path, &bytes));
            if lkg_path.exists()
                && let Ok((lkg_raw, lkg_parsed, _)) = try_load_store_raw_and_parsed(lkg_path)
            {
                let saved_hint = rejected_path
                    .as_ref()
                    .map(|p| format!("; отвергнутый файл сохранён в {}", p.display()))
                    .unwrap_or_default();
                let warn_msg = format!(
                    "Хранилище {} недоступно или повреждено ({primary_err:#}); выполнен откат на {}{saved_hint}",
                    path.display(),
                    lkg_path.display()
                );
                eprintln!("[tachyon] {warn_msg}");
                return Ok((lkg_raw, lkg_parsed, true, Some(warn_msg)));
            }
            Err(primary_err)
        }
    }
}

pub(crate) fn normalize_loaded_store_data(
    parsed: &mut RouterStoreData,
    raw: &str,
    path: &Path,
) -> bool {
    let raw_val = serde_json::from_str::<serde_json::Value>(raw).ok();
    let raw_has_ipv6_mode = raw_val
        .as_ref()
        .and_then(|v| v.pointer("/settings/ipv6_mode"))
        .and_then(|v| v.as_str())
        .is_some();
    let raw_enable_ipv6 = raw_val
        .as_ref()
        .and_then(|v| v.pointer("/settings/enable_ipv6"))
        .and_then(|v| v.as_bool());
    let mut migrated = false;

    if !raw_has_ipv6_mode && let Some(en) = raw_enable_ipv6 {
        parsed.settings.ipv6_mode = if en {
            "dual_stack".to_string()
        } else {
            "off".to_string()
        };
        migrated = true;
    }
    let norm_ui = normalize_ui_mode(&parsed.settings.ui_mode);
    if norm_ui != parsed.settings.ui_mode {
        parsed.settings.ui_mode = norm_ui;
        migrated = true;
    }
    let norm_auth_mode = normalize_panel_auth_mode(&parsed.settings.panel_auth_mode);
    if norm_auth_mode != parsed.settings.panel_auth_mode {
        parsed.settings.panel_auth_mode = norm_auth_mode;
        migrated = true;
    }
    if ensure_entware_default_panel_auth(&mut parsed.settings) {
        migrated = true;
    }
    let norm_v6 = normalize_ipv6_mode(&parsed.settings.ipv6_mode);
    if norm_v6 != parsed.settings.ipv6_mode {
        parsed.settings.ipv6_mode = norm_v6;
        migrated = true;
    }
    let norm_safe_mins =
        normalize_safe_update_confirm_mins(parsed.settings.safe_update_confirm_mins);
    if norm_safe_mins != parsed.settings.safe_update_confirm_mins {
        parsed.settings.safe_update_confirm_mins = norm_safe_mins;
        migrated = true;
    }
    if parsed.settings.ipv6_mode == "dual_stack" && !parsed.settings.enable_ipv6 {
        parsed.settings.enable_ipv6 = true;
        migrated = true;
    } else if parsed.settings.ipv6_mode == "off" && parsed.settings.enable_ipv6 {
        parsed.settings.enable_ipv6 = false;
        migrated = true;
    }
    let norm_dns = normalize_dns_strategy(&parsed.settings.dns_strategy);
    if norm_dns != parsed.settings.dns_strategy {
        parsed.settings.dns_strategy = norm_dns;
        migrated = true;
    }
    let norm_tcp = normalize_tcp_profile(&parsed.settings.tcp_profile);
    if norm_tcp != parsed.settings.tcp_profile {
        parsed.settings.tcp_profile = norm_tcp;
        migrated = true;
    }
    let safe_cache = sanitize_cache_path(&parsed.settings.cache_path);
    if safe_cache != parsed.settings.cache_path {
        parsed.settings.cache_path = safe_cache;
        migrated = true;
    }
    let norm_log = normalize_core_log_level(&parsed.settings.log_level);
    if norm_log != parsed.settings.log_level {
        parsed.settings.log_level = norm_log.to_string();
        migrated = true;
    }

    // If store still matches the unedited initial template (e.g. a package hook
    // initialized `tachyon.json` before legacy backup/config was restored) and has not
    // yet recorded `legacy_uci_imported_v1`, perform a one-shot UCI import.
    let already_imported = parsed
        .applied_migrations
        .iter()
        .any(|m| m == LEGACY_UCI_IMPORTED_MIGRATION);
    if !already_imported
        && parsed.is_seeded_default_store()
        && (Path::new("/etc/config/tachyon").exists() || Path::new(LEGACY_UCI_BACKUP_PATH).exists())
    {
        let count = parsed.import_legacy_router_files();
        if count > 0 {
            migrated = true;
        }
    }
    if parsed.apply_relax_probe_intervals_v1() {
        migrated = true;
    }
    if parsed.apply_fail_closed_auto_defaults() {
        migrated = true;
    }
    if parsed.apply_selective_tproxy_default_v1() {
        migrated = true;
    }
    if parsed.apply_disable_luci_launcher_auto_open_v1() {
        migrated = true;
    }
    if parsed.apply_ai_lists_1_8() {
        migrated = true;
    }
    if parsed.apply_strip_redundant_composite_parent_domains_v1() {
        migrated = true;
    }
    let sections_json = path.parent().map(|p| p.join("config_sections.json"));
    if parsed.apply_separate_condition_domains_v1(sections_json.as_deref()) {
        migrated = true;
    }
    if parsed.apply_section_condition_operator_default_or_v1_with_json(sections_json.as_deref()) {
        migrated = true;
    }
    if parsed.settings.subscription_engine != "core" {
        parsed.settings.subscription_engine = "core".to_string();
        migrated = true;
    }
    for src in &mut parsed.outbound_sources {
        if src.source_type == "tewfai" && !src.username.is_empty() {
            if src.uuid.is_empty() {
                src.uuid = std::mem::take(&mut src.username);
            } else {
                src.username.clear();
            }
            migrated = true;
        }
        if src.subscription_engine != "core" {
            src.subscription_engine = "core".to_string();
            migrated = true;
        }
        let dec_title = decode_sub_header_value(&src.sub_title);
        if dec_title != src.sub_title {
            src.sub_title = dec_title;
            migrated = true;
        }
        let dec_announce = decode_sub_header_value(&src.sub_announce);
        if dec_announce != src.sub_announce {
            src.sub_announce = dec_announce;
            migrated = true;
        }
    }
    // Strip stale legacy DPI option fields from non-desync sections so they never
    // trigger false section errors or phantom badges in UI.
    for sec in &mut parsed.sections {
        if !matches!(
            sec.connection_type.as_str(),
            "desync" | "zapret" | "zapret2"
        ) && !matches!(sec.action.as_str(), "desync" | "zapret" | "zapret2")
        {
            if !sec.nfqws2_opt.is_empty() {
                sec.nfqws2_opt.clear();
                migrated = true;
            }
            if !sec.nfqws_opt.is_empty() {
                sec.nfqws_opt.clear();
                migrated = true;
            }
            if !sec.byedpi_cmd_opts.is_empty() {
                sec.byedpi_cmd_opts.clear();
                migrated = true;
            }
        }
    }
    migrated
}

pub(crate) fn write_store_json_if_changed(
    path: &Path,
    data: &RouterStoreData,
) -> anyhow::Result<bool> {
    let raw_bytes: Vec<u8> = if is_yaml_store_path(path) {
        let is_known_good = path
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|n| n.contains("known_good"));
        let yaml_text = match std::fs::read_to_string(path) {
            Ok(existing)
                if !is_known_good
                    && !existing.trim().is_empty()
                    && crate::yaml_codec::parse_yaml(&existing)
                        .ok()
                        .and_then(|v| v.as_object().cloned())
                        .is_some_and(|m| {
                            m.contains_key("listeners")
                                || m.contains_key("upstreams")
                                || m.contains_key("routing")
                        }) =>
            {
                let cp_map = build_control_plane_yaml_map(data);
                crate::yaml_codec::patch_yaml_sections(&existing, &cp_map, &[]).unwrap_or_else(
                    |_| {
                        crate::yaml_codec::to_yaml_string(&Value::Object(
                            build_unified_tachyon_yaml_map(data),
                        ))
                    },
                )
            }
            Ok(existing) if !existing.trim().is_empty() => {
                let doc_map = build_unified_tachyon_yaml_map(data);
                crate::yaml_codec::patch_yaml_document(&existing, &doc_map, true)
                    .unwrap_or_else(|_| crate::yaml_codec::to_yaml_string(&Value::Object(doc_map)))
            }
            _ => {
                let doc_map = build_unified_tachyon_yaml_map(data);
                crate::yaml_codec::to_yaml_string(&Value::Object(doc_map))
            }
        };
        yaml_text.into_bytes()
    } else {
        serde_json::to_vec_pretty(data)?
    };

    if crate::platform::is_entware() {
        let written = crate::platform::write_file_if_changed_durable(path, &raw_bytes)?;
        #[cfg(unix)]
        if written {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(written)
    } else {
        let written = crypto_gen::write_bytes_with_mode_if_changed(path, &raw_bytes, 0o600)?;
        #[cfg(unix)]
        if written {
            crate::platform::sync_parent_dir(path);
        }
        Ok(written)
    }
}

impl AppState {
    #[inline(never)]
    fn load_or_create_migrate_legacy(
        path: &Path,
        lkg_path: &Path,
        legacy_json_path: &Path,
        legacy_lkg_path: &Path,
    ) -> anyhow::Result<(Box<RouterStoreData>, Option<String>)> {
        let legacy_raw = std::fs::read_to_string(legacy_json_path)?;
        if let Some(parent) = path.parent() {
            let backup_dir = parent.join("backup-pre-yaml");
            let backup_path = backup_dir.join("tachyon.json");
            let _ = crypto_gen::write_file_if_changed(&backup_path, legacy_raw.as_bytes());
            if legacy_lkg_path.is_file()
                && let Ok(lkg_raw) = std::fs::read(legacy_lkg_path)
            {
                let _ = crypto_gen::write_file_if_changed(
                    backup_dir.join("tachyon.known_good.json"),
                    &lkg_raw,
                );
            }
            if path.is_file()
                && let Ok(prev_yaml) = std::fs::read(path)
            {
                let _ = crypto_gen::write_file_if_changed(
                    backup_dir.join("tachyon.yaml.prev"),
                    &prev_yaml,
                );
                let _ = std::fs::remove_file(path);
            }
        }
        let (mut parsed, _) = parse_store_from_str_tolerant(&legacy_raw)?;
        let _ = normalize_loaded_store_data(&mut parsed, &legacy_raw, path);
        let written_yaml = write_store_json_if_changed(path, &parsed).unwrap_or(false);
        let _ = write_store_json_if_changed(lkg_path, &parsed);
        if path.is_file() && (written_yaml || std::fs::metadata(path).is_ok_and(|m| m.len() > 0)) {
            let _ = std::fs::remove_file(legacy_json_path);
            if legacy_lkg_path.is_file() {
                let _ = std::fs::remove_file(legacy_lkg_path);
            }
        }
        let recovery_warning = Some(format!(
            "Автомиграция {} -> {} (резервная копия сохранена в backup-pre-yaml/tachyon.json)",
            legacy_json_path.display(),
            path.display()
        ));
        Ok((Box::new(parsed), recovery_warning))
    }

    #[inline(never)]
    fn load_or_create_existing(
        path: &Path,
        lkg_path: &Path,
        yaml_mode: bool,
    ) -> anyhow::Result<(Box<RouterStoreData>, Option<String>)> {
        let (raw, mut parsed, needs_rewrite, warn_opt) =
            recover_or_load_existing_store(path, lkg_path)?;
        if yaml_mode {
            hydrate_sub_cache_from_tmpfs(path, &mut parsed);
        }
        let migrated = normalize_loaded_store_data(&mut parsed, &raw, path) || needs_rewrite;
        if migrated {
            let _ = write_store_json_if_changed(path, &parsed);
        }
        Ok((Box::new(parsed), warn_opt))
    }

    #[inline(never)]
    fn load_or_create_legacy_lkg(
        path: &Path,
        lkg_path: &Path,
        legacy_lkg_path: &Path,
    ) -> anyhow::Result<(Box<RouterStoreData>, Option<String>)> {
        let (raw, mut parsed, _, warn_opt) = recover_or_load_existing_store(path, legacy_lkg_path)?;
        hydrate_sub_cache_from_tmpfs(path, &mut parsed);
        let _ = normalize_loaded_store_data(&mut parsed, &raw, path);
        let _ = write_store_json_if_changed(path, &parsed);
        let _ = write_store_json_if_changed(lkg_path, &parsed);
        Ok((Box::new(parsed), warn_opt))
    }

    #[inline(never)]
    fn load_or_create_default(path: &Path) -> Box<RouterStoreData> {
        let default_data = Box::new(RouterStoreData::default());
        let _ = write_store_json_if_changed(path, &default_data);
        default_data
    }

    #[inline(never)]
    fn build_initial_app_state(
        path: PathBuf,
        lkg_path: PathBuf,
        data: Box<RouterStoreData>,
        recovery_warning: Option<String>,
    ) -> Arc<Self> {
        let disk_fp = file_disk_fingerprint(&path);
        let disk_mtime = disk_fp.map_or(0, |f| f.mtime_ns);
        let disk_sha = file_sha256_hex(&path).unwrap_or_default();

        let runtime_ver_path = runtime_state_dir().join("tachyon-core-version");
        let persistent_ver_path = crate::platform::paths()
            .data_dir
            .join("tachyon-core-version");
        let core_ver = std::fs::read_to_string(&runtime_ver_path)
            .or_else(|_| std::fs::read_to_string(&persistent_ver_path))
            .or_else(|_| std::fs::read_to_string("/etc/tachyon/tachyon-core-version"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "0.3.7".to_string());

        let mut live = LiveTelemetry {
            core_version: core_ver,
            lan_devices: crate::sys_info::discover_lan_devices(),
            last_store_recovery_warning: recovery_warning.clone(),
            ..Default::default()
        };
        if let Some(ref warn_msg) = recovery_warning {
            live.push_event("warn", "store", warn_msg);
        }
        live.push_event("info", "store", "Configuration store initialized");

        #[cfg(not(test))]
        let (loaded_sessions, loaded_users) =
            load_web_sessions_in(&runtime_state_dir(), unix_now_secs());
        #[cfg(test)]
        let (loaded_sessions, loaded_users) = (HashMap::new(), HashMap::new());

        Arc::new(Self {
            path,
            lkg_path,
            data: RwLock::new(*data),
            live: RwLock::new(live),
            sessions: RwLock::new(loaded_sessions),
            session_users: RwLock::new(loaded_users),
            local_ipc_token: crypto_gen::generate_alnum(32),
            dirty: AtomicBool::new(false),
            last_telemetry_access_ts: PortableAtomicU64::new(0),
            last_disk_mtime_ns: PortableAtomicU64::new(disk_mtime),
            last_disk_fingerprint: std::sync::RwLock::new(disk_fp),
            last_disk_sha256: std::sync::RwLock::new(disk_sha),
            store_generation: PortableAtomicU64::new(1),
            #[cfg(test)]
            ui_dir_override: std::sync::RwLock::new(None),
        })
    }

    pub fn load_or_create(path: impl AsRef<Path>) -> anyhow::Result<Arc<Self>> {
        Self::load_or_create_impl(path.as_ref())
    }

    #[inline(never)]
    fn load_or_create_impl(path_ref: &Path) -> anyhow::Result<Arc<Self>> {
        let path = path_ref.to_path_buf();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let yaml_mode = is_yaml_store_path(&path);
        let lkg_path = if yaml_mode {
            path.with_file_name("tachyon.known_good.yaml")
        } else {
            path.with_file_name("tachyon.known_good.json")
        };
        let legacy_lkg_path = path.with_file_name("tachyon.known_good.json");
        let legacy_json_path = path.with_file_name("tachyon.json");

        // Live legacy `tachyon.json` always takes precedence over stale `tachyon.known_good.json`
        // (and over an older `tachyon.yaml`, e.g. after a temporary rollback to JSON)
        // when auto-migrating to unified `tachyon.yaml`.
        let should_migrate_legacy = yaml_mode
            && legacy_json_path.try_exists()?
            && (!path.try_exists()? || file_mtime_ns(&legacy_json_path) > file_mtime_ns(&path));
        let (mut data, recovery_warning) = if should_migrate_legacy {
            Self::load_or_create_migrate_legacy(
                &path,
                &lkg_path,
                &legacy_json_path,
                &legacy_lkg_path,
            )?
        } else if path.try_exists()? || lkg_path.try_exists()? {
            Self::load_or_create_existing(&path, &lkg_path, yaml_mode)?
        } else if yaml_mode && legacy_lkg_path.try_exists()? {
            Self::load_or_create_legacy_lkg(&path, &lkg_path, &legacy_lkg_path)?
        } else {
            (Self::load_or_create_default(&path), None)
        };
        if yaml_mode {
            hydrate_sub_cache_from_tmpfs(&path, &mut data);
        }
        crate::keenetic_policy::apply_cached(&mut data, &path);

        Ok(Self::build_initial_app_state(
            path,
            lkg_path,
            data,
            recovery_warning,
        ))
    }

    /// Re-read and validate store JSON from disk (e.g. after an external edit via SSH/script).
    /// Preserves rejected file on error without silently rolling back to `known_good`.
    pub async fn reload_from_disk(&self) -> anyhow::Result<bool> {
        if self.is_disk_fingerprint_unchanged() {
            return Ok(false);
        }
        // Read and publish under the same lock used by in-process store writers.
        let mut current = self.data.write().await;
        if self.is_disk_fingerprint_unchanged() {
            return Ok(false);
        }
        let raw = std::fs::read_to_string(&self.path)?;
        let (mut parsed, normalized) = match parse_store_from_str_tolerant(&raw) {
            Ok(res) => res,
            Err(e) => {
                let _ = save_rejected_store_backup(&self.path, raw.as_bytes());
                anyhow::bail!("Failed to parse {}: {e:#}", self.path.display());
            }
        };
        let migrated = normalize_loaded_store_data(&mut parsed, &raw, &self.path) || normalized > 0;
        if is_yaml_store_path(&self.path) {
            for src in &mut parsed.outbound_sources {
                if src.cached_nodes.is_empty()
                    && let Some(prev_src) = current.outbound_sources.iter().find(|prev| {
                        prev.id == src.id
                            && prev.subscription_urls == src.subscription_urls
                            && !prev.cached_nodes.is_empty()
                    })
                {
                    src.cached_nodes = prev_src.cached_nodes.clone();
                }
            }
        }
        if migrated {
            let _ = write_store_json_if_changed(&self.path, &parsed);
        }
        *current = parsed;
        crate::keenetic_policy::apply_cached(&mut current, &self.path);
        self.dirty.store(false, Ordering::Release);
        self.bump_generation();
        self.refresh_disk_fingerprint();
        drop(current);
        self.live.write().await.push_event(
            "info",
            "store",
            &format!("Reloaded store configuration from {}", self.path.display()),
        );
        Ok(true)
    }

    /// Save current configuration to disk only if bytes changed (NAND flash wear protection).
    pub async fn save(&self) -> anyhow::Result<bool> {
        let d = self.data.read().await;
        self.save_locked(&d)
    }

    /// Persist the store while the caller holds its data lock.
    pub(crate) fn save_locked(&self, data: &RouterStoreData) -> anyhow::Result<bool> {
        let written = write_store_json_if_changed(&self.path, data)?;
        self.dirty.store(false, Ordering::Release);
        if written {
            self.bump_generation();
        }
        self.refresh_disk_fingerprint();
        Ok(written)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_import_legacy_falls_back_to_backup_uci_when_primary_missing() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp_dir =
            std::env::temp_dir().join(format!("tachyon-store-test-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&tmp_dir).expect("create temp test dir");

        let missing_primary = tmp_dir.join("missing.uci");
        let backup_uci = tmp_dir.join("tachyon.uci");
        let uci_content = r#"
config settings 'settings'
	option proxy_mode 'tun'
	option dns_type 'dot'

config outbound_source 'sub_main'
	option name 'MainSub'
	option source_type 'subscription'
	list subscription_urls 'https://example.org/sub.txt'

config section 'Main'
	option label 'Main Section'
	option enabled '1'
	option action 'proxy'
	list outbound_source_refs 'sub_main'

config server 'srv_vless'
	option label 'Router VLESS'
	option protocol 'vless'
	option listen_port '8443'

config telegram 'telegram'
	option enabled '1'
	option bot_token '123456:TESTTOKEN'
	option admin_ids '1001,1002'
	option router_name 'BackupRouter'
	option poll_interval '7'
"#;
        std::fs::write(&backup_uci, uci_content).expect("write backup uci");

        let mut store = RouterStoreData::empty_base();

        let imported = store.import_legacy_router_files_from(&missing_primary, &backup_uci);
        let _ = std::fs::remove_dir_all(&tmp_dir);

        assert!(imported >= 3);
        assert_eq!(store.settings.proxy_mode, "tun");
        assert_eq!(store.settings.dns_type, "dot");
        assert_eq!(store.outbound_sources.len(), 1);
        assert_eq!(store.outbound_sources[0].id, "sub_main");
        assert_eq!(store.sections.len(), 1);
        assert_eq!(store.sections[0].id, "Main");
        assert_eq!(store.sections[0].label, "Main Section");
        #[cfg(feature = "server-inbounds")]
        {
            assert_eq!(store.servers.len(), 1);
            assert_eq!(store.servers[0].id, "srv_vless");
            assert_eq!(store.servers[0].listen_port, 8443);
        }
        #[cfg(feature = "tg-bot")]
        {
            assert!(store.telegram.enabled);
            assert_eq!(store.telegram.bot_token, "123456:TESTTOKEN");
            assert_eq!(store.telegram.admin_ids, vec![1001, 1002]);
            assert_eq!(store.telegram.router_name, "BackupRouter");
            assert_eq!(store.telegram.poll_interval, 7);
        }
    }

    #[test]
    fn test_legacy_migration_comments_subscriptions_and_balancers() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "tachyon-mig-full-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let sub_dir = tmp_dir.join("subscription-cache");
        let _ = std::fs::create_dir_all(&sub_dir);
        let uci_path = tmp_dir.join("tachyon");

        std::fs::write(
            sub_dir.join("aaa111.url"),
            "https://sub.example.test/clouds\n",
        )
        .expect("write url 1");
        std::fs::write(
            sub_dir.join("aaa111.json"),
            serde_json::json!({
                "outbounds": [
                    {
                        "tag": "DE One",
                        "type": "vless",
                        "server": "198.51.100.10",
                        "server_port": 443,
                        "uuid": "11111111-1111-1111-1111-111111111111"
                    },
                    {
                        "tag": "DE One",
                        "type": "vless",
                        "server": "198.51.100.11",
                        "server_port": 443,
                        "uuid": "11111111-1111-1111-1111-111111111112"
                    }
                ]
            })
            .to_string(),
        )
        .expect("write cache 1");
        std::fs::write(
            sub_dir.join("bbb222.url"),
            "https://sub.example.test/soft\n",
        )
        .expect("write url 2");
        std::fs::write(
            sub_dir.join("bbb222.json"),
            serde_json::json!({
                "outbounds": [
                    {
                        "tag": "DE DOUBLE HOPE #10",
                        "type": "vless",
                        "server": "198.51.100.20",
                        "server_port": 443,
                        "uuid": "22222222-2222-2222-2222-222222222222"
                    }
                ]
            })
            .to_string(),
        )
        .expect("write cache 2");

        let uci_content = r#"config settings 'settings'
	option proxy_mode 'tproxy'
	option cache_path '/etc/tachyon-core/cache.db'
	list excluded_ips '192.168.1.99 # livingroom TV'

config outbound_source 'Clouds'
	option type 'subscription'
	option enabled '1'
	option name 'Clouds'
	option url 'https://sub.example.test/clouds'

config outbound_source 'SoftPortal'
	option type 'subscription'
	option enabled '1'
	option name 'SoftPortal'
	option url 'https://sub.example.test/soft'

config urltest
	option tag 'anon_skip'
	option interval '3m'

config balancer 'Stability'
	option type 'urltest'
	option check_interval_jitter '15%'
	option tolerance '80'

config priority_group 'Priority'
	option label 'Priority'

config outbound_group 'Germany'
	option flag_emoji '0'
	list include_outbounds '[Clouds] DE One'
	list include_outbounds 'DE DOUBLE HOPE #10'

config condition 'cond_ByPass'
	option enabled '1'
	option type 'atomic'
	list community_lists 'russia_outside'
	list client_ips '192.168.1.0/24 # LAN net'
	list user_domains 'kimi.ai # AI portal'
	list user_domains 'multiline.example
	'
	list user_subnets '192.168.2.0/24 # secondary subnet'

config section 'ByPass'
	option enabled '1'
	option action 'direct'
	list condition_refs 'cond_ByPass'
	list fully_routed_ips '3e:83:67:22:fe:65'
	list excluded_ips '192.168.1.10 # phone'

config section 'Zapret2'
	option enabled '1'
	option action 'desync'
	option source_type 'desync'
	list dashboard_include_countries 'US'

config schedule 'Nahui'
	option enabled '1'
	option name 'Nahui'
	option action 'block'
	option daily_quota_minutes '60'
"#;
        std::fs::write(&uci_path, uci_content).expect("write uci");

        let mut store = RouterStoreData::default();
        let imported = store.import_legacy_router_files_with_cache(&[uci_path.as_path()], &sub_dir);
        let _ = std::fs::remove_dir_all(&tmp_dir);

        assert!(imported >= 8);
        assert_eq!(store.settings.cache_path, "/tmp/tachyon-core/cache.db");
        assert_eq!(store.settings.excluded_ips, vec!["192.168.1.99"]);

        let clouds = store
            .outbound_sources
            .iter()
            .find(|s| s.id == "Clouds")
            .expect("Clouds source");
        assert_eq!(clouds.cached_nodes.len(), 1, "tag dedup + url matching");
        assert_eq!(clouds.cached_nodes[0].server, "198.51.100.10");

        let soft = store
            .outbound_sources
            .iter()
            .find(|s| s.id == "SoftPortal")
            .expect("SoftPortal source");
        assert_eq!(soft.cached_nodes.len(), 1);
        assert_eq!(soft.cached_nodes[0].server, "198.51.100.20");

        assert!(
            !store.balancers.iter().any(|b| b.id == "anon_skip"),
            "anonymous urltest block must not create duplicate balancer"
        );
        let stability = store
            .balancers
            .iter()
            .find(|b| b.id == "Stability")
            .expect("Stability balancer");
        assert_eq!(stability.check_interval_jitter, 15);
        let priority = store
            .balancers
            .iter()
            .find(|b| b.id == "Priority")
            .expect("Priority balancer");
        assert_eq!(priority.mode, "priority");

        let germany = store
            .outbound_groups
            .iter()
            .find(|g| g.id == "Germany")
            .expect("Germany group");
        assert_eq!(
            germany.include_servers,
            vec!["[Clouds] DE One", "DE DOUBLE HOPE #10"]
        );

        let cond_bp = store
            .conditions
            .iter()
            .find(|c| c.id == "cond_ByPass")
            .expect("cond_ByPass");
        assert_eq!(cond_bp.client_ips, vec!["192.168.1.0/24"]);
        assert_eq!(cond_bp.user_domains, vec!["kimi.ai", "multiline.example"]);
        assert_eq!(cond_bp.user_subnets, vec!["192.168.2.0/24"]);

        let sec_bp = store
            .sections
            .iter()
            .find(|s| s.id == "ByPass")
            .expect("ByPass section");
        assert_eq!(sec_bp.fully_routed_ips, vec!["3e:83:67:22:fe:65"]);
        assert_eq!(sec_bp.excluded_ips, vec!["192.168.1.10"]);

        let zapret2 = store
            .sections
            .iter()
            .find(|s| s.id == "Zapret2")
            .expect("Zapret2 section");
        assert_eq!(zapret2.connection_type, "desync");
        assert!(zapret2.include_countries.is_empty());

        #[cfg(feature = "parental")]
        assert!(store.schedules.iter().any(|s| s.id == "Nahui"));
    }

    #[cfg(feature = "parental")]
    #[test]
    fn test_nftables_excluded_ips_mac_bypass_and_paused_profile() {
        let mut store = RouterStoreData::default();
        store.settings.excluded_ips =
            vec!["192.168.1.99".to_string(), "aa:bb:cc:dd:ee:01".to_string()];
        store.sections.clear();
        store.sections.push(RoutingSection {
            id: "ByPass".to_string(),
            enabled: true,
            label: "ByPass".to_string(),
            action: "direct".to_string(),
            fully_routed_ips: vec!["3e:83:67:22:fe:65".to_string()],
            ..Default::default()
        });
        store.profiles.push(ParentalProfile {
            id: "kid_paused".to_string(),
            enabled: true,
            label: "Paused Kid".to_string(),
            device_ips: vec!["aa:bb:cc:dd:ee:02".to_string()],
            paused_until_unix: i64::MAX,
            ..Default::default()
        });

        let nft = crate::net_stack::compile_nftables_ruleset(&store);
        assert!(nft.contains("ip saddr 192.168.1.99 return"));
        assert!(nft.contains("ether saddr aa:bb:cc:dd:ee:01 return"));
        assert!(nft.contains("ether saddr aa:bb:cc:dd:ee:02 drop"));

        let mac_drop_pos = nft
            .find("ether saddr aa:bb:cc:dd:ee:02 drop")
            .expect("paused MAC drop rule must exist");
        let localv4_pos = nft
            .find("ip daddr @localv4 return")
            .expect("@localv4 return must exist");
        let mac_bypass_pos = nft
            .find("ether saddr 3e:83:67:22:fe:65 return")
            .expect("MAC bypass rule must exist");
        assert!(
            mac_drop_pos < mac_bypass_pos && mac_bypass_pos < localv4_pos,
            "direct section MAC bypass must appear after blocked MAC drops and before @localv4 return"
        );
    }

    #[test]
    fn test_tailscale_validation_predicates_and_probe_relax_migration() {
        assert!(validate_tailscale_network_options("", "", "ts").is_ok());
        assert!(validate_tailscale_network_options("41641", "1280", "ts").is_ok());
        for bad_port in ["0", "70000", "abc"] {
            assert!(
                validate_tailscale_network_options(bad_port, "", "ts").is_err(),
                "port {bad_port} must be rejected"
            );
        }
        for bad_mtu in ["400", "70000", "abc"] {
            assert!(
                validate_tailscale_network_options("", bad_mtu, "ts").is_err(),
                "mtu {bad_mtu} must be rejected"
            );
        }

        let src_default = OutboundSource {
            source_type: "tailscale".to_string(),
            ..Default::default()
        };
        assert!(src_default.is_tailscale());
        assert!(src_default.is_embedded_tailscale());
        assert!(!src_default.is_native_tailscale());

        let src_singbox = OutboundSource {
            source_type: "tailscale".to_string(),
            tailscale_mode: "singbox".to_string(),
            ..Default::default()
        };
        assert!(src_singbox.is_tailscale());
        assert!(src_singbox.is_embedded_tailscale());
        assert!(!src_singbox.is_native_tailscale());

        let src_native = OutboundSource {
            source_type: "tailscale".to_string(),
            tailscale_mode: "native".to_string(),
            ..Default::default()
        };
        assert!(src_native.is_tailscale());
        assert!(!src_native.is_embedded_tailscale());
        assert!(src_native.is_native_tailscale());

        #[cfg(feature = "server-inbounds")]
        {
            let srv_singbox = InboundServer {
                protocol: "tailscale".to_string(),
                tailscale_mode: "singbox".to_string(),
                ..Default::default()
            };
            assert!(srv_singbox.is_tailscale());
            assert!(srv_singbox.is_embedded_tailscale());
            assert!(!srv_singbox.is_native_tailscale());

            let srv_native = InboundServer {
                protocol: "tailscale".to_string(),
                tailscale_mode: "native".to_string(),
                ..Default::default()
            };
            assert!(srv_native.is_tailscale());
            assert!(!srv_native.is_embedded_tailscale());
            assert!(srv_native.is_native_tailscale());
        }

        let sec_singbox = RoutingSection {
            action: "tailscale".to_string(),
            tailscale_mode: "singbox".to_string(),
            ..Default::default()
        };
        assert!(sec_singbox.is_tailscale());
        assert!(sec_singbox.is_embedded_tailscale());
        assert!(!sec_singbox.is_native_tailscale());

        let sec_native = RoutingSection {
            action: "tailscale".to_string(),
            tailscale_mode: "native".to_string(),
            ..Default::default()
        };
        assert!(sec_native.is_tailscale());
        assert!(!sec_native.is_embedded_tailscale());
        assert!(sec_native.is_native_tailscale());

        let mut store = RouterStoreData::default();
        store.applied_migrations.clear();
        store.balancers.clear();
        store.settings.dns_check_interval = "10s".to_string();
        store.settings.ai_proxy_health_interval = 30;
        store.settings.ai_dns_interval = 60;
        store.balancers.push(BalancerConfig {
            id: "bal_1".to_string(),
            name: "Bal 1".to_string(),
            active_check_interval: "5s".to_string(),
            recovery_check_interval: "15s".to_string(),
            urltest_active_check_interval: "10s".to_string(),
            check_interval: 10,
            ..Default::default()
        });

        assert!(store.apply_relax_probe_intervals_v1());
        assert_eq!(store.settings.dns_check_interval, "30s");
        assert_eq!(store.settings.ai_proxy_health_interval, 60);
        assert_eq!(store.settings.ai_dns_interval, 180);
        assert_eq!(store.balancers[0].active_check_interval, "15s");
        assert_eq!(store.balancers[0].recovery_check_interval, "30s");
        assert_eq!(store.balancers[0].urltest_active_check_interval, "30s");
        assert_eq!(store.balancers[0].check_interval, 30);

        // Repeat call must be idempotent and leave manual overrides untouched.
        store.settings.dns_check_interval = "15s".to_string();
        assert!(!store.apply_relax_probe_intervals_v1());
        assert_eq!(store.settings.dns_check_interval, "15s");
    }

    #[test]
    fn test_canonical_ipv6_ui_mode_cache_path_and_nand_guard() {
        assert_eq!(normalize_ui_mode("basic"), "simple");
        assert_eq!(normalize_ui_mode("SIMPLE"), "simple");
        assert_eq!(normalize_ui_mode("advanced"), "advanced");
        assert_eq!(normalize_ui_mode("anything_else"), "simple");

        assert_eq!(normalize_ipv6_mode("dual_stack"), "dual_stack");
        assert_eq!(normalize_ipv6_mode("ipv4_ipv6"), "dual_stack");
        assert_eq!(normalize_ipv6_mode("on"), "dual_stack");
        assert_eq!(normalize_ipv6_mode("full"), "dual_stack");
        assert_eq!(normalize_ipv6_mode("tunnel_over_v4"), "tunnel_over_v4");
        assert_eq!(normalize_ipv6_mode("v6_over_v4"), "tunnel_over_v4");
        assert_eq!(normalize_ipv6_mode("off"), "off");
        assert_eq!(normalize_ipv6_mode("ipv4_only"), "off");
        assert_eq!(normalize_ipv6_mode("ipv4"), "off");
        assert_eq!(normalize_ipv6_mode("unknown"), "auto");

        assert_eq!(normalize_dns_strategy("prefer_ipv6"), "prefer_ipv6");
        assert_eq!(normalize_dns_strategy("ipv6_only"), "ipv6_only");
        assert_eq!(normalize_dns_strategy("bogus"), "prefer_ipv4");

        // NAND protection: never allow flash paths for cache.db
        assert_eq!(
            sanitize_cache_path("/usr/share/tachyon-core/cache.db"),
            "/tmp/tachyon-core/cache.db"
        );
        assert_eq!(
            sanitize_cache_path("/etc/tachyon/cache.db"),
            "/tmp/tachyon-core/cache.db"
        );
        assert_eq!(
            sanitize_cache_path("/var/run/tachyon/cache.db"),
            "/var/run/tachyon/cache.db"
        );
        assert_eq!(
            sanitize_cache_path("/tmp/custom-cache.db"),
            "/tmp/custom-cache.db"
        );

        let mut s = GlobalSettings {
            ipv6_mode: "auto".to_string(),
            ipv6_leak_guard: true,
            enable_ipv6: false,
            dns_strategy: "prefer_ipv6".to_string(),
            ..Default::default()
        };

        let state_guard = resolve_effective_ipv6_state(&s, false);
        assert_eq!(state_guard, EffectiveIpv6State::LeakGuard);
        assert!(!state_guard.is_active());
        assert!(state_guard.is_leak_guard());
        assert_eq!(effective_dns_strategy(&s, state_guard), "ipv4_only");
        assert_eq!(effective_tun_inet6(&s, state_guard), None);

        s.ipv6_leak_guard = false;
        let state_off = resolve_effective_ipv6_state(&s, false);
        assert_eq!(state_off, EffectiveIpv6State::Disabled);
        assert_eq!(effective_dns_strategy(&s, state_off), "ipv4_only");

        let state_full = resolve_effective_ipv6_state(&s, true);
        assert_eq!(state_full, EffectiveIpv6State::Full);
        assert!(state_full.is_active());
        assert_eq!(effective_dns_strategy(&s, state_full), "prefer_ipv6");

        s.ipv6_mode = "tunnel_over_v4".to_string();
        let state_tov4 = resolve_effective_ipv6_state(&s, false);
        assert_eq!(state_tov4, EffectiveIpv6State::TunnelOverV4);
        assert!(state_tov4.is_active());
        assert!(state_tov4.is_tunnel_over_v4());

        // Overlapping tun_inet6 vs fakeip_inet6_range must fall back safely
        s.fakeip_inet6_range = "fc00::/18".to_string();
        s.tun_inet6 = "fc00:1::1/126".to_string();
        let non_overlapping = effective_tun_inet6(&s, state_full).expect("tun_inet6 fallback");
        assert!(!cidr_v6_overlaps(&non_overlapping, "fc00::/18"));

        // NAND write_json_if_changed skips identical rewrites
        let tmp_dir = std::env::temp_dir().join(format!("tachyon_nand_{}", unix_now_secs()));
        let _ = std::fs::create_dir_all(&tmp_dir);
        let test_file = tmp_dir.join("state.json");
        let payload = serde_json::json!({"ok": true, "mode": "simple"});
        assert!(crate::crypto_gen::write_json_if_changed(&test_file, &payload).unwrap());
        assert!(!crate::crypto_gen::write_json_if_changed(&test_file, &payload).unwrap());
        let payload2 = serde_json::json!({"ok": true, "mode": "advanced"});
        assert!(crate::crypto_gen::write_json_if_changed(&test_file, &payload2).unwrap());
        let _ = std::fs::remove_dir_all(&tmp_dir);

        // Migration test via temp store JSON lacking ipv6_mode with ui_mode="basic"
        let mig_dir = std::env::temp_dir().join(format!("tachyon_mig_{}", unix_now_secs()));
        let _ = std::fs::create_dir_all(&mig_dir);
        let store_path = mig_dir.join("store.json");
        let mut legacy_doc = serde_json::to_value(RouterStoreData::default()).unwrap();
        if let Some(st) = legacy_doc
            .get_mut("settings")
            .and_then(|v| v.as_object_mut())
        {
            st.remove("ipv6_mode");
            st.insert("ui_mode".to_string(), serde_json::json!("basic"));
            st.insert("enable_ipv6".to_string(), serde_json::json!(true));
            st.insert(
                "cache_path".to_string(),
                serde_json::json!("/usr/share/tachyon-core/cache.db"),
            );
        }
        std::fs::write(&store_path, legacy_doc.to_string()).unwrap();
        let state = AppState::load_or_create(&store_path).expect("load_or_create");
        let loaded = state.data.blocking_read();
        assert_eq!(loaded.settings.ui_mode, "simple");
        assert_eq!(loaded.settings.ipv6_mode, "dual_stack");
        assert_eq!(loaded.settings.cache_path, "/tmp/tachyon-core/cache.db");
        drop(loaded);
        let _ = std::fs::remove_dir_all(&mig_dir);
    }

    #[test]
    fn test_ip_cidr_and_zone_helpers() {
        assert_eq!(parse_ipv4_cidr("192.168.1.55/24"), Some((0xC0A8_0100, 24)));
        assert_eq!(parse_ipv4_cidr("10.0.0.1"), Some((0x0A00_0001, 32)));
        assert_eq!(parse_ipv4_cidr("0.0.0.0/0"), Some((0, 0)));
        assert_eq!(parse_ipv4_cidr("192.168.1.0/33"), None);
        assert_eq!(parse_ipv4_cidr("192.168.1.0/+24"), None);
        assert_eq!(parse_ipv4_cidr(""), None);

        assert!(cidr_v4_overlaps("172.19.0.1/30", "172.19.0.0/24"));
        assert!(cidrs_overlap("198.18.0.0/15", "198.19.0.1/30"));
        assert!(!cidrs_overlap("172.19.0.1/30", "198.18.0.0/15"));
        assert!(cidrs_overlap("fc00::/18", "fc00:100::1/126"));
        assert!(!cidrs_overlap("fc00::/18", "fdfe:dcba:9876::1/126"));
        assert!(!cidrs_overlap("198.18.0.0/15", "fc00::/18"));
        assert!(cidrs_overlap("2001:2::/48", "2001:2:0:1::1/126"));
        assert!(!cidrs_overlap("2001:2::/48", "fdfe:dcba:9876::1/126"));
        assert!(!cidrs_overlap("2001:2::/48", "fc00::/7"));
        assert!(!cidrs_overlap("2001:2::/48", "2001:db8::/32"));

        assert_eq!(
            GlobalSettings::default().fakeip_inet6_range,
            DEFAULT_FAKEIP_V6
        );
        let mut legacy_val = serde_json::to_value(GlobalSettings::default()).unwrap();
        legacy_val["fakeip_inet6_range"] = serde_json::json!(LEGACY_FAKEIP_V6);
        let legacy: GlobalSettings = serde_json::from_value(legacy_val).unwrap();
        assert_eq!(legacy.fakeip_inet6_range, LEGACY_FAKEIP_V6);

        let mut omitted_val = serde_json::to_value(GlobalSettings::default()).unwrap();
        omitted_val
            .as_object_mut()
            .unwrap()
            .remove("fakeip_inet6_range");
        let omitted: GlobalSettings = serde_json::from_value(omitted_val).unwrap();
        assert_eq!(omitted.fakeip_inet6_range, DEFAULT_FAKEIP_V6);

        assert_eq!(
            mask_cidr("192.168.1.99/24").as_deref(),
            Some("192.168.1.0/24")
        );
        assert_eq!(mask_cidr("10.0.0.1").as_deref(), Some("10.0.0.1/32"));
        assert_eq!(
            mask_cidr("2001:0db8:0000::1/32").as_deref(),
            Some("2001:db8::/32")
        );
        assert_eq!(mask_cidr("::1/0").as_deref(), Some("::/0"));
        assert_eq!(mask_cidr("not-a-cidr"), None);

        assert!(valid_ip_with_zone("192.168.1.1"));
        assert!(valid_ip_with_zone("2001:db8::1"));
        assert!(valid_ip_with_zone("fe80::1%eth0"));
        assert!(valid_ip_with_zone("fe80::1%br-lan.10"));
        assert!(!valid_ip_with_zone("192.168.1.1%eth0"));
        assert!(!valid_ip_with_zone("fe80::1%"));
        assert!(!valid_ip_with_zone("fe80::1%bad zone"));
        assert!(!valid_ip_with_zone("fe80::1/64"));
        assert!(!valid_ip_with_zone(""));

        assert!(ip_in_cidr("192.168.1.42", "192.168.1.0/24"));
        assert!(!ip_in_cidr("192.168.2.42", "192.168.1.0/24"));
        assert!(ip_in_cidr("2001:db8:abcd::5", "2001:db8::/32"));
        assert!(ip_in_cidr("fe80::1%eth0", "fe80::/10"));
        assert!(!ip_in_cidr("fe80::1%bad zone", "fe80::/10"));
        assert!(!ip_in_cidr("192.168.1.1", "fe80::/10"));
    }

    #[test]
    fn test_wan6_cache_file_skips_identical_probe_results() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon-wan6-cache-{}-{}",
            std::process::id(),
            unix_now_secs()
        ));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let path = dir.join("ipv6-state.json");

        let mut first = RuntimeIpv6Cache {
            wan6_available: true,
            wan_ipv6: vec!["2001:db8::5".to_string()],
            lan_ipv6: vec!["2001:db8:1::1".to_string()],
            wan6_prefixes: vec!["2001:db8:1::/64".to_string()],
            updated_at: 1_700_000_000,
        };
        persist_wan6_runtime_cache(&path, &mut first);
        let stored = std::fs::read_to_string(&path).expect("state written");

        let mut second = RuntimeIpv6Cache {
            updated_at: 1_700_000_015,
            ..first.clone()
        };
        persist_wan6_runtime_cache(&path, &mut second);
        assert_eq!(second.updated_at, 1_700_000_000, "timestamp is kept");
        assert_eq!(
            std::fs::read_to_string(&path).expect("state readable"),
            stored,
            "identical probe results must not rewrite the state file"
        );

        let mut changed = RuntimeIpv6Cache {
            wan6_prefixes: vec!["2001:db8:2::/64".to_string()],
            updated_at: 1_700_000_030,
            ..second.clone()
        };
        persist_wan6_runtime_cache(&path, &mut changed);
        assert_eq!(changed.updated_at, 1_700_000_030);
        assert_ne!(
            std::fs::read_to_string(&path).expect("state readable"),
            stored,
            "changed addresses must be persisted"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_guest_mode_defaults_and_uci_import() {
        #[cfg(feature = "parental")]
        {
            let gm = GuestModeConfig::default();
            assert_eq!(gm.mode, "selected");
            assert!(gm.isolate_lan);
            assert!(gm.block_router_admin);
            assert!(gm.allow_proxy);

            let deser: GuestModeConfig =
                serde_json::from_str("{}").expect("empty GuestModeConfig JSON");
            assert!(deser.isolate_lan);
            assert!(deser.block_router_admin);
            assert!(deser.allow_proxy);
        }

        let rt_empty: RuntimeIpv6Cache =
            serde_json::from_str("{}").expect("empty RuntimeIpv6Cache JSON");
        assert!(!rt_empty.wan6_available);
        assert!(rt_empty.wan_ipv6.is_empty());
        let rt_partial: RuntimeIpv6Cache = serde_json::from_str(r#"{"wan6_available":true}"#)
            .expect("partial RuntimeIpv6Cache JSON");
        assert!(rt_partial.wan6_available);
        assert_eq!(rt_partial.updated_at, 0);

        let uci_explicit = r#"
config guest_mode 'guest'
    option enabled '1'
    option mode 'all'
    option allow_proxy '0'

config section 'sec_v6'
    option label 'Dual Section'
    option connection_type 'direct'
    option ipv6_support 'auto'
"#;
        let blocks = parse_legacy_uci_blocks(uci_explicit);
        let mut store = RouterStoreData::empty_base();
        store.import_from_blocks_with_cache(&blocks, Path::new("/nonexistent"));
        #[cfg(feature = "parental")]
        {
            assert!(!store.guest_mode.allow_proxy);
            assert_eq!(store.guest_mode.mode, "all");
        }
        assert_eq!(store.sections.len(), 1);
        assert_eq!(store.sections[0].ipv6_support, "auto");

        #[cfg(feature = "parental")]
        {
            let uci_omitted = r#"
config guest_mode 'guest'
    option enabled '1'
"#;
            store.import_from_blocks_with_cache(
                &parse_legacy_uci_blocks(uci_omitted),
                Path::new("/nonexistent"),
            );
            assert!(store.guest_mode.allow_proxy);
        }
    }

    #[test]
    fn test_deduplicate_cloned_conditions_and_token_boundaries() {
        let base_cond = TrafficCondition {
            id: "cond_media".to_string(),
            enabled: true,
            name: "Media Rules".to_string(),
            condition_type: "atomic".to_string(),
            user_domains: vec!["youtube.com".to_string(), "googlevideo.com".to_string()],
            community_subnets: true,
            ..Default::default()
        };

        let mut conditions = vec![base_cond];
        for i in 1..=50 {
            let id = if i == 1 {
                "cond_media_copy".to_string()
            } else if i <= 15 {
                format!("cond_media_copy_{i}")
            } else if i <= 30 {
                format!("cond_media_{i}")
            } else {
                format!("cond_media_copy{i}")
            };
            conditions.push(TrafficCondition {
                id,
                enabled: true,
                name: format!("Clone {i}"),
                condition_type: "atomic".to_string(),
                user_domains: vec!["googlevideo.com\nyoutube.com".to_string()],
                community_subnets: true,
                ..Default::default()
            });
        }

        // Different ID family but matching "<X> Rules" name and identical signature
        conditions.push(TrafficCondition {
            id: "cond_z_99".to_string(),
            enabled: true,
            name: "Media Rules".to_string(),
            condition_type: "atomic".to_string(),
            user_domains: vec!["youtube.com".to_string(), "googlevideo.com".to_string()],
            community_subnets: true,
            ..Default::default()
        });

        // Distinct rule content under clone-like ID must survive
        conditions.push(TrafficCondition {
            id: "cond_media_diff".to_string(),
            enabled: true,
            name: "Media Diff".to_string(),
            condition_type: "atomic".to_string(),
            user_domains: vec!["youtube.com".to_string(), "vimeo.com".to_string()],
            community_subnets: true,
            ..Default::default()
        });

        // Token-boundary trap: `cond_media_copy_extra` starts with `cond_media_copy`
        conditions.push(TrafficCondition {
            id: "cond_media_copy_extra".to_string(),
            enabled: true,
            name: "Extra Stream".to_string(),
            condition_type: "atomic".to_string(),
            user_domains: vec!["twitch.tv".to_string()],
            community_subnets: true,
            ..Default::default()
        });

        // Disabled variant and differing `community_subnets` must not collapse
        conditions.push(TrafficCondition {
            id: "cond_media_copy_200".to_string(),
            enabled: false,
            name: "Disabled Copy".to_string(),
            condition_type: "atomic".to_string(),
            user_domains: vec!["youtube.com".to_string(), "googlevideo.com".to_string()],
            community_subnets: true,
            ..Default::default()
        });
        conditions.push(TrafficCondition {
            id: "cond_media_copy_201".to_string(),
            enabled: true,
            name: "No Subnets".to_string(),
            condition_type: "atomic".to_string(),
            user_domains: vec!["youtube.com".to_string(), "googlevideo.com".to_string()],
            community_subnets: false,
            ..Default::default()
        });

        // Composite conditions must never be collapsed even with identical children
        for comp_id in ["cond_comp_1", "cond_comp_2"] {
            conditions.push(TrafficCondition {
                id: comp_id.to_string(),
                enabled: true,
                name: comp_id.to_string(),
                condition_type: "all".to_string(),
                children: vec![
                    "cond_media_copy_2".to_string(),
                    "cond_media_copy_extra".to_string(),
                    "cond_media_copy".to_string(),
                ],
                expression: "cond_media_copy && (cond_media_copy_extra || !cond_media_copy_2)"
                    .to_string(),
                ..Default::default()
            });
        }

        let mut store = RouterStoreData {
            sections: vec![RoutingSection {
                id: "sec_1".to_string(),
                enabled: true,
                label: "Main".to_string(),
                connection_type: "proxy".to_string(),
                condition_refs: vec![
                    "cond_media_copy".to_string(),
                    "cond_z_99".to_string(),
                    "cond_media_copy_extra".to_string(),
                ],
                condition_expression: "cond_media_copy || cond_media_copy_extra && !cond_z_99"
                    .to_string(),
                ..Default::default()
            }],
            conditions,
            ..RouterStoreData::empty_base()
        };

        let removed = store.deduplicate_cloned_conditions();
        assert_eq!(removed, 51);
        assert!(store.conditions.iter().any(|c| c.id == "cond_media"));
        assert!(store.conditions.iter().any(|c| c.id == "cond_media_diff"));
        assert!(
            store
                .conditions
                .iter()
                .any(|c| c.id == "cond_media_copy_extra")
        );
        assert!(
            store
                .conditions
                .iter()
                .any(|c| c.id == "cond_media_copy_200")
        );
        assert!(
            store
                .conditions
                .iter()
                .any(|c| c.id == "cond_media_copy_201")
        );
        assert!(store.conditions.iter().any(|c| c.id == "cond_comp_1"));
        assert!(store.conditions.iter().any(|c| c.id == "cond_comp_2"));

        assert_eq!(
            store.sections[0].condition_refs,
            vec!["cond_media", "cond_media_copy_extra"]
        );
        assert_eq!(
            store.sections[0].condition_expression,
            "cond_media || cond_media_copy_extra && !cond_media"
        );

        let comp1 = store
            .conditions
            .iter()
            .find(|c| c.id == "cond_comp_1")
            .unwrap();
        assert_eq!(comp1.children, vec!["cond_media", "cond_media_copy_extra"]);
        assert_eq!(
            comp1.expression,
            "cond_media && (cond_media_copy_extra || !cond_media)"
        );

        assert_eq!(store.deduplicate_cloned_conditions(), 0);
    }

    #[test]
    fn test_normalize_tcp_profile_and_ai_lists_1_8_migration() {
        assert_eq!(normalize_tcp_profile("low_latency"), "");
        assert_eq!(normalize_tcp_profile("throughput"), "");
        assert_eq!(normalize_tcp_profile("conservative"), "");
        assert_eq!(normalize_tcp_profile("Windows"), "windows");
        assert_eq!(normalize_tcp_profile("default"), "default");

        let mut store = RouterStoreData {
            sections: vec![
                RoutingSection {
                    id: "sec_proxy".to_string(),
                    enabled: true,
                    action: "proxy".to_string(),
                    condition_refs: vec!["cond_a".to_string(), "cond_b".to_string()],
                    ..Default::default()
                },
                RoutingSection {
                    id: "sec_direct".to_string(),
                    enabled: true,
                    action: "direct".to_string(),
                    condition_refs: vec!["cond_direct".to_string()],
                    ..Default::default()
                },
            ],
            conditions: vec![
                TrafficCondition {
                    id: "cond_a".to_string(),
                    enabled: true,
                    condition_type: "atomic".to_string(),
                    community_lists: vec!["openai".to_string(), "anthropic".to_string()],
                    ..Default::default()
                },
                TrafficCondition {
                    id: "cond_b".to_string(),
                    enabled: true,
                    condition_type: "atomic".to_string(),
                    community_lists: vec!["ai_all".to_string(), "google_ai".to_string()],
                    ..Default::default()
                },
                TrafficCondition {
                    id: "cond_direct".to_string(),
                    enabled: true,
                    condition_type: "atomic".to_string(),
                    community_lists: vec!["openai".to_string(), "google_ai".to_string()],
                    ..Default::default()
                },
            ],
            applied_migrations: Vec::new(),
            ..Default::default()
        };

        assert!(store.apply_ai_lists_1_8());
        let cond_a = store.conditions.iter().find(|c| c.id == "cond_a").unwrap();
        assert!(cond_a.community_lists.iter().any(|x| x == "qwen"));
        assert!(cond_a.community_lists.iter().any(|x| x == "kimi"));

        let cond_b = store.conditions.iter().find(|c| c.id == "cond_b").unwrap();
        assert!(
            cond_b
                .community_lists
                .iter()
                .any(|x| x == "google_services")
        );

        // Non-proxy condition must remain untouched
        let cond_direct = store
            .conditions
            .iter()
            .find(|c| c.id == "cond_direct")
            .unwrap();
        assert!(!cond_direct.community_lists.iter().any(|x| x == "qwen"));
        assert!(!cond_direct.community_lists.iter().any(|x| x == "kimi"));

        // Repeat call must be idempotent
        assert!(!store.apply_ai_lists_1_8());

        // Split case: ai_all and google_ai in separate proxy-only conditions
        let mut split_store = RouterStoreData {
            sections: vec![RoutingSection {
                id: "sec_proxy".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                condition_refs: vec!["c_all".to_string(), "c_google".to_string()],
                ..Default::default()
            }],
            conditions: vec![
                TrafficCondition {
                    id: "c_all".to_string(),
                    enabled: true,
                    condition_type: "atomic".to_string(),
                    community_lists: vec!["ai_all".to_string()],
                    ..Default::default()
                },
                TrafficCondition {
                    id: "c_google".to_string(),
                    enabled: true,
                    condition_type: "atomic".to_string(),
                    community_lists: vec!["google_ai".to_string()],
                    ..Default::default()
                },
            ],
            applied_migrations: Vec::new(),
            ..Default::default()
        };
        assert!(split_store.apply_ai_lists_1_8());
        let c_google = split_store
            .conditions
            .iter()
            .find(|c| c.id == "c_google")
            .unwrap();
        assert!(
            c_google
                .community_lists
                .iter()
                .any(|x| x == "google_services")
        );
    }

    #[test]
    fn test_portable_and_fallback_atomic_u64() {
        let p = PortableAtomicU64::default();
        assert_eq!(p.load(Ordering::Acquire), 0);
        p.store(42, Ordering::Release);
        assert_eq!(p.load(Ordering::Acquire), 42);
        assert_eq!(p.fetch_add(8, Ordering::AcqRel), 42);
        assert_eq!(p.load(Ordering::Acquire), 50);

        let fb = FallbackAtomicU64::new(u64::MAX - 1);
        assert_eq!(fb.load(Ordering::Acquire), u64::MAX - 1);
        assert_eq!(fb.fetch_add(1, Ordering::AcqRel), u64::MAX - 1);
        assert_eq!(fb.load(Ordering::Acquire), u64::MAX);
        assert_eq!(fb.fetch_add(2, Ordering::AcqRel), u64::MAX);
        assert_eq!(fb.load(Ordering::Acquire), 1);
        fb.store(99, Ordering::Release);
        assert_eq!(fb.load(Ordering::Acquire), 99);
    }

    #[cfg(unix)]
    #[test]
    fn test_store_write_preserves_private_mode_and_skips_identical_bytes() {
        use std::os::unix::fs::MetadataExt;

        let dir = std::env::temp_dir().join(format!(
            "tachyon-store-write-{}-{}",
            std::process::id(),
            crate::crypto_gen::generate_hex(4)
        ));
        let path = dir.join("tachyon.json");
        let mut data = RouterStoreData::default();
        assert!(write_store_json_if_changed(&path, &data).expect("initial write"));
        let original = std::fs::metadata(&path).expect("metadata");
        assert_eq!(original.mode() & 0o777, 0o600);
        assert!(!write_store_json_if_changed(&path, &data).expect("identical write"));
        assert_eq!(std::fs::metadata(&path).unwrap().ino(), original.ino());

        assert_ne!(data.settings.log_level, "info");
        data.settings.log_level = "info".into();
        assert!(write_store_json_if_changed(&path, &data).expect("changed write"));
        let actual: RouterStoreData =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).expect("read store");
        assert_eq!(actual.settings.log_level, "info");
        assert_eq!(std::fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
        std::fs::remove_dir_all(dir).expect("clean test files");
    }

    #[test]
    fn test_legacy_uci_import_marks_migration_and_does_not_overwrite_edits() {
        let mut seeded = RouterStoreData {
            settings: GlobalSettings::default(),
            ..Default::default()
        };
        seeded.sections.clear();
        seeded.outbound_sources.clear();
        seeded.conditions.clear();
        seeded.balancers.clear();
        seeded.seed_defaults();
        assert!(seeded.is_seeded_default_store());

        // Deleting default entries or editing user 1-section setup must not look like unedited seed
        let mut user_single_section = seeded.clone();
        user_single_section.sections[0].id = "custom_main".to_string();
        assert!(!user_single_section.is_seeded_default_store());

        let tmp = std::env::temp_dir().join(format!(
            "tachyon_legacy_import_marker_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let uci_path = tmp.join("tachyon.uci");
        let missing_primary = tmp.join("missing.uci");

        std::fs::write(
            &uci_path,
            r#"
config settings 'settings'
        option proxy_mode 'tproxy'
        option show_tab_sections '0'
        option show_tab_servers '0'
        option show_tab_profiles '0'

config condition 'cond_refilter'
        option name 'Refilter Subnets'
        list rule_set_with_subnets 'refilter'

config section 'sec_user'
        option label 'User Proxy'
        option action 'proxy'
        list rule_set_with_subnets 'telegram'
"#,
        )
        .unwrap();

        let mut store = RouterStoreData {
            settings: GlobalSettings::default(),
            ..Default::default()
        };
        let imported = store.import_legacy_router_files_from(&missing_primary, &uci_path);
        assert!(imported >= 3);
        assert!(
            store
                .applied_migrations
                .iter()
                .any(|m| m == LEGACY_UCI_IMPORTED_MIGRATION),
            "legacy import must set {LEGACY_UCI_IMPORTED_MIGRATION} marker"
        );
        assert!(!store.settings.show_tab_section);
        assert!(!store.settings.show_tab_server);
        assert!(!store.settings.show_tab_profile);
        let cond = store
            .conditions
            .iter()
            .find(|c| c.id == "cond_refilter")
            .unwrap();
        assert_eq!(cond.rule_set_with_subnets, vec!["refilter".to_string()]);
        let sec = store.sections.iter().find(|s| s.id == "sec_user").unwrap();
        assert_eq!(sec.rule_set_with_subnets, vec!["telegram".to_string()]);
        assert!(!store.is_seeded_default_store());

        // Subsequent Web UI JSON sections sync must preserve the legacy import marker
        let mut json_sec = serde_json::Map::new();
        json_sec.insert(
            "settings".to_string(),
            serde_json::json!({
                ".type": "settings",
                ".name": "settings",
                ".index": 0,
                "proxy_mode": "tun"
            }),
        );
        store.import_from_json_sections(&json_sec);
        assert!(
            store
                .applied_migrations
                .iter()
                .any(|m| m == LEGACY_UCI_IMPORTED_MIGRATION)
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_show_tab_options_prefer_plural_over_legacy_singular() {
        let sections = serde_json::json!({
            "settings": {
                ".type": "settings",
                ".name": "settings",
                ".index": 0,
                "show_tab_servers": "1",
                "show_tab_server": "0",
                "show_tab_profiles": "1",
                "show_tab_profile": "0",
                "show_tab_parental": "1",
                "show_tab_schedule": "0"
            }
        });
        let mut store = RouterStoreData::default();
        store.import_from_json_sections(sections.as_object().unwrap());
        assert!(store.settings.show_tab_server);
        assert!(store.settings.show_tab_profile);
        assert!(store.settings.show_tab_schedule);

        // Export writes only the canonical plural option, so the core stops
        // recreating a stale legacy value next to the settings page's one.
        let exported = sync_store_to_json_sections(&store, Some(&sections));
        let settings = exported
            .get("settings")
            .and_then(Value::as_object)
            .expect("settings section");
        assert_eq!(
            settings.get("show_tab_servers").and_then(Value::as_str),
            Some("1")
        );
        assert_eq!(
            settings.get("show_tab_profiles").and_then(Value::as_str),
            Some("1")
        );
        assert_eq!(
            settings.get("show_tab_parental").and_then(Value::as_str),
            Some("1")
        );
        assert!(settings.get("show_tab_server").is_none());
        assert!(settings.get("show_tab_profile").is_none());
        assert!(settings.get("show_tab_schedule").is_none());

        // Singular-only configs (older builds) keep working.
        let mut legacy = RouterStoreData::default();
        legacy.import_from_json_sections(
            serde_json::json!({
                "settings": {
                    ".type": "settings",
                    ".name": "settings",
                    ".index": 0,
                    "show_tab_server": "0",
                    "show_tab_profile": "0",
                    "show_tab_schedule": "0"
                }
            })
            .as_object()
            .unwrap(),
        );
        assert!(!legacy.settings.show_tab_server);
        assert!(!legacy.settings.show_tab_profile);
        assert!(!legacy.settings.show_tab_schedule);

        // An explicit plural "0" wins over a stale singular "1".
        let mut disabled = RouterStoreData::default();
        disabled.import_from_json_sections(
            serde_json::json!({
                "settings": {
                    ".type": "settings",
                    ".name": "settings",
                    ".index": 0,
                    "show_tab_servers": "0",
                    "show_tab_server": "1"
                }
            })
            .as_object()
            .unwrap(),
        );
        assert!(!disabled.settings.show_tab_server);
    }

    #[test]
    fn test_uci_migration_protocol_specific_source_and_section_fallback_fields() {
        let uci = r#"
config outbound_source 'src_mieru_DeluxHost_Miery'
	option name 'DeluxHost Miery'
	option enabled '1'
	option source_type 'mieru'
	option mieru_server '198.51.100.10'
	option mieru_server_port '2012-2022'
	option mieru_username 'm_user'
	option mieru_password 'm_pass'
	option mieru_transport 'TCP'

config outbound_source 'src_tewfai_DeluxHost2_TewFai'
	option name 'DeluxHost2 TewFai'
	option enabled '1'
	option source_type 'tewfai'
	option tewfai_server 'tw.example.org'
	option tewfai_port '8443'
	option tewfai_uuid '11111111-2222-3333-4444-555555555555'
	list tewfai_transport 'raw_tls'
	option tewfai_inner_cipher 'aes-256-gcm'
	option tewfai_morph_profile 'video'
	option tewfai_desync_enabled '1'

config outbound_source 'src_trusttunnel_TrustTunnel'
	option name 'TrustTunnel'
	option enabled '1'
	option source_type 'trusttunnel'
	option trusttunnel_server 'tt.example.org'
	option trusttunnel_port '443'
	option trusttunnel_sni 'cdn.example.org'
	option trusttunnel_quic '1'

config outbound_source 'src_naive_DeluxHost_Naive'
	option name 'DeluxHost Naive'
	option enabled '1'
	option source_type 'naive'
	option naive_server 'nv.example.org'
	option naive_server_port '443'
	option naive_username 'nv_user'
	option naive_password 'nv_pass'
	option naive_uot '1'

config outbound_source 'src_awg_Servitro_AWG'
	option name 'Servitro AWG'
	option enabled '1'
	option source_type 'awg'
	option awg_server_address '203.0.113.55'
	option awg_server_port '51820'
	option awg_private_key 'PRIVKEY'
	option awg_peer_public_key 'PUBKEY'
	option awg_address '10.9.0.2/32'

config section 'Main'
	option enabled '1'
	option action 'connection'
	list outbound_source_refs 'src_trusttunnel_TrustTunnel'
	list outbound_source_refs 'src_mieru_DeluxHost_Miery'
	option trusttunnel_username 'tt_sec_user'
	option trusttunnel_password 'tt_sec_pass'

config section 'sec_tt_only'
	option enabled '1'
	option action 'connection'
	list outbound_source_refs 'src_trusttunnel_Only'
	option username 'single_user'
	option password 'single_pass'

config outbound_source 'src_trusttunnel_Only'
	option enabled '1'
	option source_type 'trusttunnel'
	option trusttunnel_server 'tt2.example.org'
"#;
        let mut store = RouterStoreData::default();
        let blocks = parse_legacy_uci_blocks(uci);
        store.import_from_blocks_with_cache(&blocks, std::path::Path::new("/nonexistent-cache"));

        let mieru = store
            .outbound_sources
            .iter()
            .find(|s| s.id == "src_mieru_DeluxHost_Miery")
            .expect("mieru source imported");
        assert_eq!(mieru.server, "198.51.100.10");
        assert_eq!(mieru.server_port, 0);
        assert_eq!(mieru.server_ports, vec!["2012-2022"]);
        assert_eq!(mieru.username, "m_user");
        assert_eq!(mieru.password, "m_pass");
        assert_eq!(mieru.mieru_transport, "TCP");

        let tewfai = store
            .outbound_sources
            .iter()
            .find(|s| s.id == "src_tewfai_DeluxHost2_TewFai")
            .expect("tewfai source imported");
        assert_eq!(tewfai.server, "tw.example.org");
        assert_eq!(tewfai.server_port, 8443);
        assert_eq!(tewfai.uuid, "11111111-2222-3333-4444-555555555555");
        assert_eq!(tewfai.tewfai_transport, "raw_tls");
        assert_eq!(tewfai.tewfai_inner_cipher, "aes-256-gcm");
        assert_eq!(tewfai.tewfai_morph_profile, "video");
        assert!(tewfai.tewfai_desync_enabled);

        let tt = store
            .outbound_sources
            .iter()
            .find(|s| s.id == "src_trusttunnel_TrustTunnel")
            .expect("trusttunnel source imported");
        assert_eq!(tt.server, "tt.example.org");
        assert_eq!(tt.server_port, 443);
        assert_eq!(tt.tls_sni, "cdn.example.org");
        assert_eq!(tt.username, "tt_sec_user");
        assert_eq!(tt.password, "tt_sec_pass");
        assert!(tt.trusttunnel_quic);

        let naive = store
            .outbound_sources
            .iter()
            .find(|s| s.id == "src_naive_DeluxHost_Naive")
            .expect("naive source imported");
        assert_eq!(naive.server, "nv.example.org");
        assert_eq!(naive.server_port, 443);
        assert_eq!(naive.username, "nv_user");
        assert_eq!(naive.password, "nv_pass");
        assert!(naive.naive_udp_over_tcp);

        let awg = store
            .outbound_sources
            .iter()
            .find(|s| s.id == "src_awg_Servitro_AWG")
            .expect("awg source imported");
        assert_eq!(awg.wg_endpoint, "203.0.113.55:51820");
        assert_eq!(awg.wg_private_key, "PRIVKEY");
        assert_eq!(awg.wg_peer_public_key, "PUBKEY");
        assert_eq!(awg.wg_local_address, "10.9.0.2/32");

        let tt_only = store
            .outbound_sources
            .iter()
            .find(|s| s.id == "src_trusttunnel_Only")
            .expect("single-ref section fallback");
        assert_eq!(tt_only.server, "tt2.example.org");
        assert_eq!(tt_only.username, "single_user");
        assert_eq!(tt_only.password, "single_pass");
    }

    #[test]
    fn test_tewfai_legacy_username_migrates_to_uuid_and_clears_username() {
        let uci = r#"
config outbound_source 'src_DeluxHost2_TewFai'
	option name 'DeluxHost2 TewFai'
	option enabled '1'
	option source_type 'tewfai'
	option server 'tw2.example.org'
	option server_port '8443'
	option username 'aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee'
	option password 'secret-psk'
"#;
        let blocks = parse_legacy_uci_blocks(uci);
        let mut store = RouterStoreData::default();
        store.import_from_blocks_with_cache(&blocks, Path::new("/nonexistent"));
        let tw = store
            .outbound_sources
            .iter()
            .find(|s| s.id == "src_DeluxHost2_TewFai")
            .expect("tewfai source imported");
        assert_eq!(tw.uuid, "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee");
        assert!(tw.username.is_empty(), "tewfai must not keep username");
        assert_eq!(tw.password, "secret-psk");

        // Also verify AppState::load_or_create auto-repairs pre-existing tachyon.json with username on tewfai
        let dir = std::env::temp_dir().join(format!("tachyon-tewfai-norm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store_path = dir.join("tachyon.json");
        let mut broken = RouterStoreData::default();
        broken.outbound_sources.push(OutboundSource {
            id: "src_DeluxHost2_TewFai".to_string(),
            enabled: true,
            source_type: "tewfai".to_string(),
            server: "tw2.example.org".to_string(),
            server_port: 8443,
            username: "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee".to_string(),
            password: "secret-psk".to_string(),
            ..Default::default()
        });
        std::fs::write(&store_path, serde_json::to_string(&broken).unwrap()).unwrap();
        let loaded = AppState::load_or_create(&store_path).expect("load repaired store");
        let guard = loaded.data.blocking_read();
        let repaired = guard
            .outbound_sources
            .iter()
            .find(|s| s.id == "src_DeluxHost2_TewFai")
            .expect("repaired tewfai source");
        assert_eq!(repaired.uuid, "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee");
        assert!(repaired.username.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_json_sections_round_trip_balancer_settings_and_filter_renames() {
        let bal_settings_json = serde_json::json!({
            "bal_auto_Main": {
                "filter_mode": "exclude",
                "detect_server_country": "flag_emoji",
                "exclude_countries": ["RU", "BY", "UA"],
                "exclude_regex": ["LTE", "lte"]
            }
        })
        .to_string();

        let initial_sections = serde_json::json!({
            "Main": {
                ".type": "section",
                ".name": "Main",
                ".index": 0,
                "action": "proxy",
                "balancer_refs": ["bal_auto_Main"],
                "balancer_settings": bal_settings_json,
                "section_include_regex": ["^🇫🇮", "VK|OZON"],
                "section_exclude_regex": ["0\\.1X.*LTE"]
            },
            "bal_auto_Main": {
                ".type": "balancer",
                ".name": "bal_auto_Main",
                ".index": 1,
                "name": "Основная подписка",
                "balancer_type": "urltest",
                "filter_mode": "exclude",
                "exclude_countries": ["RU", "BY"],
                "exclude_regex": ["LTE", "lte"]
            },
            "grp_custom": {
                ".type": "outbound_group",
                ".name": "grp_custom",
                ".index": 2,
                "name": "Custom",
                "filter_mode": "exclude",
                "exclude_countries": ["CN"],
                "exclude_outbounds": ["bad-node"],
                "exclude_regex": ["slow"]
            }
        });

        let mut store = RouterStoreData::default();
        store.import_from_json_sections(initial_sections.as_object().expect("sections map"));

        let sec_main = store
            .sections
            .iter()
            .find(|s| s.id == "Main")
            .expect("Main section");
        assert_eq!(sec_main.balancer_settings, bal_settings_json);
        assert_eq!(
            sec_main.section_include_regex,
            vec!["^🇫🇮".to_string(), "VK|OZON".to_string()]
        );
        assert_eq!(
            sec_main.section_exclude_regex,
            vec!["0\\.1X.*LTE".to_string()]
        );

        let bal = store
            .balancers
            .iter()
            .find(|b| b.id == "bal_auto_Main")
            .expect("balancer");
        assert_eq!(
            bal.exclude_country_flags,
            vec!["RU".to_string(), "BY".to_string()]
        );
        assert_eq!(
            bal.exclude_regex,
            vec!["LTE".to_string(), "lte".to_string()]
        );

        let grp = store
            .outbound_groups
            .iter()
            .find(|g| g.id == "grp_custom")
            .expect("group");
        assert_eq!(grp.exclude_country_flags, vec!["CN".to_string()]);
        assert_eq!(grp.exclude_servers, vec!["bad-node".to_string()]);
        assert_eq!(grp.exclude_regex, vec!["slow".to_string()]);

        let exported = store.to_json_sections(Some(&initial_sections));
        assert_eq!(exported["Main"]["balancer_settings"], bal_settings_json);
        assert_eq!(
            exported["bal_auto_Main"]["exclude_countries"],
            json!(["RU", "BY"])
        );
        assert!(
            exported["bal_auto_Main"]
                .get("exclude_country_flags")
                .is_none()
        );

        // Clearing filters on the store must not resurrect stale legacy keys from `existing`.
        store.balancers[0].exclude_country_flags.clear();
        store.balancers[0].exclude_servers.clear();
        store.outbound_groups[0].exclude_country_flags.clear();
        store.outbound_groups[0].exclude_servers.clear();

        let existing_with_legacy = serde_json::json!({
            "bal_auto_Main": {
                ".type": "balancer",
                ".name": "bal_auto_Main",
                "exclude_country_flags": ["RU"],
                "exclude_countries": ["RU"],
                "exclude_servers": ["old-srv"],
                "exclude_outbounds": ["old-srv"]
            },
            "grp_custom": {
                ".type": "outbound_group",
                ".name": "grp_custom",
                "exclude_country_flags": ["CN"],
                "exclude_countries": ["CN"],
                "exclude_servers": ["old-srv"],
                "exclude_outbounds": ["old-srv"]
            }
        });
        let exported_cleared = store.to_json_sections(Some(&existing_with_legacy));
        assert!(
            exported_cleared["bal_auto_Main"]
                .get("exclude_countries")
                .is_none()
        );
        assert!(
            exported_cleared["bal_auto_Main"]
                .get("exclude_country_flags")
                .is_none()
        );
        assert!(
            exported_cleared["bal_auto_Main"]
                .get("exclude_servers")
                .is_none()
        );
        assert!(
            exported_cleared["grp_custom"]
                .get("exclude_countries")
                .is_none()
        );
        assert!(
            exported_cleared["grp_custom"]
                .get("exclude_country_flags")
                .is_none()
        );
        assert!(
            exported_cleared["grp_custom"]
                .get("exclude_outbounds")
                .is_none()
        );
    }

    #[test]
    fn test_subscription_keyword_filters_uci_and_json_round_trip() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp_dir = std::env::temp_dir().join(format!(
            "tachyon-sub-kw-test-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(&tmp_dir).expect("create temp test dir");
        let uci_path = tmp_dir.join("tachyon");
        let missing = tmp_dir.join("missing.uci");

        let uci_content = r#"
config outbound_source 'wpn_me'
	option name 'WPN.ME'
	option source_type 'subscription'
	option subscription_filter_exclude_keywords 'Только LTE'
	list subscription_filter_include_keywords 'Финляндия'
	list subscription_filter_include_keywords 'DE Berlin'

config section 'TEST'
	option label 'TEST'
	option enabled '1'
	option action 'proxy'
	list outbound_source_refs 'wpn_me'
	option subscription_filter_include_keywords 'Только VIP'
	list subscription_filter_exclude_keywords 'LTE'
	list subscription_filter_exclude_keywords 'Mobile Only'
"#;
        std::fs::write(&uci_path, uci_content).expect("write uci");

        let mut store = RouterStoreData::default();
        store.outbound_sources.clear();
        store.sections.clear();
        store.import_legacy_router_files_from(&uci_path, &missing);
        let _ = std::fs::remove_dir_all(&tmp_dir);

        let src = store
            .outbound_sources
            .iter()
            .find(|s| s.id == "wpn_me")
            .expect("wpn_me source");
        assert_eq!(
            src.subscription_filter_exclude_keywords,
            vec!["Только LTE".to_string()]
        );
        assert_eq!(
            src.subscription_filter_include_keywords,
            vec!["Финляндия".to_string(), "DE Berlin".to_string()]
        );

        let sec = store
            .sections
            .iter()
            .find(|s| s.id == "TEST")
            .expect("TEST section");
        assert_eq!(
            sec.subscription_filter_include_keywords,
            vec!["Только VIP".to_string()]
        );
        assert_eq!(
            sec.subscription_filter_exclude_keywords,
            vec!["LTE".to_string(), "Mobile Only".to_string()]
        );

        let exported = store.to_json_sections(None);
        let mut reimported = RouterStoreData::default();
        reimported.outbound_sources.clear();
        reimported.sections.clear();
        reimported.import_from_json_sections(exported.as_object().expect("exported map"));

        let src2 = reimported
            .outbound_sources
            .iter()
            .find(|s| s.id == "wpn_me")
            .expect("reimported wpn_me");
        assert_eq!(
            src2.subscription_filter_exclude_keywords,
            vec!["Только LTE".to_string()]
        );
        assert_eq!(
            src2.subscription_filter_include_keywords,
            vec!["Финляндия".to_string(), "DE Berlin".to_string()]
        );

        let sec2 = reimported
            .sections
            .iter()
            .find(|s| s.id == "TEST")
            .expect("reimported TEST");
        assert_eq!(
            sec2.subscription_filter_include_keywords,
            vec!["Только VIP".to_string()]
        );
        assert_eq!(
            sec2.subscription_filter_exclude_keywords,
            vec!["LTE".to_string(), "Mobile Only".to_string()]
        );
    }

    #[test]
    fn test_normalize_core_log_level_maps_legacy_values() {
        assert_eq!(normalize_core_log_level("trace"), "trace");
        assert_eq!(normalize_core_log_level("DEBUG"), "debug");
        assert_eq!(normalize_core_log_level("info"), "info");
        assert_eq!(normalize_core_log_level("warn"), "warn");
        assert_eq!(normalize_core_log_level("warning"), "warn");
        assert_eq!(normalize_core_log_level("error"), "error");
        assert_eq!(normalize_core_log_level("err"), "error");
        assert_eq!(normalize_core_log_level("fatal"), "fatal");
        assert_eq!(normalize_core_log_level("panic"), "fatal");
        assert_eq!(normalize_core_log_level("off"), "warn");
        assert_eq!(normalize_core_log_level(""), "warn");
    }

    #[test]
    fn test_import_from_json_sections_resets_cleared_settings_and_telegram_fields() {
        let mut store = RouterStoreData::default();
        store.settings.admin_pass_hash = "keep-hash".to_string();
        store.settings.session_secret = "keep-secret".to_string();
        store.settings.block_doh = true;
        store.settings.disable_quic = true;
        store.settings.log_level = "panic".to_string();
        store.settings.excluded_ips = vec!["192.168.1.50".to_string()];
        store.settings.dns_fallback_servers = vec!["9.9.9.9".to_string()];
        #[cfg(feature = "tg-bot")]
        {
            store.telegram.notify_crash = false;
            store.telegram.quiet_hours_start = "22:00".to_string();
        }

        // Simulate UI `uci delete` (resetting options back to default / clearing DynamicList)
        let sections = serde_json::json!({
            "settings": {
                ".type": "settings",
                ".name": "settings",
                ".index": 0,
                "log_level": "error",
                "dns_fallback_server": []
            },
            "telegram": {
                ".type": "telegram",
                ".name": "telegram",
                ".index": 1,
                "enabled": "1"
            }
        });

        let imported = store.import_from_json_sections(sections.as_object().unwrap());
        assert_eq!(imported, if cfg!(feature = "tg-bot") { 2 } else { 1 });
        assert_eq!(store.settings.log_level, "error");
        assert!(!store.settings.block_doh);
        assert!(!store.settings.disable_quic);
        assert!(store.settings.excluded_ips.is_empty());
        assert!(store.settings.dns_fallback_servers.is_empty());
        assert_eq!(store.settings.admin_pass_hash, "keep-hash");
        assert_eq!(store.settings.session_secret, "keep-secret");
        #[cfg(feature = "tg-bot")]
        {
            assert!(store.telegram.enabled);
            assert!(store.telegram.notify_crash);
            assert_eq!(store.telegram.quiet_hours_start, "23:00");
        }
    }

    #[test]
    fn test_legacy_uci_migrates_selector_links_and_priority_levels_in_order() {
        let tmp_dir =
            std::env::temp_dir().join(format!("tachyon_legacy_prio_{}", std::process::id()));
        let sub_dir = tmp_dir.join("subscriptions");
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&sub_dir).expect("mkdir sub");
        let uci_path = tmp_dir.join("tachyon");
        let uci_content = r#"
config section 'proxy'
	option enabled '1'
	option action 'proxy'
	list selector_proxy_links 'vless://00000000-0000-4000-8000-000000000001@alpha.example:443?encryption=none&security=tls&sni=alpha.example#Alpha'
	list selector_proxy_links 'vless://00000000-0000-4000-8000-000000000002@beta.example:443?encryption=none&security=tls&sni=beta.example#Beta'
	list selector_proxy_links 'vless://00000000-0000-4000-8000-000000000003@gamma.example:443?encryption=none&security=tls&sni=gamma.example#Gamma'

config priority_group 'pg_main'
	option section 'proxy'
	option name 'Main priority'
	option health_url 'https://health.example/generate_204'
	option active_check_interval '5s'
	option check_timeout '2s'
	option recovery_check_interval '15s'
	option pick_fastest '1'
	option switch_to_faster_same_priority '1'
	option fastest_check_interval '3m'

config priority_level 'pl_lower'
	option group 'pg_main'
	option name 'Lower level'
	option order '10'
	list regex 'Beta|Gamma'

config priority_level 'pl_upper'
	option group 'pg_main'
	option name 'Upper level'
	option order '0'
	option detect_server_country 'country_is'
	list server_name 'Beta'

config priority_level 'pl_direct'
	option group 'pg_main'
	option name 'Direct fallback'
	option order '20'
	option direct '1'
"#;
        std::fs::write(&uci_path, uci_content).expect("write uci");

        let mut store = RouterStoreData::default();
        let imported = store.import_legacy_router_files_with_cache(&[uci_path.as_path()], &sub_dir);
        let _ = std::fs::remove_dir_all(&tmp_dir);
        assert!(imported >= 5);

        let sec = store
            .sections
            .iter()
            .find(|s| s.id == "proxy")
            .expect("proxy section");
        assert_eq!(sec.outbound_source_refs, vec!["src_proxy_links"]);
        assert_eq!(sec.balancer_refs, vec!["pg_main"]);
        assert_eq!(sec.outbound_group_refs, vec!["pl_upper", "pl_lower"]);

        let src = store
            .outbound_sources
            .iter()
            .find(|s| s.id == "src_proxy_links")
            .expect("synthesized links source");
        assert_eq!(src.source_type, "links");
        assert_eq!(src.proxy_links.len(), 3);

        let pg = store
            .balancers
            .iter()
            .find(|b| b.id == "pg_main")
            .expect("pg_main balancer");
        assert_eq!(pg.balancer_type, "priority");
        assert_eq!(pg.mode, "priority");
        assert_eq!(
            pg.outbound_group_levels,
            vec!["pl_upper", "pl_lower", "direct"]
        );

        let compiled = crate::config_gen::compile_core_config(&store).expect("compile");
        let bal = compiled["outbounds"]
            .as_array()
            .expect("outbounds array")
            .iter()
            .find(|o| o["tag"] == "bal-proxy-pg_main")
            .expect("bal-proxy-pg_main outbound");
        assert_eq!(bal["type"], "urltest");
        assert_eq!(bal["mode"], "least_test");
        assert_eq!(bal["tolerance"], 50);
        let tiers = bal["balancer"]["tiers"].as_array().expect("priority tiers");
        assert_eq!(tiers.len(), 3);
        let tier0: Vec<&str> = tiers[0]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.as_str())
            .collect();
        let tier1: Vec<&str> = tiers[1]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.as_str())
            .collect();
        let tier2: Vec<&str> = tiers[2]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.as_str())
            .collect();
        assert_eq!(tier0, vec!["Beta"]);
        assert_eq!(tier1, vec!["Beta", "Gamma"]);
        assert_eq!(tier2, vec!["direct"]);
    }

    #[test]
    fn test_balancer_tolerance_defaults_and_explicit_values() {
        let omitted: BalancerConfig =
            serde_json::from_str(r#"{"id":"b1","name":"Fast"}"#).expect("omitted tolerance");
        assert_eq!(omitted.tolerance, 50);

        let explicit_zero: BalancerConfig =
            serde_json::from_str(r#"{"id":"b2","name":"Zero","tolerance":0}"#)
                .expect("zero tolerance");
        assert_eq!(explicit_zero.tolerance, 0);

        let explicit_low: BalancerConfig =
            serde_json::from_str(r#"{"id":"b3","name":"Low","tolerance":30}"#)
                .expect("low tolerance");
        assert_eq!(explicit_low.tolerance, 30);

        assert_eq!(BalancerConfig::default().tolerance, 50);

        let tmp_dir = std::env::temp_dir().join(format!(
            "tachyon_bal_tol_test_{}",
            crate::crypto_gen::generate_hex(4)
        ));
        let sub_dir = tmp_dir.join("subs");
        let _ = std::fs::create_dir_all(&sub_dir);
        let uci_path = tmp_dir.join("tachyon");
        std::fs::write(
            &uci_path,
            "config urltest 'b_default'\n\toption label 'Default'\n\n\
             config urltest 'b_zero'\n\toption label 'Zero'\n\toption tolerance '0'\n\n\
             config urltest 'b_low'\n\toption label 'Low'\n\toption tolerance '30'\n",
        )
        .unwrap();

        let mut store = RouterStoreData::empty_base();
        let imported = store.import_legacy_router_files_with_cache(&[uci_path.as_path()], &sub_dir);
        let _ = std::fs::remove_dir_all(&tmp_dir);
        assert!(imported >= 3);

        let find_tol = |id: &str| {
            store
                .balancers
                .iter()
                .find(|b| b.id == id)
                .expect("balancer")
                .tolerance
        };
        assert_eq!(find_tol("b_default"), 50);
        assert_eq!(find_tol("b_zero"), 0);
        assert_eq!(find_tol("b_low"), 30);
    }

    #[test]
    fn test_traffic_condition_is_composite() {
        let mut cond = TrafficCondition {
            id: "c_test".to_string(),
            condition_type: "atomic".to_string(),
            ..Default::default()
        };
        assert!(!cond.is_composite());

        for ctype in [
            "all",
            "any",
            "not",
            "composite",
            "and",
            "or",
            "ALL",
            "Composite",
        ] {
            cond.condition_type = ctype.to_string();
            assert!(cond.is_composite(), "{ctype} must be composite");
        }

        cond.condition_type = "atomic".to_string();
        cond.children = vec!["child_a".to_string()];
        assert!(cond.is_composite());

        cond.children.clear();
        cond.expression = "a AND b".to_string();
        assert!(cond.is_composite());
    }

    #[test]
    fn test_strip_redundant_composite_parent_domains_v1_idempotent_and_preserves_intentional() {
        let mut store = RouterStoreData::empty_base();
        store.applied_migrations.clear();
        store.sections.push(RoutingSection {
            id: "vpn".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            condition_refs: vec!["cond_vpn_policy".to_string()],
            user_domains: vec!["catalog.example".to_string(), "extra.example".to_string()],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec_intent".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            condition_refs: vec!["cond_intent".to_string()],
            user_domains: vec!["catalog.example".to_string()],
            ..Default::default()
        });
        store.conditions.push(TrafficCondition {
            id: "c_discord".to_string(),
            enabled: true,
            condition_type: "atomic".to_string(),
            user_domains: vec!["discord.com".to_string()],
            ..Default::default()
        });
        store.conditions.push(TrafficCondition {
            id: "cond_vpn_policy".to_string(),
            enabled: true,
            condition_type: "all".to_string(),
            children: vec!["c_discord".to_string()],
            // Duplicated subset of sections["vpn"].user_domains
            user_domains: vec!["CATALOG.example".to_string()],
            ..Default::default()
        });
        store.conditions.push(TrafficCondition {
            id: "cond_intent".to_string(),
            enabled: true,
            condition_type: "all".to_string(),
            children: vec!["c_discord".to_string()],
            // Intentional parent criterion NOT present on referencing section
            user_domains: vec!["intentional-parent.example".to_string()],
            ..Default::default()
        });

        assert!(store.apply_strip_redundant_composite_parent_domains_v1());

        let vpn_cond = store
            .conditions
            .iter()
            .find(|c| c.id == "cond_vpn_policy")
            .unwrap();
        assert!(
            vpn_cond.user_domains.is_empty(),
            "redundant duplicated user_domains on composite condition must be cleared"
        );

        let intent_cond = store
            .conditions
            .iter()
            .find(|c| c.id == "cond_intent")
            .unwrap();
        assert_eq!(
            intent_cond.user_domains,
            vec!["intentional-parent.example".to_string()],
            "intentional non-duplicated parent criterion must be preserved"
        );

        // Idempotent second run returns false and leaves subsequent manual edits intact
        store
            .conditions
            .iter_mut()
            .find(|c| c.id == "cond_vpn_policy")
            .unwrap()
            .user_domains
            .push("catalog.example".to_string());
        assert!(!store.apply_strip_redundant_composite_parent_domains_v1());
        assert_eq!(
            store
                .conditions
                .iter()
                .find(|c| c.id == "cond_vpn_policy")
                .unwrap()
                .user_domains,
            vec!["catalog.example".to_string()]
        );
    }

    #[test]
    fn condition_domain_round_trip_preserves_comments_and_never_populates_user_domains() {
        let mut store = RouterStoreData::factory_defaults();
        let initial_sections = serde_json::json!({
            "cond_rules": {
                ".type": "condition",
                ".name": "cond_rules",
                ".index": 0,
                "name": "Rules",
                "condition_type": "atomic",
                "domain": "// Streaming\nyoutube.com\ntwitch.tv // gaming",
                "user_domains": []
            }
        });
        let map = initial_sections.as_object().unwrap();
        store.import_from_json_sections(map);

        let cond = store
            .conditions
            .iter()
            .find(|c| c.id == "cond_rules")
            .unwrap();
        assert_eq!(
            cond.domains,
            vec!["youtube.com".to_string(), "twitch.tv".to_string()]
        );
        assert!(cond.user_domains.is_empty());

        let synced = sync_store_to_json_sections(&store, Some(&initial_sections));
        let synced_cond = synced.get("cond_rules").and_then(Value::as_object).unwrap();
        assert_eq!(
            synced_cond.get("domain").and_then(Value::as_str),
            Some("// Streaming\nyoutube.com\ntwitch.tv // gaming")
        );
        assert!(
            synced_cond.get("user_domains").is_none(),
            "empty user_domains must be omitted from config_sections.json"
        );
    }

    #[test]
    fn deleting_condition_user_domains_stays_deleted_on_reimport() {
        let mut store = RouterStoreData::factory_defaults();
        let with_auto = serde_json::json!({
            "cond_rules": {
                ".type": "condition",
                ".name": "cond_rules",
                ".index": 0,
                "name": "Rules",
                "condition_type": "atomic",
                "domain": "example.com",
                "user_domains": ["auto-discovered.example"]
            }
        });
        let map1 = with_auto.as_object().unwrap();
        store.import_from_json_sections(map1);
        assert_eq!(
            store
                .conditions
                .iter()
                .find(|c| c.id == "cond_rules")
                .unwrap()
                .user_domains,
            vec!["auto-discovered.example".to_string()]
        );

        // User deletes all auto-detected domains from the textarea (key omitted/cleared in UI)
        let after_clear = serde_json::json!({
            "cond_rules": {
                ".type": "condition",
                ".name": "cond_rules",
                ".index": 0,
                "name": "Rules",
                "condition_type": "atomic",
                "domain": "example.com"
            }
        });
        let map2 = after_clear.as_object().unwrap();
        store.import_from_json_sections(map2);
        let cond = store
            .conditions
            .iter()
            .find(|c| c.id == "cond_rules")
            .unwrap();
        assert_eq!(cond.domains, vec!["example.com".to_string()]);
        assert!(cond.user_domains.is_empty());

        let synced = sync_store_to_json_sections(&store, Some(&with_auto));
        let synced_obj = synced.get("cond_rules").and_then(Value::as_object).unwrap();
        assert!(synced_obj.get("user_domains").is_none());
        assert_eq!(
            synced_obj.get("domain").and_then(Value::as_str),
            Some("example.com")
        );

        let mut reloaded = RouterStoreData::factory_defaults();
        reloaded.import_from_json_sections(synced.as_object().unwrap());
        let reloaded_cond = reloaded
            .conditions
            .iter()
            .find(|c| c.id == "cond_rules")
            .unwrap();
        assert_eq!(reloaded_cond.domains, vec!["example.com".to_string()]);
        assert!(reloaded_cond.user_domains.is_empty());
    }

    #[test]
    fn separate_condition_domains_migration_cleans_beta17_duplicates() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_sep_dom_mig_{}_{}",
            std::process::id(),
            unix_now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sections_path = dir.join("config_sections.json");
        let state_path = dir.join("tachyon-state.json");

        std::fs::write(
            &sections_path,
            serde_json::to_string_pretty(&serde_json::json!({
                "cond_custom": {
                    ".type": "condition",
                    ".name": "cond_custom",
                    ".index": 0,
                    "domain": "// keep this comment\nyoutube.com\ntwitch.tv",
                    "user_domains": ["youtube.com", "twitch.tv", "extra-auto.example"]
                }
            }))
            .unwrap(),
        )
        .unwrap();

        let mut beta17_store = RouterStoreData::factory_defaults();
        beta17_store
            .applied_migrations
            .retain(|m| m != "separate_condition_domains_v1");
        beta17_store.conditions.push(TrafficCondition {
            id: "cond_custom".to_string(),
            enabled: true,
            name: "Custom".to_string(),
            condition_type: "atomic".to_string(),
            user_domains: vec![
                "youtube.com".to_string(),
                "twitch.tv".to_string(),
                "extra-auto.example".to_string(),
            ],
            ..Default::default()
        });
        std::fs::write(
            &state_path,
            serde_json::to_string_pretty(&beta17_store).unwrap(),
        )
        .unwrap();

        let app = AppState::load_or_create(&state_path).expect("load and migrate store");
        let loaded = app.data.blocking_read();
        let cond = loaded
            .conditions
            .iter()
            .find(|c| c.id == "cond_custom")
            .unwrap();
        assert_eq!(
            cond.domains,
            vec!["youtube.com".to_string(), "twitch.tv".to_string()]
        );
        assert_eq!(cond.user_domains, vec!["extra-auto.example".to_string()]);
        assert!(
            loaded
                .applied_migrations
                .iter()
                .any(|m| m == "separate_condition_domains_v1")
        );

        let updated_json: Value =
            serde_json::from_str(&std::fs::read_to_string(&sections_path).unwrap()).unwrap();
        let updated_cond = updated_json["cond_custom"].as_object().unwrap();
        assert_eq!(
            updated_cond.get("domain").and_then(Value::as_str),
            Some("// keep this comment\nyoutube.com\ntwitch.tv")
        );
        assert_eq!(
            updated_cond.get("user_domains"),
            Some(&serde_json::json!(["extra-auto.example"]))
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_outbound_source_awg31_deser_legacy_numbers_and_uci_import() {
        let legacy_json = serde_json::json!({
            "id": "src_legacy_awg",
            "name": "Legacy AWG",
            "source_type": "awg",
            "awg_keepalive": 25,
            "awg_h1": 12345,
            "awg_h2": 22345,
            "awg_h3": 32345,
            "awg_h4": 42345
        });
        let legacy: OutboundSource =
            serde_json::from_value(legacy_json).expect("deserialize legacy numeric AWG fields");
        assert_eq!(legacy.awg_keepalive, "25");
        assert_eq!(legacy.awg_h1, "12345");
        assert_eq!(legacy.awg_h4, "42345");
        assert!(legacy.awg_header_protection_key.is_empty());
        assert!(!legacy.awg_random_trailers);

        let uci = "\
config outbound_source 'awg31_src'
\toption enabled '1'
\toption source_type 'awg'
\toption wg_endpoint '198.51.100.77:51820'
\toption wg_private_key 'cGFzc3dvcmRwYXNzd29yZHBhc3N3b3JkcGFzc3dvcmQ='
\toption wg_peer_public_key 'QkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI='
\toption wg_local_address '10.8.0.2/32, fd00::2/128'
\toption awg_version '3.1'
\toption awg_keepalive '25-35'
\toption awg_h1 '100-200'
\toption awg_h2 '300-400'
\toption awg_h3 '500-600'
\toption awg_h4 '700-800'
\toption awg_header_protection_key 'QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE='
\toption awg_content_padding_addition '10-100'
\toption awg_random_trailers '1'
\toption awg_disable_cookies '1'
\toption awg_rekey_after_time '100-120'
\toption awg_rekey_timeout '3-7'
\toption awg_reject_after_time '150-180'
\toption awg_keepalive_timeout '5-15'
\toption awg_max_handshake_attempts '15-20'
";
        let mut store = RouterStoreData::default();
        let blocks = parse_legacy_uci_blocks(uci);
        let imported = store.import_from_blocks_with_cache(&blocks, Path::new("/nonexistent"));
        assert!(imported >= 1);
        let src = store
            .outbound_sources
            .iter()
            .find(|s| s.id == "awg31_src")
            .expect("imported awg31 source");
        assert_eq!(src.awg_keepalive, "25-35");
        assert_eq!(src.awg_h1, "100-200");
        assert_eq!(
            src.awg_header_protection_key,
            "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE="
        );
        assert_eq!(src.awg_content_padding_addition, "10-100");
        assert!(src.awg_random_trailers);
        assert!(src.awg_disable_cookies);
        assert_eq!(src.awg_rekey_after_time, "100-120");
        assert_eq!(src.awg_rekey_timeout, "3-7");
        assert_eq!(src.awg_reject_after_time, "150-180");
        assert_eq!(src.awg_keepalive_timeout, "5-15");
        assert_eq!(src.awg_max_handshake_attempts, "15-20");
    }

    #[test]
    fn test_load_or_create_recovers_from_corrupt_store_using_lkg() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_lkg_recover_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store_path = dir.join("tachyon.json");
        let lkg_path = dir.join("tachyon.known_good.json");

        let mut lkg_data = RouterStoreData::default();
        lkg_data.settings.listen_port = 1777;
        let lkg_raw = serde_json::to_string_pretty(&lkg_data).unwrap();
        std::fs::write(&lkg_path, &lkg_raw).unwrap();
        std::fs::write(&store_path, "{corrupt json").unwrap();

        let state = AppState::load_or_create(&store_path).expect("should recover from LKG");
        let guard = state.data.blocking_read();
        assert_eq!(guard.settings.listen_port, 1777);
        assert!(dir.join("tachyon.json.corrupt").exists());
        let healed_raw = std::fs::read_to_string(&store_path).unwrap();
        let healed: RouterStoreData = serde_json::from_str(&healed_raw).unwrap();
        assert_eq!(healed.settings.listen_port, 1777);

        drop(guard);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_load_or_create_recovers_missing_store_without_overwriting_invalid_backup() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_lkg_missing_primary_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store_path = dir.join("tachyon.json");
        let lkg_path = dir.join("tachyon.known_good.json");

        let broken_backup = "{corrupt json";
        std::fs::write(&lkg_path, broken_backup).unwrap();
        assert!(AppState::load_or_create(&store_path).is_err());
        assert!(!store_path.exists());
        assert_eq!(std::fs::read_to_string(&lkg_path).unwrap(), broken_backup);

        let mut backup = RouterStoreData::default();
        backup.settings.listen_port = 1777;
        let backup_json = serde_json::to_string_pretty(&backup).unwrap();
        std::fs::write(&lkg_path, &backup_json).unwrap();

        let state = AppState::load_or_create(&store_path).expect("restore missing store");
        assert_eq!(state.data.blocking_read().settings.listen_port, 1777);
        assert!(
            state
                .live
                .blocking_read()
                .last_store_recovery_warning
                .is_some()
        );
        assert!(!dir.join("tachyon.json.corrupt").exists());
        let restored: RouterStoreData =
            serde_json::from_slice(&std::fs::read(&store_path).unwrap()).unwrap();
        assert_eq!(restored.settings.listen_port, 1777);
        assert_eq!(std::fs::read_to_string(&lkg_path).unwrap(), backup_json);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_fptn_access_token_uci_json_roundtrip_section_and_source() {
        let store = RouterStoreData {
            sections: vec![RoutingSection {
                id: "fptn_sec".to_string(),
                enabled: true,
                label: "FPTN Sec".to_string(),
                action: "fptn".to_string(),
                connection_type: "fptn".to_string(),
                fptn_access_token: "fptn:sec_tok_123".to_string(),
                fptn_sni: "sec.example.com".to_string(),
                fptn_bypass_method: "obfs".to_string(),
                fptn_preferred_server: "DE-1".to_string(),
                ..Default::default()
            }],
            outbound_sources: vec![OutboundSource {
                id: "fptn_src".to_string(),
                enabled: true,
                name: "FPTN Src".to_string(),
                source_type: "fptn".to_string(),
                fptn_access_token: "fptnb:src_tok_456".to_string(),
                fptn_sni: "src.example.com".to_string(),
                fptn_bypass_method: "sni".to_string(),
                fptn_preferred_server: "NL-1".to_string(),
                ..Default::default()
            }],
            ..Default::default()
        };

        let uci_json = sync_store_to_json_sections(&store, None);
        assert_eq!(uci_json["fptn_sec"]["access_token"], "fptn:sec_tok_123");
        assert_eq!(uci_json["fptn_sec"]["sni"], "sec.example.com");
        assert_eq!(uci_json["fptn_sec"]["bypass_method"], "obfs");
        assert_eq!(uci_json["fptn_sec"]["preferred_server"], "DE-1");
        assert_eq!(uci_json["fptn_src"]["access_token"], "fptnb:src_tok_456");
        assert_eq!(uci_json["fptn_src"]["sni"], "src.example.com");
        assert_eq!(uci_json["fptn_src"]["bypass_method"], "sni");
        assert_eq!(uci_json["fptn_src"]["preferred_server"], "NL-1");

        let mut blocks = Vec::new();
        for (sec_name, val) in uci_json.as_object().unwrap() {
            let obj = val.as_object().unwrap();
            let kind = obj
                .get(".type")
                .and_then(Value::as_str)
                .unwrap()
                .to_string();
            let mut blk = LegacyUciBlock {
                kind,
                name: sec_name.clone(),
                options: HashMap::new(),
                lists: HashMap::new(),
            };
            for (k, v) in obj {
                if k.starts_with('.') {
                    continue;
                }
                match v {
                    Value::String(s) => {
                        blk.options.insert(k.clone(), s.clone());
                    }
                    Value::Array(arr) => {
                        let list: Vec<String> = arr
                            .iter()
                            .filter_map(Value::as_str)
                            .map(String::from)
                            .collect();
                        blk.lists.insert(k.clone(), list);
                    }
                    _ => {}
                }
            }
            blocks.push(blk);
        }

        let mut restored = RouterStoreData::default();
        restored.import_from_blocks_with_cache(&blocks, Path::new("/nonexistent"));
        let r_sec = restored
            .sections
            .iter()
            .find(|s| s.id == "fptn_sec")
            .expect("restored fptn_sec");
        assert_eq!(r_sec.fptn_access_token, "fptn:sec_tok_123");
        assert_eq!(r_sec.fptn_sni, "sec.example.com");
        assert_eq!(r_sec.fptn_bypass_method, "obfs");
        assert_eq!(r_sec.fptn_preferred_server, "DE-1");

        let r_src = restored
            .outbound_sources
            .iter()
            .find(|s| s.id == "fptn_src")
            .expect("restored fptn_src");
        assert_eq!(r_src.fptn_access_token, "fptnb:src_tok_456");
        assert_eq!(r_src.fptn_sni, "src.example.com");
        assert_eq!(r_src.fptn_bypass_method, "sni");
        assert_eq!(r_src.fptn_preferred_server, "NL-1");
    }

    #[test]
    fn test_routed_dns_server_and_dns_type_json_sections_roundtrip() {
        let mut store = RouterStoreData::factory_defaults();
        let scalar_json = serde_json::json!({
            "bypass_routed": {
                ".type": "section",
                ".name": "bypass_routed",
                ".index": 0,
                "label": "Bypass LAN DoH",
                "action": "bypass",
                "connection_type": "bypass",
                "enabled": "1",
                "source_ip_cidr": ["192.168.1.50"],
                "routed_dns_enabled": "1",
                "routed_dns_use_global": "1",
                "routed_dns_type": "doh",
                "routed_dns_server": "https://dns.google/dns-query"
            },
            "custom_dot": {
                ".type": "section",
                ".name": "custom_dot",
                ".index": 1,
                "label": "Custom DoT",
                "action": "dns",
                "connection_type": "dns",
                "enabled": "1",
                "dns_type": "dot",
                "dns_upstream_mode": "parallel",
                "dns_server": ["1.1.1.1"]
            }
        });

        store.import_from_json_sections(scalar_json.as_object().unwrap());

        let sec_bypass = store
            .sections
            .iter()
            .find(|s| s.id == "bypass_routed")
            .expect("bypass_routed section");
        assert!(sec_bypass.routed_dns_enabled);
        assert!(sec_bypass.routed_dns_use_global);
        assert_eq!(sec_bypass.routed_dns_type, "doh");
        assert_eq!(
            sec_bypass.routed_dns_servers,
            vec!["https://dns.google/dns-query".to_string()]
        );

        let sec_dot = store
            .sections
            .iter()
            .find(|s| s.id == "custom_dot")
            .expect("custom_dot section");
        assert_eq!(sec_dot.dns_type, "dot");
        assert_eq!(sec_dot.dns_upstream_mode, "parallel");
        assert_eq!(sec_dot.dns_servers, vec!["1.1.1.1".to_string()]);

        let synced_scalar = sync_store_to_json_sections(&store, Some(&scalar_json));
        assert_eq!(
            synced_scalar["bypass_routed"]["routed_dns_server"],
            serde_json::json!(["https://dns.google/dns-query"])
        );
        assert_eq!(synced_scalar["custom_dot"]["dns_type"], "dot");
        assert_eq!(synced_scalar["custom_dot"]["dns_upstream_mode"], "parallel");
        assert_eq!(
            synced_scalar["custom_dot"]["dns_server"],
            serde_json::json!(["1.1.1.1"])
        );

        let multi_json = serde_json::json!({
            "bypass_routed": {
                ".type": "section",
                ".name": "bypass_routed",
                ".index": 0,
                "label": "Bypass LAN DoH",
                "action": "bypass",
                "connection_type": "bypass",
                "enabled": "1",
                "source_ip_cidr": ["192.168.1.50"],
                "routed_dns_enabled": "1",
                "routed_dns_type": "doh",
                "routed_dns_server": [
                    "https://dns.google/dns-query",
                    "https://1.1.1.1/dns-query"
                ]
            }
        });
        store.import_from_json_sections(multi_json.as_object().unwrap());
        let sec_multi = store
            .sections
            .iter()
            .find(|s| s.id == "bypass_routed")
            .expect("bypass_routed multi");
        assert_eq!(
            sec_multi.routed_dns_servers,
            vec![
                "https://dns.google/dns-query".to_string(),
                "https://1.1.1.1/dns-query".to_string()
            ]
        );
        let synced_multi = sync_store_to_json_sections(&store, Some(&multi_json));
        assert_eq!(
            synced_multi["bypass_routed"]["routed_dns_server"],
            serde_json::json!(["https://dns.google/dns-query", "https://1.1.1.1/dns-query"])
        );

        let cleared_json = serde_json::json!({
            "bypass_routed": {
                ".type": "section",
                ".name": "bypass_routed",
                ".index": 0,
                "label": "Bypass LAN DoH",
                "action": "bypass",
                "connection_type": "bypass",
                "enabled": "1",
                "source_ip_cidr": ["192.168.1.50"],
                "routed_dns_enabled": "0"
            }
        });
        store.import_from_json_sections(cleared_json.as_object().unwrap());
        let sec_cleared = store
            .sections
            .iter()
            .find(|s| s.id == "bypass_routed")
            .expect("bypass_routed cleared");
        assert!(sec_cleared.routed_dns_servers.is_empty());
        assert!(!sec_cleared.routed_dns_use_global);
        let synced_cleared = sync_store_to_json_sections(&store, Some(&multi_json));
        assert!(
            synced_cleared["bypass_routed"]
                .get("routed_dns_server")
                .is_none(),
            "cleared routed_dns_server must not resurrect from existing sections"
        );
    }

    #[test]
    fn test_balancer_interrupt_and_pick_fastest_persistence_and_defaults() {
        let mut store = RouterStoreData::default();
        let initial_json = serde_json::json!({
            "bal_least_on": {
                ".type": "balancer",
                ".name": "bal_least_on",
                ".index": 0,
                "name": "Least On",
                "balancer_type": "urltest",
                "mode": "least_test",
                "enabled": "1",
                "interrupt_exist_connections": "1"
            },
            "bal_stability_on": {
                ".type": "balancer",
                ".name": "bal_stability_on",
                ".index": 1,
                "name": "Stability On",
                "balancer_type": "urltest",
                "mode": "stability",
                "enabled": "1",
                "interrupt_exist_connections": "1"
            },
            "bal_least_off": {
                ".type": "balancer",
                ".name": "bal_least_off",
                ".index": 2,
                "name": "Least Off",
                "balancer_type": "urltest",
                "mode": "least_test",
                "enabled": "1",
                "interrupt_exist_connections": "0"
            },
            "bal_prio_explicit": {
                ".type": "balancer",
                ".name": "bal_prio_explicit",
                ".index": 3,
                "name": "Priority Explicit",
                "balancer_type": "priority",
                "enabled": "1",
                "pick_fastest": "0",
                "interrupt_exist_connections": "1"
            },
            "bal_stability_default": {
                ".type": "balancer",
                ".name": "bal_stability_default",
                ".index": 4,
                "name": "Stability Default",
                "balancer_type": "urltest",
                "mode": "stability",
                "enabled": "1"
            },
            "bal_least_default": {
                ".type": "balancer",
                ".name": "bal_least_default",
                ".index": 5,
                "name": "Least Default",
                "balancer_type": "urltest",
                "mode": "least_test",
                "enabled": "1"
            },
            "bal_prio_default": {
                ".type": "balancer",
                ".name": "bal_prio_default",
                ".index": 6,
                "name": "Priority Default",
                "balancer_type": "priority",
                "enabled": "1"
            }
        });

        let imported = store.import_from_json_sections(initial_json.as_object().unwrap());
        assert!(imported >= 7);

        fn find<'a>(s: &'a RouterStoreData, id: &str) -> &'a BalancerConfig {
            s.balancers
                .iter()
                .find(|b| b.id == id)
                .unwrap_or_else(|| panic!("missing balancer {id}"))
        }

        assert!(find(&store, "bal_least_on").interrupt_exist_connections);
        assert!(find(&store, "bal_stability_on").interrupt_exist_connections);
        assert!(!find(&store, "bal_least_off").interrupt_exist_connections);
        assert!(find(&store, "bal_prio_explicit").interrupt_exist_connections);
        assert!(!find(&store, "bal_prio_explicit").pick_fastest);
        assert!(!find(&store, "bal_stability_default").interrupt_exist_connections);
        assert!(find(&store, "bal_least_default").interrupt_exist_connections);
        assert!(find(&store, "bal_prio_default").interrupt_exist_connections);
        assert!(find(&store, "bal_prio_default").pick_fastest);

        let synced = sync_store_to_json_sections(&store, Some(&initial_json));
        assert_eq!(synced["bal_least_on"]["interrupt_exist_connections"], "1");
        assert_eq!(
            synced["bal_stability_on"]["interrupt_exist_connections"],
            "1"
        );
        assert_eq!(synced["bal_least_off"]["interrupt_exist_connections"], "0");
        assert_eq!(
            synced["bal_prio_explicit"]["interrupt_exist_connections"],
            "1"
        );
        assert_eq!(synced["bal_prio_explicit"]["pick_fastest"], "0");
        assert_eq!(
            synced["bal_stability_default"]["interrupt_exist_connections"],
            "0"
        );
        assert_eq!(
            synced["bal_least_default"]["interrupt_exist_connections"],
            "1"
        );
        assert_eq!(
            synced["bal_prio_default"]["interrupt_exist_connections"],
            "1"
        );
        assert_eq!(synced["bal_prio_default"]["pick_fastest"], "1");

        let mut reimported = RouterStoreData::default();
        reimported.import_from_json_sections(synced.as_object().unwrap());
        assert!(find(&reimported, "bal_least_on").interrupt_exist_connections);
        assert!(find(&reimported, "bal_stability_on").interrupt_exist_connections);
        assert!(!find(&reimported, "bal_least_off").interrupt_exist_connections);
        assert!(find(&reimported, "bal_prio_explicit").interrupt_exist_connections);
        assert!(!find(&reimported, "bal_prio_explicit").pick_fastest);
    }

    #[test]
    fn test_yacd_secret_key_cleared_on_reset_omitted_fields() {
        let mut store = RouterStoreData::default();
        store.settings.enable_yacd = true;
        store.settings.enable_yacd_wan_access = false;
        store.settings.yacd_secret_key = "legacy-secret".to_string();

        let payload = serde_json::json!({
            "settings": {
                ".type": "settings",
                ".name": "settings",
                "enable_yacd": "1",
                "enable_yacd_wan_access": "0"
            }
        });
        let imported = store.import_from_json_sections(payload.as_object().unwrap());
        assert!(imported >= 1);
        assert!(store.settings.enable_yacd);
        assert!(!store.settings.enable_yacd_wan_access);
        assert!(
            store.settings.yacd_secret_key.is_empty(),
            "omitted yacd_secret_key must be cleared during JSON sections save"
        );
    }

    #[cfg(feature = "tg-bot")]
    #[test]
    fn test_telegram_marker_style_imported_and_cleared_when_omitted() {
        let mut store = RouterStoreData::default();

        let with_style = serde_json::json!({
            "telegram": {
                ".type": "telegram",
                ".name": "telegram",
                "enabled": "1",
                "marker_style": " emoji "
            }
        });
        let imported = store.import_from_json_sections(with_style.as_object().unwrap());
        assert!(imported >= 1);
        assert_eq!(store.telegram.marker_style, "emoji");

        let without_style = serde_json::json!({
            "telegram": {
                ".type": "telegram",
                ".name": "telegram",
                "enabled": "1"
            }
        });
        let imported = store.import_from_json_sections(without_style.as_object().unwrap());
        assert!(imported >= 1);
        assert!(
            store.telegram.marker_style.is_empty(),
            "omitted marker_style must fall back to text markers"
        );
    }

    #[test]
    fn test_section_failover_toggle_omitted_dns_fallback_and_dashboard_filter_roundtrip() {
        let mut store = RouterStoreData::default();
        store.settings.section_failover_enabled = true;
        store.settings.section_failover_threshold = 3;
        store.settings.dns_fallback_servers = vec!["1.0.0.1".to_string(), "77.88.8.1".to_string()];
        store.settings.fallback_dns_server = "1.0.0.1".to_string();

        let payload = serde_json::json!({
            "settings": {
                ".type": "settings",
                ".name": "settings",
                "section_failover_enabled": "0",
                "section_failover_threshold": "5",
                "wan_failover_failure_threshold": "4",
                "wan_failover_recovery_threshold": "6"
            },
            "main": {
                ".type": "section",
                ".name": "main",
                "label": "Main",
                "action": "connection",
                "dashboard_filter_mode": "include",
                "dashboard_include_outbounds": ["DE #1", "NL #2"]
            }
        });

        let imported = store.import_from_json_sections(payload.as_object().unwrap());
        assert_eq!(imported, 2);
        assert!(!store.settings.section_failover_enabled);
        assert_eq!(store.settings.section_failover_threshold, 5);
        assert_eq!(store.settings.wan_failover_failure_threshold, 4);
        assert_eq!(store.settings.wan_failover_recovery_threshold, 6);
        assert!(
            store.settings.dns_fallback_servers.is_empty(),
            "omitted dns_fallback_server must stay empty after reset_omitted_fields save"
        );
        assert!(store.settings.fallback_dns_server.is_empty());

        let main_sec = store
            .sections
            .iter()
            .find(|s| s.id == "main")
            .expect("main section");
        assert_eq!(main_sec.dashboard_filter_mode, "include");
        assert_eq!(
            main_sec.dashboard_include_outbounds,
            vec!["DE #1".to_string(), "NL #2".to_string()]
        );

        let exported = store.to_json_sections(None);
        assert_eq!(exported["main"]["dashboard_filter_mode"], "include");
        assert_eq!(
            exported["main"]["dashboard_include_outbounds"],
            serde_json::json!(["DE #1", "NL #2"])
        );
    }

    #[test]
    fn test_ai_watchdog_settings_and_log_level_json_sections_roundtrip() {
        let mut store = RouterStoreData::default();
        assert!(!store.settings.ai_adaptive_intervals_enabled);
        assert!(!store.settings.ai_anomaly_detection_enabled);

        let payload = serde_json::json!({
            "settings": {
                ".type": "settings",
                ".name": "settings",
                "log_level": "error",
                "ai_adaptive_intervals_enabled": "1",
                "ai_anomaly_detection_enabled": "1",
                "ai_anomaly_reconnect_threshold": "12",
                "ai_reload_dedup_enabled": "0",
                "qos_priority_engine": "cake"
            }
        });

        store.import_from_json_sections(payload.as_object().unwrap());
        assert_eq!(store.settings.log_level, "error");
        assert!(store.settings.ai_adaptive_intervals_enabled);
        assert!(store.settings.ai_anomaly_detection_enabled);
        assert_eq!(store.settings.ai_anomaly_reconnect_threshold, 12);
        assert!(!store.settings.ai_reload_dedup_enabled);
        assert_eq!(store.settings.qos_priority_engine, "cake");

        let exported = store.to_json_sections(None);
        let mut reloaded = RouterStoreData::default();
        reloaded.import_from_json_sections(exported.as_object().unwrap());
        assert_eq!(reloaded.settings.log_level, "error");
        assert!(reloaded.settings.ai_adaptive_intervals_enabled);
        assert!(reloaded.settings.ai_anomaly_detection_enabled);
        assert_eq!(reloaded.settings.ai_anomaly_reconnect_threshold, 12);
        assert!(!reloaded.settings.ai_reload_dedup_enabled);
        assert_eq!(reloaded.settings.qos_priority_engine, "cake");
    }

    #[test]
    fn test_tolerant_load_dedups_conflicting_alias_keys_without_lkg_fallback() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp_dir = std::env::temp_dir().join(format!(
            "tachyon-alias-dedup-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(&tmp_dir).expect("create temp dir");
        let store_path = tmp_dir.join("tachyon.json");
        let lkg_path = tmp_dir.join("tachyon.known_good.json");

        // `known_good` has older section list; primary store has new UI edits + duplicate `label` & `name`.
        let lkg_store = RouterStoreData::default();
        std::fs::write(&lkg_path, serde_json::to_string_pretty(&lkg_store).unwrap())
            .expect("write known_good");

        let mut primary_val = serde_json::to_value(RouterStoreData::default()).unwrap();
        let mut custom_sec = serde_json::to_value(RoutingSection {
            id: "CustomUI".to_string(),
            enabled: true,
            label: "New UI Section".to_string(),
            connection_type: "desync".to_string(),
            action: "desync".to_string(),
            ..Default::default()
        })
        .unwrap();
        custom_sec
            .as_object_mut()
            .unwrap()
            .insert("name".to_string(), serde_json::json!("Legacy Name"));
        primary_val["sections"]
            .as_array_mut()
            .unwrap()
            .push(custom_sec);

        let mut custom_cond = serde_json::to_value(TrafficCondition {
            id: "cond_ui".to_string(),
            enabled: true,
            name: "UI Cond".to_string(),
            condition_type: "atomic".to_string(),
            community_lists: vec!["youtube".to_string()],
            ..Default::default()
        })
        .unwrap();
        custom_cond
            .as_object_mut()
            .unwrap()
            .insert("label".to_string(), serde_json::json!("Old Label"));
        primary_val["conditions"]
            .as_array_mut()
            .unwrap()
            .push(custom_cond);

        let mut custom_bal = serde_json::to_value(BalancerConfig {
            id: "bal_ui".to_string(),
            enabled: true,
            name: "Sticky Bal".to_string(),
            balancer_type: "urltest".to_string(),
            mode: "sticky".to_string(),
            ..Default::default()
        })
        .unwrap();
        custom_bal
            .as_object_mut()
            .unwrap()
            .insert("label".to_string(), serde_json::json!("Sticky Label"));
        primary_val["balancers"]
            .as_array_mut()
            .unwrap()
            .push(custom_bal);

        std::fs::write(&store_path, serde_json::to_string(&primary_val).unwrap())
            .expect("write primary store");

        let state =
            AppState::load_or_create(&store_path).expect("load_or_create must recover aliases");
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        rt.block_on(async {
            let d = state.data.read().await;
            assert!(
                d.sections
                    .iter()
                    .any(|s| s.id == "CustomUI" && s.label == "New UI Section"),
                "new UI section must be preserved without rolling back to known_good"
            );
            assert!(
                d.conditions
                    .iter()
                    .any(|c| c.id == "cond_ui" && c.community_lists == vec!["youtube"]),
                "new UI condition must be preserved"
            );
            assert!(
                d.balancers
                    .iter()
                    .any(|b| b.id == "bal_ui" && b.name == "Sticky Bal"),
                "new UI balancer must be preserved"
            );
            let live = state.live.read().await;
            assert!(live.last_store_recovery_warning.is_none());
        });

        let cleaned_raw = std::fs::read_to_string(&store_path).expect("read normalized file");
        serde_json::from_str::<RouterStoreData>(&cleaned_raw)
            .expect("rewritten store must parse cleanly in strict mode");
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_load_or_create_heals_ui_disable_quic_enum_without_lkg_rollback() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp_dir =
            std::env::temp_dir().join(format!("tachyon-quic-heal-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&tmp_dir).expect("create temp dir");
        let store_path = tmp_dir.join("tachyon.json");
        let lkg_path = tmp_dir.join("tachyon.known_good.json");

        // known_good is older and differs from the primary store; the primary carries
        // the UI enum string under the boolean `disable_quic` field.
        let mut lkg_store = RouterStoreData::default();
        lkg_store.sections[0].label = "stale known_good".to_string();
        std::fs::write(&lkg_path, serde_json::to_string_pretty(&lkg_store).unwrap())
            .expect("write known_good");

        let mut primary_val = serde_json::to_value(RouterStoreData::default()).unwrap();
        primary_val["sections"][0]["label"] = json!("primary edit kept");
        primary_val["settings"]["disable_quic"] = json!("tunneled");
        std::fs::write(&store_path, serde_json::to_string(&primary_val).unwrap())
            .expect("write primary store");
        let lkg_before = std::fs::read(&lkg_path).unwrap();

        let state = AppState::load_or_create(&store_path)
            .expect("store with UI disable_quic enum must load");
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        rt.block_on(async {
            let d = state.data.read().await;
            assert_eq!(
                d.sections[0].label, "primary edit kept",
                "UI enum value must not trigger a known_good rollback"
            );
            assert!(d.settings.disable_quic);
            assert_eq!(d.settings.disable_quic_mode, "tunneled");
            let live = state.live.read().await;
            assert!(live.last_store_recovery_warning.is_none());
        });
        assert_eq!(
            std::fs::read(&lkg_path).unwrap(),
            lkg_before,
            "known_good must stay untouched"
        );
        let healed = std::fs::read_to_string(&store_path).expect("read healed store");
        let typed: RouterStoreData =
            serde_json::from_str(&healed).expect("healed store must parse strictly");
        assert!(typed.settings.disable_quic);
        assert_eq!(typed.settings.disable_quic_mode, "tunneled");

        // Same heal without any known_good at all: startup must not fail.
        let store_only = tmp_dir.join("no-lkg").join("tachyon.json");
        std::fs::create_dir_all(store_only.parent().unwrap()).expect("create dir");
        let mut off_val = serde_json::to_value(RouterStoreData::default()).unwrap();
        off_val["settings"]["disable_quic"] = json!("off");
        std::fs::write(&store_only, serde_json::to_string(&off_val).unwrap())
            .expect("write store without lkg");
        let state2 =
            AppState::load_or_create(&store_only).expect("enum store without known_good must load");
        let rt2 = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        rt2.block_on(async {
            let d = state2.data.read().await;
            assert!(!d.settings.disable_quic);
            assert_eq!(d.settings.disable_quic_mode, "off");
        });
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_corrupt_store_preserves_rejected_backup_and_sets_recovery_warning() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp_dir = std::env::temp_dir().join(format!(
            "tachyon-corrupt-backup-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(&tmp_dir).expect("create temp dir");
        let store_path = tmp_dir.join("tachyon.json");
        let lkg_path = tmp_dir.join("tachyon.known_good.json");

        std::fs::write(
            &lkg_path,
            serde_json::to_string(&RouterStoreData::default()).unwrap(),
        )
        .expect("write known_good");
        std::fs::write(&store_path, "{broken json").expect("write broken store");

        let state = AppState::load_or_create(&store_path).expect("recover from known_good");
        assert!(tmp_dir.join("tachyon.json.corrupt").exists());
        let has_rejected = std::fs::read_dir(&tmp_dir).unwrap().flatten().any(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("tachyon.json.rejected.")
        });
        assert!(has_rejected, "rejected store snapshot must be preserved");
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        rt.block_on(async {
            let live = state.live.read().await;
            assert!(live.last_store_recovery_warning.is_some());
        });
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_external_disk_edit_detection_and_reload_from_disk() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp_dir =
            std::env::temp_dir().join(format!("tachyon-ext-edit-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&tmp_dir).expect("create temp dir");
        let store_path = tmp_dir.join("tachyon.json");

        let state = AppState::load_or_create(&store_path).expect("init store");
        assert!(!state.is_disk_modified_externally());

        let raw = std::fs::read_to_string(&store_path).expect("read initial store");
        let mut parsed: RouterStoreData = serde_json::from_str(&raw).expect("parse initial");
        parsed.settings.log_level = "debug".to_string();
        std::fs::write(&store_path, serde_json::to_string_pretty(&parsed).unwrap())
            .expect("write external edit");

        assert!(
            state.is_disk_modified_externally(),
            "external modification on disk must be detected"
        );
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        rt.block_on(async {
            let reloaded = state
                .reload_from_disk()
                .await
                .expect("reload_from_disk succeeds");
            assert!(reloaded);
            assert!(!state.is_disk_modified_externally());
            let d = state.data.read().await;
            assert_eq!(d.settings.log_level, "debug");
        });
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn test_store_reload_reads_disk_after_pending_writer_finishes() {
        use std::future::{Future, poll_fn};
        use std::task::Poll;

        let tmp_dir = std::env::temp_dir().join(format!(
            "tachyon-reload-order-{}-{}",
            std::process::id(),
            crate::crypto_gen::generate_hex(4)
        ));
        let state = AppState::load_or_create(tmp_dir.join("tachyon.json")).expect("init store");

        let mut writer = state.data.write().await;
        writer.settings.log_level = "debug".to_owned();
        write_store_json_if_changed(&state.path, &writer).expect("save first version");

        // Poll while the writer holds the lock, so the ordering is deterministic.
        let mut reload = std::pin::pin!(state.reload_from_disk());
        poll_fn(|cx| {
            assert!(reload.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;

        writer.settings.log_level = "warn".to_owned();
        write_store_json_if_changed(&state.path, &writer).expect("save newer version");
        drop(writer);

        assert!(reload.await.expect("reload"));
        assert_eq!(state.data.read().await.settings.log_level, "warn");
        assert!(!state.is_disk_modified_externally());
        std::fs::remove_dir_all(tmp_dir).expect("clean test files");
    }

    #[tokio::test]
    async fn test_reload_from_disk_skips_unchanged_file_without_write_lock_or_gen_bump() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "tachyon-reload-noop-{}-{}",
            std::process::id(),
            crate::crypto_gen::generate_hex(4)
        ));
        let store_path = tmp_dir.join("tachyon.yaml");
        let state = AppState::load_or_create(&store_path).expect("init yaml store");
        let gen0 = state.store_generation();

        // Hold a shared read lock: if reload_from_disk tries to take data.write(), it will deadlock/timeout.
        let read_guard = state.data.read().await;
        let reloaded = tokio::time::timeout(
            std::time::Duration::from_millis(200),
            state.reload_from_disk(),
        )
        .await
        .expect("unchanged reload_from_disk must return before taking write lock")
        .expect("reload_from_disk succeeds");
        assert!(!reloaded, "unchanged file must return Ok(false)");
        assert_eq!(
            state.store_generation(),
            gen0,
            "unchanged reload_from_disk must not bump store_generation"
        );
        drop(read_guard);

        // External edit must still be detected and reloaded.
        let raw = std::fs::read_to_string(&store_path).expect("read yaml");
        let updated = format!("# external edit marker\n{raw}");
        std::fs::write(&store_path, updated).expect("write external edit");
        let reloaded_after_edit = state
            .reload_from_disk()
            .await
            .expect("reload after external edit");
        assert!(reloaded_after_edit);
        assert_eq!(state.store_generation(), gen0 + 1);

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_entware_dns_defaults_and_backward_compat_deserialization() {
        let defaults = GlobalSettings::default();
        assert_eq!(defaults.entware_dns_mode, "redirect");
        assert_eq!(defaults.entware_dns_port, 1053);

        let mut val = serde_json::to_value(&defaults).expect("serialize settings");
        let obj = val.as_object_mut().expect("settings object");
        obj.remove("entware_dns_mode");
        obj.remove("entware_dns_port");

        let restored: GlobalSettings = serde_json::from_value(val)
            .expect("deserialize legacy settings without entware fields");
        assert_eq!(restored.entware_dns_mode, "redirect");
        assert_eq!(restored.entware_dns_port, 1053);
    }

    #[test]
    fn test_priority_balancer_import_and_outbound_jsons_roundtrip() {
        let uci = concat!(
            "config balancer 'bal_prio'\n",
            "\toption enabled '1'\n",
            "\toption name 'Priority'\n",
            "\toption balancer_type 'priority'\n",
            "\toption mode 'least_test'\n",
            "\tlist outbound_group_levels 'src_a'\n",
            "\n",
            "config outbound_source 'src_oj'\n",
            "\toption enabled '1'\n",
            "\toption name 'RawOutbounds'\n",
            "\toption source_type 'outbound_json'\n",
            "\tlist outbound_jsons '{\"type\":\"socks\",\"tag\":\"s1\",\"server\":\"127.0.0.1\",\"server_port\":1080}'\n",
            "\n",
            "config outbound_source 'src_mq'\n",
            "\toption enabled '1'\n",
            "\toption name 'MasqueNode'\n",
            "\toption source_type 'masque'\n",
            "\toption server '162.159.198.1'\n",
            "\toption masque_profile 'cloudflare'\n",
            "\toption masque_private_key 'PRIV_KEY_VAL'\n",
            "\toption masque_vhttp_mode 'auto'\n",
            "\toption masque_sni 'www.apple.com'\n",
        );

        let tmp_dir =
            std::env::temp_dir().join(format!("tachyon_prio_masque_{}", std::process::id()));
        let sub_dir = tmp_dir.join("subscriptions");
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&sub_dir).expect("mkdir sub");
        let uci_path = tmp_dir.join("tachyon");
        std::fs::write(&uci_path, uci).expect("write uci");

        let mut data = RouterStoreData::default();
        let imported = data.import_legacy_router_files_with_cache(&[uci_path.as_path()], &sub_dir);
        let _ = std::fs::remove_dir_all(&tmp_dir);
        assert_eq!(imported, 3);
        let bal = data
            .balancers
            .iter()
            .find(|b| b.id == "bal_prio")
            .expect("priority balancer");
        assert_eq!(bal.balancer_type, "priority");
        assert_eq!(bal.mode, "priority");

        let oj = data
            .outbound_sources
            .iter()
            .find(|s| s.id == "src_oj")
            .expect("outbound_json source");
        assert_eq!(oj.outbound_jsons.len(), 1);

        let mq = data
            .outbound_sources
            .iter()
            .find(|s| s.id == "src_mq")
            .expect("masque source");
        assert_eq!(mq.masque_profile, "cloudflare");
        assert_eq!(mq.masque_private_key, "PRIV_KEY_VAL");
        assert_eq!(mq.masque_vhttp_mode, "auto");
        assert_eq!(mq.masque_sni, "www.apple.com");
        assert!(mq.masque_vhttp);

        let uci_json = sync_store_to_json_sections(&data, None);
        assert_eq!(
            uci_json["src_oj"]["outbound_jsons"],
            json!([r#"{"type":"socks","tag":"s1","server":"127.0.0.1","server_port":1080}"#])
        );
        assert_eq!(uci_json["src_mq"]["masque_private_key"], "PRIV_KEY_VAL");
        assert_eq!(uci_json["src_mq"]["masque_vhttp_mode"], "auto");
        assert_eq!(uci_json["src_mq"]["masque_sni"], "www.apple.com");

        let mut reimported = RouterStoreData::default();
        reimported.import_from_json_sections(uci_json.as_object().expect("uci_json object"));
        let oj2 = reimported
            .outbound_sources
            .iter()
            .find(|s| s.id == "src_oj")
            .expect("reimported oj");
        assert_eq!(oj2.outbound_jsons.len(), 1);
        let mq2 = reimported
            .outbound_sources
            .iter()
            .find(|s| s.id == "src_mq")
            .expect("reimported mq");
        assert_eq!(mq2.masque_private_key, "PRIV_KEY_VAL");
        assert_eq!(mq2.masque_sni, "www.apple.com");
    }

    #[test]
    fn test_masque_configs_batch_uci_and_json_roundtrip() {
        let mut entries_uci = String::new();
        for i in 0..20 {
            let entry = serde_json::json!({
                "name": format!("Warp AMS #{i} (node)"),
                "server": format!("162.159.198.{}", 1 + (i % 4)),
                "server_port": 4443 + i,
                "profile": "cloudflare",
                "private_key": format!("SYNTH_PRIV_{i}"),
                "public_key": "SYNTH_PUB",
                "ip": "172.16.0.2/32",
                "mtu": 1280,
                "vhttp": "auto",
                "sni": "www.apple.com"
            })
            .to_string();
            entries_uci.push_str(&format!("\tlist masque_configs '{entry}'\n"));
        }
        let uci = format!(
            "config outbound_source 'src_mq_batch'\n\
             \toption enabled '1'\n\
             \toption name 'Warp Batch'\n\
             \toption source_type 'masque'\n\
             {entries_uci}\n\
             config outbound_source 'src_mq_single'\n\
             \toption enabled '1'\n\
             \toption name 'Single Masque'\n\
             \toption source_type 'masque'\n\
             \toption server '162.159.198.10'\n\
             \toption server_port '443'\n\
             \toption masque_private_key 'SYNTH_SINGLE_PRIV'\n"
        );

        let tmp_dir =
            std::env::temp_dir().join(format!("tachyon_masque_configs_rt_{}", std::process::id()));
        let sub_dir = tmp_dir.join("subscriptions");
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&sub_dir).expect("mkdir sub");
        let uci_path = tmp_dir.join("tachyon");
        std::fs::write(&uci_path, &uci).expect("write uci");

        let mut data = RouterStoreData::default();
        let imported = data.import_legacy_router_files_with_cache(&[uci_path.as_path()], &sub_dir);
        let _ = std::fs::remove_dir_all(&tmp_dir);
        assert_eq!(imported, 2);

        let batch = data
            .outbound_sources
            .iter()
            .find(|s| s.id == "src_mq_batch")
            .expect("batch source");
        assert_eq!(batch.masque_configs.len(), 20);
        assert!(batch.masque_configs[0].contains("Warp AMS #0 (node)"));

        let single = data
            .outbound_sources
            .iter()
            .find(|s| s.id == "src_mq_single")
            .expect("single source");
        assert!(single.masque_configs.is_empty());
        assert_eq!(single.server, "162.159.198.10");

        let uci_json = sync_store_to_json_sections(&data, None);
        assert_eq!(
            uci_json["src_mq_batch"]["masque_configs"]
                .as_array()
                .map(Vec::len),
            Some(20)
        );
        let mut reimported = RouterStoreData::default();
        reimported.import_from_json_sections(uci_json.as_object().expect("uci_json object"));
        let batch2 = reimported
            .outbound_sources
            .iter()
            .find(|s| s.id == "src_mq_batch")
            .expect("reimported batch");
        assert_eq!(batch2.masque_configs.len(), 20);
        assert_eq!(batch2.masque_configs, batch.masque_configs);

        let serialized = serde_json::to_string(&reimported).expect("json serialize");
        let reparsed: RouterStoreData =
            serde_json::from_str(&serialized).expect("json deserialize");
        let batch3 = reparsed
            .outbound_sources
            .iter()
            .find(|s| s.id == "src_mq_batch")
            .expect("reparsed batch");
        assert_eq!(batch3.masque_configs.len(), 20);
    }

    #[test]
    fn masque_rename_identity_takes_precedence_after_reordering() {
        let entry = |name: &str, server: &str| {
            serde_json::json!({"name": name, "server": server, "profile": "standard"}).to_string()
        };
        let old_source = OutboundSource {
            id: "masque".into(),
            source_type: "masque".into(),
            masque_configs: vec![
                entry("Old", "192.0.2.1"),
                entry("Removed", "192.0.2.2"),
                entry("Kept", "192.0.2.3"),
            ],
            ..Default::default()
        };
        let mut store = RouterStoreData {
            outbound_sources: vec![OutboundSource {
                masque_configs: vec![
                    entry("New", "192.0.2.4"),
                    entry("Kept", "192.0.2.3"),
                    entry("Renamed", "192.0.2.1"),
                ],
                ..old_source.clone()
            }],
            sections: vec![RoutingSection {
                outbound_source_refs: vec![old_source.id.clone()],
                active_selected_tag: "Old".into(),
                outbound_group_levels: vec!["srv:Old".into()],
                ..Default::default()
            }],
            ..Default::default()
        };

        store.reconcile_masque_node_renames(&HashMap::from([(old_source.id.clone(), old_source)]));
        assert_eq!(store.sections[0].active_selected_tag, "Renamed");
        assert_eq!(store.sections[0].outbound_group_levels, ["srv:Renamed"]);
    }

    #[test]
    fn test_masque_node_rename_preserves_section_priority_and_active_selected_tag() {
        const PRIV1: &str = "MHcCAQEEIOd1qcwKASKZvJb1uDMVnmaIysWqdGoALfrCSnbKcuDIoAoGCCqGSM49AwEHoUQDQgAE2GhRYmZqGqYy6FMv1Lm8GFLFFP3wiGLd81r8+JguIDITzOL293GUkdrLQdBAdu43GY89iH40I/Me72aCh8GKQw==";
        const PUB1: &str = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE2GhRYmZqGqYy6FMv1Lm8GFLFFP3wiGLd81r8+JguIDITzOL293GUkdrLQdBAdu43GY89iH40I/Me72aCh8GKQw==";
        const PRIV2: &str = "MHcCAQEEIMNOrLCYlFD7TROC2drDrarmI6DnrLDCzqJJ7zYlIBGcoAoGCCqGSM49AwEHoUQDQgAEY2H4RoLQA0qtqxrrSYcx8OqFI6wpLm2ecrC/zRzftjh/tzMatJ3j8IcQ73OgGlz0/sxZIfAonBZ2FvKGDZwpxA==";
        const PUB2: &str = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEY2H4RoLQA0qtqxrrSYcx8OqFI6wpLm2ecrC/zRzftjh/tzMatJ3j8IcQ73OgGlz0/sxZIfAonBZ2FvKGDZwpxA==";

        let mk_entry = |name: &str, ip: &str, port: u16, priv_k: &str, pub_k: &str| {
            serde_json::json!({
                "name": name,
                "server": ip,
                "server_port": port,
                "profile": "cloudflare",
                "private_key": priv_k,
                "public_key": pub_k,
                "ip": "172.16.0.2/32",
                "mtu": 1280,
                "vhttp": "auto"
            })
            .to_string()
        };

        let make_uci = |n1: &str, n2: &str, port1: u16, include_old_refs: bool| {
            let e1 = mk_entry(n1, "162.159.198.1", port1, PRIV1, PUB1);
            let e2 = mk_entry(n2, "162.159.198.2", 8443, PRIV2, PUB2);
            let ref_n1 = if include_old_refs { "warp-AMS-old" } else { n1 };
            let bs = serde_json::json!({
                "bal_prio": {
                    "outbound_group_levels": [format!("srv:{ref_n1}"), format!("srv:{n2}"), "direct"]
                }
            })
            .to_string();
            format!(
                "config outbound_source 'src_mq_ren'\n\
                 \toption enabled '1'\n\
                 \toption name 'WarpRename'\n\
                 \toption source_type 'masque'\n\
                 \tlist masque_configs '{e1}'\n\
                 \tlist masque_configs '{e2}'\n\n\
                 config balancer 'bal_prio'\n\
                 \toption enabled '1'\n\
                 \toption name 'Failover'\n\
                 \toption balancer_type 'priority'\n\
                 \toption mode 'priority'\n\
                 \tlist outbound_group_levels 'srv:{ref_n1}'\n\
                 \tlist outbound_group_levels 'srv:{n2}'\n\n\
                 config section 'Main'\n\
                 \toption enabled '1'\n\
                 \toption label 'Main'\n\
                 \toption action 'proxy'\n\
                 \tlist outbound_source_refs 'src_mq_ren'\n\
                 \tlist balancer_refs 'bal_prio'\n\
                 \toption balancer_settings '{bs}'\n\
                 \tlist server_domain_rules '{ref_n1}=2ip.ru'\n"
            )
        };

        let tmp_dir =
            std::env::temp_dir().join(format!("tachyon_masque_rename_rt_{}", std::process::id()));
        let sub_dir = tmp_dir.join("subscriptions");
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&sub_dir).expect("mkdir sub");
        let uci_path = tmp_dir.join("tachyon");

        std::fs::write(&uci_path, make_uci("warp-AMS-old", "warp-FRA", 4443, false))
            .expect("write initial uci");
        let mut store = RouterStoreData::default();
        store.import_legacy_router_files_with_cache(&[uci_path.as_path()], &sub_dir);
        // Simulate Dashboard manual node selection persisted in memory/store (not written to UCI)
        store.sections[0].active_selected_tag = "warp-AMS-old".to_string();

        // Now rename node #1 AND change its port, simulating Save & Apply from Outbounds
        // while UCI still didn't contain active_selected_tag and referenced old name in one place.
        std::fs::write(&uci_path, make_uci("AMS-Edge-New", "warp-FRA", 9443, true))
            .expect("write renamed uci");
        store.import_legacy_router_files_with_cache(&[uci_path.as_path()], &sub_dir);
        let _ = std::fs::remove_dir_all(&tmp_dir);

        assert_eq!(store.sections[0].active_selected_tag, "AMS-Edge-New");
        assert_eq!(
            store.balancers[0].outbound_group_levels,
            vec!["srv:AMS-Edge-New", "srv:warp-FRA"]
        );
        assert_eq!(
            store.sections[0].server_domain_rules,
            vec!["AMS-Edge-New=2ip.ru"]
        );
        let bs_val: serde_json::Value =
            serde_json::from_str(&store.sections[0].balancer_settings).expect("bs json");
        assert_eq!(
            bs_val["bal_prio"]["outbound_group_levels"],
            serde_json::json!(["srv:AMS-Edge-New", "srv:warp-FRA", "direct"])
        );

        let compiled =
            crate::config_gen::compile_core_config(&store).expect("compile after rename");
        let obs = compiled["outbounds"].as_array().expect("outbounds");
        let sel = obs
            .iter()
            .find(|o| o["tag"] == "sel-Main")
            .expect("sel-Main");
        assert_eq!(sel["default"], "AMS-Edge-New");
        let prio = obs
            .iter()
            .find(|o| o["tag"] == "bal-Main-bal_prio")
            .expect("priority balancer");
        assert_eq!(
            prio["outbounds"],
            serde_json::json!(["AMS-Edge-New", "warp-FRA", "direct"])
        );
    }

    #[test]
    fn test_detect_server_country_rc3_bool_rollback_and_mode_roundtrip() {
        let rc3_bal: BalancerConfig = serde_json::from_value(json!({
            "id": "b1",
            "detect_server_country": false
        }))
        .expect("rc3 false");
        assert!(!rc3_bal.detect_server_country);
        assert_eq!(rc3_bal.effective_detect_server_country(), "none");
        assert!(
            rc3_bal.passive_check,
            "omitted passive_check must default true"
        );

        let rc4_grp: OutboundGroup = serde_json::from_value(json!({
            "id": "g1",
            "detect_server_country": "flag_emoji"
        }))
        .expect("rc4 string");
        assert!(rc4_grp.detect_server_country);
        assert_eq!(rc4_grp.effective_detect_server_country(), "");

        let rc4_none: BalancerConfig = serde_json::from_value(json!({
            "id": "b2",
            "detect_server_country": "none"
        }))
        .expect("rc4 none string");
        assert!(!rc4_none.detect_server_country);
        assert_eq!(rc4_none.effective_detect_server_country(), "none");

        let serialized = serde_json::to_value(&rc4_grp).expect("serialize rc3-compat");
        assert_eq!(serialized["detect_server_country"], json!(true));
        assert!(serialized.get("detect_server_country_mode").is_none());

        assert!(BalancerConfig::default().detect_server_country);
        assert!(OutboundGroup::default().detect_server_country);

        let uci = json!({
            "b_flag": {
                ".type": "balancer",
                ".name": "b_flag",
                "detect_server_country": "flag_emoji"
            },
            "g_off": {
                ".type": "outbound_group",
                ".name": "g_off",
                "detect_server_country": "none"
            },
            "g_cis": {
                ".type": "outbound_group",
                ".name": "g_cis",
                "detect_server_country": "country_is"
            }
        });
        let mut store = RouterStoreData::default();
        store.import_from_json_sections(uci.as_object().unwrap());

        let b_flag = store.balancers.iter().find(|b| b.id == "b_flag").unwrap();
        assert!(b_flag.detect_server_country);
        assert_eq!(b_flag.detect_server_country_mode, "flag_emoji");
        assert_eq!(b_flag.effective_detect_server_country(), "flag_emoji");

        let g_off = store
            .outbound_groups
            .iter()
            .find(|g| g.id == "g_off")
            .unwrap();
        assert!(!g_off.detect_server_country);
        assert_eq!(g_off.effective_detect_server_country(), "none");

        let g_cis = store
            .outbound_groups
            .iter()
            .find(|g| g.id == "g_cis")
            .unwrap();
        assert!(g_cis.detect_server_country);
        assert_eq!(g_cis.effective_detect_server_country(), "country_is");

        let exported = sync_store_to_json_sections(&store, None);
        assert_eq!(exported["b_flag"]["detect_server_country"], "flag_emoji");
        assert_eq!(exported["g_off"]["detect_server_country"], "none");
        assert_eq!(exported["g_cis"]["detect_server_country"], "country_is");
        assert!(
            exported["b_flag"]
                .get("detect_server_country_mode")
                .is_none()
        );
    }

    #[test]
    fn test_partial_uci_preserves_omitted_fallback_dns_and_list_proxy_and_defaults() {
        let mut store = RouterStoreData::default();
        store.settings.dns_fallback_servers = vec!["9.9.9.9".to_string()];
        store.settings.fallback_dns_server = "1.0.0.1".to_string();
        store.settings.download_lists_via_proxy = true;
        store.settings.download_lists_via_proxy_section = "Main".to_string();

        let partial_blocks = vec![
            LegacyUciBlock {
                kind: "settings".to_string(),
                name: "settings".to_string(),
                options: HashMap::from([("disable_quic".to_string(), "1".to_string())]),
                lists: HashMap::new(),
            },
            LegacyUciBlock {
                kind: "condition".to_string(),
                name: "cond_default".to_string(),
                options: HashMap::from([("name".to_string(), "Geo".to_string())]),
                lists: HashMap::from([("geoip_country".to_string(), vec!["ru".to_string()])]),
            },
            LegacyUciBlock {
                kind: "section".to_string(),
                name: "sec_default".to_string(),
                options: HashMap::from([("action".to_string(), "proxy".to_string())]),
                lists: HashMap::new(),
            },
        ];
        store.import_from_blocks_with_cache(&partial_blocks, Path::new("/nonexistent"));

        assert_eq!(
            store.settings.dns_fallback_servers,
            vec!["9.9.9.9".to_string()]
        );
        assert_eq!(store.settings.fallback_dns_server, "1.0.0.1");
        assert!(store.settings.download_lists_via_proxy);
        assert_eq!(store.settings.download_lists_via_proxy_section, "Main");
        assert!(store.settings.disable_quic);
        assert_eq!(store.settings.disable_quic_mode, "all");

        let cond = store
            .conditions
            .iter()
            .find(|c| c.id == "cond_default")
            .unwrap();
        assert_eq!(cond.geoip_mode, "include");
        let sec = store
            .sections
            .iter()
            .find(|s| s.id == "sec_default")
            .unwrap();
        assert_eq!(sec.section_filter_mode, "disabled");
    }

    #[test]
    fn test_condition_client_ips_removal_survives_uci_roundtrip() {
        let mut store = RouterStoreData::default();
        let initial = serde_json::json!({
            "cond_lan": {
                ".type": "condition",
                ".name": "cond_lan",
                ".index": 0,
                "name": "LAN clients",
                "condition_type": "atomic",
                "source_ip_cidr": ["192.168.10.240", "192.168.10.122"]
            }
        });
        store.import_from_json_sections(initial.as_object().unwrap());
        let cond = |s: &RouterStoreData| {
            s.conditions
                .iter()
                .find(|c| c.id == "cond_lan")
                .expect("cond_lan")
                .client_ips
                .clone()
        };
        assert_eq!(
            cond(&store),
            vec!["192.168.10.240".to_string(), "192.168.10.122".to_string()]
        );

        let exported = sync_store_to_json_sections(&store, Some(&initial));
        assert_eq!(
            exported["cond_lan"]["source_ip_cidr"],
            serde_json::json!(["192.168.10.240", "192.168.10.122"])
        );
        assert!(
            exported["cond_lan"].get("client_ips").is_none(),
            "UCI mirror must not emit the store-only client_ips key"
        );

        // The UI rewrites the whole list, removing one address. An older build
        // may have left `client_ips` in the mirror; it must not win.
        let mut edited = exported.clone();
        edited["cond_lan"]["source_ip_cidr"] = serde_json::json!(["192.168.10.122"]);
        edited["cond_lan"]["client_ips"] = serde_json::json!(["192.168.10.240", "192.168.10.122"]);
        store.import_from_json_sections(edited.as_object().unwrap());
        assert_eq!(cond(&store), vec!["192.168.10.122".to_string()]);

        let reexported = sync_store_to_json_sections(&store, Some(&edited));
        assert_eq!(
            reexported["cond_lan"]["source_ip_cidr"],
            serde_json::json!(["192.168.10.122"])
        );
        assert!(reexported["cond_lan"].get("client_ips").is_none());

        // Clearing the list must stay cleared even with a stale `client_ips` key.
        let mut cleared = edited.clone();
        cleared["cond_lan"]["source_ip_cidr"] = serde_json::json!([]);
        store.import_from_json_sections(cleared.as_object().unwrap());
        assert!(cond(&store).is_empty());
    }

    #[test]
    fn test_show_router_connections_defaults_off_and_roundtrips_uci() {
        let store = RouterStoreData::default();
        assert!(!store.settings.show_router_connections);

        let mut legacy = serde_json::to_value(&store).unwrap();
        legacy["settings"]
            .as_object_mut()
            .unwrap()
            .remove("show_router_connections");
        let restored: RouterStoreData = serde_json::from_value(legacy).unwrap();
        assert!(!restored.settings.show_router_connections);

        let exported = sync_store_to_json_sections(&store, None);
        assert_eq!(
            exported["settings"]["show_router_connections"], "0",
            "default must stay disabled so existing behaviour is unchanged"
        );

        let mut enabled = store;
        enabled.settings.show_router_connections = true;
        let exported = sync_store_to_json_sections(&enabled, None);
        assert_eq!(exported["settings"]["show_router_connections"], "1");

        let mut imported = RouterStoreData::default();
        imported.import_from_json_sections(exported.as_object().unwrap());
        assert!(imported.settings.show_router_connections);
    }

    #[test]
    fn test_sync_store_to_json_sections_disable_quic_rc3_upgrade_consistency() {
        let mut store = RouterStoreData::default();
        store.settings.disable_quic = true;
        store.settings.disable_quic_mode = "off".to_string();
        let exported = sync_store_to_json_sections(&store, None);
        assert_eq!(exported["settings"]["disable_quic"], "all");

        store.settings.disable_quic_mode = "tunneled".to_string();
        let exported_tunneled = sync_store_to_json_sections(&store, None);
        assert_eq!(exported_tunneled["settings"]["disable_quic"], "tunneled");
    }

    #[test]
    fn test_uci_disable_quic_overrides_stale_disable_quic_mode() {
        for (quic_val, mode_val, exp_flag, exp_mode) in [
            ("tunneled", "off", true, "tunneled"),
            ("all", "off", true, "all"),
            ("1", "off", true, "all"),
            ("1", "tunneled", true, "tunneled"),
            ("0", "tunneled", false, "off"),
        ] {
            let mut store = RouterStoreData::default();
            let uci = json!({
                "settings": {
                    ".type": "settings",
                    ".name": "settings",
                    "disable_quic": quic_val,
                    "disable_quic_mode": mode_val
                }
            });
            store.import_from_json_sections(uci.as_object().unwrap());
            assert_eq!(
                store.settings.disable_quic, exp_flag,
                "case ({quic_val}, {mode_val})"
            );
            assert_eq!(
                store.settings.disable_quic_mode, exp_mode,
                "case ({quic_val}, {mode_val})"
            );
        }
    }

    #[test]
    fn test_outbound_group_include_outbounds_preserves_spaces() {
        let mut store = RouterStoreData::default();
        let uci = json!({
            "Ai_eu": {
                ".type": "outbound_group",
                ".name": "Ai_eu",
                "name": "Ai EU",
                "source_refs": ["sub_main"],
                "filter_mode": "include",
                "include_outbounds": "🇩🇪 Germany #1"
            }
        });
        store.import_from_json_sections(uci.as_object().unwrap());
        let grp = store
            .outbound_groups
            .iter()
            .find(|g| g.id == "Ai_eu")
            .expect("Ai_eu group");
        assert_eq!(grp.include_servers, vec!["🇩🇪 Germany #1".to_string()]);
    }

    #[test]
    fn test_priority_level_include_and_exclude_outbounds_preserve_spaces() {
        let mut store = RouterStoreData::default();
        let blocks = vec![
            LegacyUciBlock {
                kind: "balancer".to_string(),
                name: "bal_discord".to_string(),
                options: HashMap::from([
                    ("enabled".to_string(), "1".to_string()),
                    ("name".to_string(), "Discord Prio".to_string()),
                    ("mode".to_string(), "priority".to_string()),
                ]),
                lists: HashMap::new(),
            },
            LegacyUciBlock {
                kind: "priority_level".to_string(),
                name: "dc_ee".to_string(),
                options: HashMap::from([
                    ("enabled".to_string(), "1".to_string()),
                    ("group".to_string(), "bal_discord".to_string()),
                    ("name".to_string(), "Финляндия".to_string()),
                    ("filter_mode".to_string(), "include".to_string()),
                    (
                        "include_outbounds".to_string(),
                        "🇫🇮 🚀 Финляндия".to_string(),
                    ),
                    ("exclude_outbounds".to_string(), "🇩🇪 Slow Node".to_string()),
                ]),
                lists: HashMap::new(),
            },
            LegacyUciBlock {
                kind: "priority_level".to_string(),
                name: "dc_nl".to_string(),
                options: HashMap::from([
                    ("enabled".to_string(), "1".to_string()),
                    ("group".to_string(), "bal_discord".to_string()),
                    ("name".to_string(), "Нидерланды".to_string()),
                    ("server_name".to_string(), "🇳🇱 Game Node".to_string()),
                    ("exclude_servers".to_string(), "🇸🇪 Legacy Node".to_string()),
                ]),
                lists: HashMap::new(),
            },
        ];
        store.import_from_blocks_with_cache(&blocks, Path::new("/nonexistent"));
        let grp_ee = store
            .outbound_groups
            .iter()
            .find(|g| g.id == "dc_ee")
            .expect("dc_ee outbound_group");
        assert_eq!(grp_ee.include_servers, vec!["🇫🇮 🚀 Финляндия".to_string()]);
        assert_eq!(grp_ee.exclude_servers, vec!["🇩🇪 Slow Node".to_string()]);

        let grp_nl = store
            .outbound_groups
            .iter()
            .find(|g| g.id == "dc_nl")
            .expect("dc_nl outbound_group");
        assert_eq!(grp_nl.include_servers, vec!["🇳🇱 Game Node".to_string()]);
        assert_eq!(grp_nl.exclude_servers, vec!["🇸🇪 Legacy Node".to_string()]);
    }

    #[test]
    fn test_import_preserves_active_selected_tag_over_legacy_selector_state() {
        let mut store = RouterStoreData {
            sections: vec![
                RoutingSection {
                    id: "SecA".to_string(),
                    enabled: true,
                    action: "proxy".to_string(),
                    connection_type: "vless".to_string(),
                    section_selection_mode: "default".to_string(),
                    active_selected_tag: "Node A".to_string(),
                    ..Default::default()
                },
                RoutingSection {
                    id: "SecB".to_string(),
                    enabled: true,
                    action: "proxy".to_string(),
                    connection_type: "vless".to_string(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        let blocks = vec![
            LegacyUciBlock {
                kind: "section".to_string(),
                name: "SecA".to_string(),
                options: HashMap::from([
                    ("enabled".to_string(), "1".to_string()),
                    ("action".to_string(), "proxy".to_string()),
                    ("connection_type".to_string(), "vless".to_string()),
                    ("section_selection_mode".to_string(), "default".to_string()),
                ]),
                lists: HashMap::new(),
            },
            LegacyUciBlock {
                kind: "section".to_string(),
                name: "SecB".to_string(),
                options: HashMap::from([
                    ("enabled".to_string(), "1".to_string()),
                    ("action".to_string(), "proxy".to_string()),
                    ("connection_type".to_string(), "vless".to_string()),
                ]),
                lists: HashMap::new(),
            },
        ];

        store.import_from_blocks_with_cache(&blocks, Path::new("/nonexistent"));
        let sec_a = store.sections.iter().find(|s| s.id == "SecA").unwrap();
        assert_eq!(sec_a.active_selected_tag, "Node A");

        let explicit_blocks = vec![LegacyUciBlock {
            kind: "section".to_string(),
            name: "SecA".to_string(),
            options: HashMap::from([
                ("enabled".to_string(), "1".to_string()),
                ("action".to_string(), "proxy".to_string()),
                ("connection_type".to_string(), "vless".to_string()),
                ("active_selected_tag".to_string(), "Node C".to_string()),
            ]),
            lists: HashMap::new(),
        }];
        store.import_from_blocks_with_cache(&explicit_blocks, Path::new("/nonexistent"));
        let sec_a_updated = store.sections.iter().find(|s| s.id == "SecA").unwrap();
        assert_eq!(sec_a_updated.active_selected_tag, "Node C");
    }

    #[test]
    fn test_warp_proxy_section_uci_sync_partial_and_full_reset() {
        let mut store = RouterStoreData::default();
        let initial_blocks = vec![LegacyUciBlock {
            kind: "settings".to_string(),
            name: "settings".to_string(),
            options: HashMap::from([("warp_proxy_section".to_string(), " sec_vpn ".to_string())]),
            lists: HashMap::new(),
        }];
        store.import_from_blocks_with_cache(&initial_blocks, Path::new("/nonexistent"));
        assert_eq!(store.settings.warp_proxy_section, "sec_vpn");

        // Partial update without warp_proxy_section key preserves it.
        let partial_blocks = vec![
            LegacyUciBlock {
                kind: "settings".to_string(),
                name: "settings".to_string(),
                options: HashMap::from([("disable_quic".to_string(), "1".to_string())]),
                lists: HashMap::new(),
            },
            LegacyUciBlock {
                kind: "section".to_string(),
                name: "sec_vpn".to_string(),
                options: HashMap::from([("action".to_string(), "proxy".to_string())]),
                lists: HashMap::new(),
            },
        ];
        store.import_from_blocks_with_cache(&partial_blocks, Path::new("/nonexistent"));
        assert_eq!(store.settings.warp_proxy_section, "sec_vpn");

        // Full snapshot reset with omitted warp_proxy_section clears it to empty string.
        let reset_blocks = vec![
            LegacyUciBlock {
                kind: "settings".to_string(),
                name: "settings".to_string(),
                options: HashMap::from([("proxy_mode".to_string(), "tproxy".to_string())]),
                lists: HashMap::new(),
            },
            LegacyUciBlock {
                kind: "section".to_string(),
                name: "sec_vpn".to_string(),
                options: HashMap::from([("action".to_string(), "proxy".to_string())]),
                lists: HashMap::new(),
            },
        ];
        store.import_from_blocks_impl(&reset_blocks, Path::new("/nonexistent"), true);
        assert_eq!(store.settings.warp_proxy_section, "");
    }

    #[test]
    fn test_issue_540_multiline_regex_with_commas_and_quantifiers() {
        let raw = r#"
config condition 'media_tv'
	option community_subnets '1'
	option condition_type 'atomic'
	option domain 'regex:(^|\.)kinovibe[0-9]*\.[a-z]+$,
regex:(^|\.)google\.com$,
regex:(^|\.)example[0-9]{1,3}\.com$,
regex:(^|\.)(browserleaks)\.com$'
	option enabled '1'
	option name 'Media TV'
"#;
        let blocks = parse_legacy_uci_blocks(raw);
        let mut store = RouterStoreData::default();
        store.import_from_blocks_with_cache(&blocks, Path::new("/nonexistent"));
        let cond = store
            .conditions
            .iter()
            .find(|c| c.id == "media_tv")
            .expect("media_tv imported");
        assert_eq!(
            cond.domains,
            vec![
                r"regex:(^|\.)kinovibe[0-9]*\.[a-z]+$",
                r"regex:(^|\.)google\.com$",
                r"regex:(^|\.)example[0-9]{1,3}\.com$",
                r"regex:(^|\.)(browserleaks)\.com$",
            ]
        );
    }

    #[test]
    fn test_issue_534_and_538_tor_default_port_and_ncsi_fakeip_exclude() {
        let store = RouterStoreData::default();
        assert!(
            store
                .settings
                .fakeip_exclude
                .iter()
                .any(|d| d == "dns.msftncsi.com")
        );
        assert!(
            store
                .settings
                .fakeip_exclude
                .iter()
                .any(|d| d == "network-test.debian.org")
        );
        assert!(
            store
                .settings
                .fakeip_exclude
                .iter()
                .any(|d| d == "captive.apple.com")
        );

        let payload = serde_json::json!({
            "src_tor": {
                ".type": "outbound_source",
                ".name": "src_tor",
                "enabled": "1",
                "name": "Tor Local",
                "source_type": "tor"
            }
        });
        let mut s2 = RouterStoreData::default();
        s2.import_from_json_sections(payload.as_object().unwrap());
        let tor = s2
            .outbound_sources
            .iter()
            .find(|s| s.id == "src_tor")
            .expect("src_tor preserved");
        assert_eq!(tor.source_type, "tor");
        assert_eq!(tor.tor_socks_port, 9050);

        let roundtrip = sync_store_to_json_sections(&s2, None);
        let rt_map = roundtrip.as_object().unwrap();
        assert_eq!(rt_map["src_tor"]["source_type"], "tor");
        assert_eq!(rt_map["src_tor"]["tor_socks_port"], "9050");
    }

    #[test]
    fn test_issue_567_uci_import_remote_and_local_list_aliases_on_section_and_condition() {
        let raw = r#"
config condition 'cond_discord'
	option name 'Discord Condition'
	list remote_domain_lists 'https://example.test/remote-domains.lst'
	list local_domain_lists '/etc/tachyon/local-domains.lst'
	list remote_subnet_lists 'https://example.test/remote-subnets.lst'
	list local_subnet_lists '/etc/tachyon/local-subnets.lst'

config section 'Discord'
	option enabled '1'
	option action 'connection'
	list remote_domain_lists 'https://example.test/sec-remote-domains.lst'
	list local_domain_lists '/etc/tachyon/sec-local-domains.lst'
	list remote_subnet_lists 'https://example.test/sec-remote-subnets.lst'
	list local_subnet_lists '/etc/tachyon/sec-local-subnets.lst'
"#;
        let blocks = parse_legacy_uci_blocks(raw);
        let mut store = RouterStoreData::default();
        store.import_from_blocks_with_cache(&blocks, Path::new("/nonexistent"));

        let cond = store
            .conditions
            .iter()
            .find(|c| c.id == "cond_discord")
            .expect("cond_discord imported");
        assert_eq!(
            cond.rule_set,
            vec![
                "https://example.test/remote-domains.lst",
                "/etc/tachyon/local-domains.lst"
            ]
        );
        assert_eq!(
            cond.domain_ip_lists,
            vec![
                "https://example.test/remote-subnets.lst",
                "/etc/tachyon/local-subnets.lst"
            ]
        );

        let sec = store
            .sections
            .iter()
            .find(|s| s.id == "Discord")
            .expect("Discord section imported");
        assert_eq!(
            sec.rule_set_urls,
            vec![
                "https://example.test/sec-remote-domains.lst",
                "/etc/tachyon/sec-local-domains.lst"
            ]
        );
        assert_eq!(
            sec.domain_ip_lists,
            vec![
                "https://example.test/sec-remote-subnets.lst",
                "/etc/tachyon/sec-local-subnets.lst"
            ]
        );
    }

    #[test]
    fn test_anycast_ip_overrides_uci_json_roundtrip() {
        let raw = r#"
config section 'discord_tcp'
	option enabled '1'
	option action 'desync'
	list anycast_ip_overrides 'media.discordapp.net=162.159.135.232'
	list anycast_ip_overrides '162.159.135.233 cdn.discordapp.com'
"#;
        let blocks = parse_legacy_uci_blocks(raw);
        let mut store = RouterStoreData::default();
        store.import_from_blocks_with_cache(&blocks, Path::new("/nonexistent"));
        let sec = store
            .sections
            .iter()
            .find(|s| s.id == "discord_tcp")
            .expect("discord_tcp section");
        assert_eq!(
            sec.anycast_ip_overrides,
            vec![
                "media.discordapp.net=162.159.135.232",
                "162.159.135.233 cdn.discordapp.com",
            ]
        );

        let exported = sync_store_to_json_sections(&store, None);
        let sec_json = exported
            .get("discord_tcp")
            .and_then(|v| v.as_object())
            .expect("exported discord_tcp");
        assert_eq!(
            sec_json.get("anycast_ip_overrides"),
            Some(&json!([
                "media.discordapp.net=162.159.135.232",
                "162.159.135.233 cdn.discordapp.com",
            ]))
        );
    }

    #[test]
    fn test_component_backup_disabled_by_default() {
        assert!(!GlobalSettings::default().component_backup_enabled);
        let mut obj = serde_json::to_value(GlobalSettings::default())
            .expect("serialize default GlobalSettings");
        obj.as_object_mut()
            .expect("settings json object")
            .remove("component_backup_enabled");
        let parsed: GlobalSettings =
            serde_json::from_value(obj).expect("deserialize GlobalSettings without backup key");
        assert!(!parsed.component_backup_enabled);
    }

    #[test]
    fn test_web_sessions_tmpfs_persist_and_load_roundtrip() {
        let dir = std::env::temp_dir().join(format!("tachyon_web_sess_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let now = 1_700_000_000i64;
        let mut sessions = HashMap::new();
        sessions.insert("valid-tok".to_string(), now + 3600);
        sessions.insert("expired-tok".to_string(), now - 10);
        let mut users = HashMap::new();
        users.insert("valid-tok".to_string(), "root".to_string());
        users.insert("expired-tok".to_string(), "old".to_string());

        persist_web_sessions_in(&dir, &sessions, &users, now);
        assert!(web_sessions_path_in(&dir).is_file());

        let (loaded_s, loaded_u) = load_web_sessions_in(&dir, now);
        assert_eq!(loaded_s.get("valid-tok"), Some(&(now + 3600)));
        assert_eq!(loaded_u.get("valid-tok").map(String::as_str), Some("root"));
        assert!(!loaded_s.contains_key("expired-tok"));
        assert!(!loaded_u.contains_key("expired-tok"));

        // Clearing active sessions removes the file.
        persist_web_sessions_in(&dir, &HashMap::new(), &HashMap::new(), now);
        assert!(!web_sessions_path_in(&dir).exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_light_lossless_store_roundtrip() {
        let mut settings_val = serde_json::to_value(GlobalSettings::default()).unwrap();
        settings_val["preferred_edition"] = Value::String("light".to_string());
        settings_val["preferred_core_edition"] = Value::String("light".to_string());
        let full_json = serde_json::json!({
            "settings": settings_val,
            "servers": [{
                "id": "srv_1",
                "enabled": true,
                "label": "Home VLESS",
                "protocol": "vless",
                "listen_port": 8443
            }],
            "profiles": [{
                "id": "prof_kids",
                "enabled": true,
                "label": "Kids"
            }],
            "schedules": [{
                "id": "sched_1",
                "enabled": true,
                "label": "Bedtime"
            }],
            "guest_mode": {
                "enabled": true,
                "mode": "isolated"
            },
            "telegram": {
                "enabled": true,
                "bot_token": "123:ABC",
                "router_name": "LivingRoom"
            },
            "device_registry": {
                "aa:bb:cc:dd:ee:ff": {
                    "custom_name": "phone"
                }
            }
        })
        .to_string();

        let mut loaded: RouterStoreData =
            serde_json::from_str(&full_json).expect("deserialize full json into current edition");
        assert_eq!(loaded.preserved_servers_counts(), (1, 1));
        assert_eq!(loaded.preserved_profiles_count(), 1);
        assert_eq!(loaded.preserved_schedules_count(), 1);
        assert!(loaded.is_guest_mode_enabled());
        assert!(loaded.is_telegram_enabled());
        assert_eq!(loaded.preserved_telegram_router_name(), "LivingRoom");

        loaded.outbound_sources.push(OutboundSource {
            id: "src_1".to_string(),
            name: "My Node".to_string(),
            ..Default::default()
        });
        let saved_from_light = serde_json::to_string(&loaded).expect("serialize after light edit");
        let reloaded_val: Value =
            serde_json::from_str(&saved_from_light).expect("parse back as generic json");

        assert_eq!(
            reloaded_val["outbound_sources"].as_array().unwrap().len(),
            1
        );
        assert_eq!(reloaded_val["outbound_sources"][0]["name"], "My Node");
        assert_eq!(reloaded_val["servers"][0]["id"], "srv_1");
        assert_eq!(reloaded_val["servers"][0]["label"], "Home VLESS");
        assert_eq!(reloaded_val["servers"][0]["listen_port"], 8443);
        assert_eq!(reloaded_val["profiles"][0]["id"], "prof_kids");
        assert_eq!(reloaded_val["schedules"][0]["id"], "sched_1");
        assert_eq!(reloaded_val["guest_mode"]["enabled"], true);
        assert_eq!(reloaded_val["guest_mode"]["mode"], "isolated");
        assert_eq!(reloaded_val["telegram"]["enabled"], true);
        assert_eq!(reloaded_val["telegram"]["bot_token"], "123:ABC");
        assert_eq!(reloaded_val["telegram"]["router_name"], "LivingRoom");
        assert_eq!(
            reloaded_val["device_registry"]["aa:bb:cc:dd:ee:ff"]["custom_name"],
            "phone"
        );
        assert_eq!(reloaded_val["settings"]["preferred_edition"], "light");
        assert_eq!(reloaded_val["settings"]["preferred_core_edition"], "light");
    }

    #[test]
    fn test_apply_selective_tproxy_default_v1_migrates_once_and_respects_manual_off() {
        let mut store = RouterStoreData::factory_defaults();
        store
            .applied_migrations
            .retain(|m| m != "selective_tproxy_default_v1");
        store.settings.selective_tproxy = false;

        assert!(store.apply_selective_tproxy_default_v1());
        assert!(store.settings.selective_tproxy);
        assert!(
            store
                .applied_migrations
                .iter()
                .any(|m| m == "selective_tproxy_default_v1")
        );

        // User explicitly disables selective_tproxy afterwards: migration must not override it again.
        store.settings.selective_tproxy = false;
        assert!(!store.apply_selective_tproxy_default_v1());
        assert!(!store.settings.selective_tproxy);
    }

    #[test]
    fn test_apply_disable_luci_launcher_auto_open_v1_migrates_once_and_respects_manual_on() {
        let mut store = RouterStoreData::factory_defaults();
        store
            .applied_migrations
            .retain(|m| m != "disable_luci_launcher_auto_open_v1");
        store.settings.luci_launcher_auto_open = true;

        assert!(store.apply_disable_luci_launcher_auto_open_v1());
        assert!(!store.settings.luci_launcher_auto_open);
        assert!(
            store
                .applied_migrations
                .iter()
                .any(|m| m == "disable_luci_launcher_auto_open_v1")
        );

        // User explicitly re-enables auto-open afterwards: migration must not override it again.
        store.settings.luci_launcher_auto_open = true;
        assert!(!store.apply_disable_luci_launcher_auto_open_v1());
        assert!(store.settings.luci_launcher_auto_open);
    }

    #[test]
    fn test_awg_multi_address_and_reserved_uci_json_roundtrip() {
        let uci = "\
config outbound_source 'awg_warp'
\toption enabled '1'
\toption name 'AWG WARP'
\toption source_type 'awg'
\toption wg_endpoint '162.159.192.1:2408'
\toption wg_private_key 'PRIV=='
\toption wg_peer_public_key 'PUB=='
\tlist awg_local_address '172.16.0.2/32'
\tlist awg_local_address '2606:4700:110:8a36::1/128'
\toption awg_reserved '12,34,56'
\toption awg_jc '4'
\toption awg_jmin '40'
\toption awg_jmax '70'
";
        let parsed = parse_uci_text_to_json_sections(uci);
        let mut store = RouterStoreData::default();
        store.import_from_json_sections(&parsed);
        let awg = store
            .outbound_sources
            .iter()
            .find(|s| s.id == "awg_warp")
            .expect("awg_warp source");
        assert_eq!(
            awg.wg_local_address,
            "172.16.0.2/32, 2606:4700:110:8a36::1/128"
        );
        assert_eq!(awg.wg_reserved, "12, 34, 56");

        let exported = sync_store_to_json_sections(&store, None);
        assert_eq!(
            exported["awg_warp"]["awg_local_address"],
            serde_json::json!(["172.16.0.2/32", "2606:4700:110:8a36::1/128"])
        );
        assert_eq!(exported["awg_warp"]["awg_reserved"], "12, 34, 56");
        assert_eq!(exported["awg_warp"]["wg_reserved"], "12, 34, 56");

        // Re-import from exported JSON sections: both IPv4+IPv6 and reserved must survive.
        let mut reimported = RouterStoreData::default();
        reimported.import_from_json_sections(exported.as_object().unwrap());
        let awg2 = reimported
            .outbound_sources
            .iter()
            .find(|s| s.id == "awg_warp")
            .expect("reimported awg_warp");
        assert_eq!(
            awg2.wg_local_address,
            "172.16.0.2/32, 2606:4700:110:8a36::1/128"
        );
        assert_eq!(awg2.wg_reserved, "12, 34, 56");

        // Clearing awg_reserved / awg_local_address explicitly must not resurrect stale wg_* keys.
        let mut cleared = exported.clone();
        cleared["awg_warp"]["awg_reserved"] = serde_json::json!("");
        cleared["awg_warp"]["awg_local_address"] = serde_json::json!([]);
        let mut cleared_store = RouterStoreData::default();
        cleared_store.import_from_json_sections(cleared.as_object().unwrap());
        let awg_cleared = cleared_store
            .outbound_sources
            .iter()
            .find(|s| s.id == "awg_warp")
            .expect("cleared awg_warp");
        assert!(awg_cleared.wg_reserved.is_empty());
        assert!(awg_cleared.wg_local_address.is_empty());
        let cleared_exported = sync_store_to_json_sections(&cleared_store, Some(&cleared));
        assert!(cleared_exported["awg_warp"].get("awg_reserved").is_none());
        assert!(cleared_exported["awg_warp"].get("wg_reserved").is_none());
        assert!(
            cleared_exported["awg_warp"]
                .get("awg_local_address")
                .is_none()
        );
        assert!(
            cleared_exported["awg_warp"]
                .get("wg_local_address")
                .is_none()
        );
    }

    #[test]
    fn test_warp_local_address_uci_json_roundtrip() {
        let uci = "\
config outbound_source 'warp_ui'
\toption enabled '1'
\toption name 'WARP UI'
\toption source_type 'warp'
\toption warp_server '162.159.192.1'
\toption warp_server_port '2408'
\toption warp_private_key 'WPRIV=='
\toption warp_peer_public_key 'WPUB=='
\tlist warp_local_address '172.16.0.2/32'
\tlist warp_local_address '2606:4700:110:8a36::2/128'
\toption warp_reserved '7,8,9'
";
        let parsed = parse_uci_text_to_json_sections(uci);
        let mut store = RouterStoreData::default();
        store.import_from_json_sections(&parsed);

        let warp = store
            .outbound_sources
            .iter()
            .find(|s| s.id == "warp_ui")
            .expect("warp_ui source");
        assert_eq!(warp.warp_ipv4, "172.16.0.2/32");
        assert_eq!(warp.warp_ipv6, "2606:4700:110:8a36::2/128");
        assert_eq!(
            warp.wg_local_address,
            "172.16.0.2/32, 2606:4700:110:8a36::2/128"
        );

        let exported = sync_store_to_json_sections(&store, None);
        assert_eq!(
            exported["warp_ui"]["warp_local_address"],
            serde_json::json!(["172.16.0.2/32", "2606:4700:110:8a36::2/128"])
        );

        // Editing warp_local_address to IPv4-only must override stale warp_ipv4/warp_ipv6.
        let mut edited = exported.clone();
        edited["warp_ui"]["warp_local_address"] = serde_json::json!(["172.16.0.9/32"]);
        edited["warp_ui"]["warp_ipv4"] = serde_json::json!("172.16.0.2/32");
        edited["warp_ui"]["warp_ipv6"] = serde_json::json!("2606:4700:110:8a36::2/128");
        let mut store2 = RouterStoreData::default();
        store2.import_from_json_sections(edited.as_object().unwrap());
        let warp2 = store2
            .outbound_sources
            .iter()
            .find(|s| s.id == "warp_ui")
            .expect("warp_ui after edit");
        assert_eq!(warp2.warp_ipv4, "172.16.0.9/32");
        assert!(warp2.warp_ipv6.is_empty());
        assert_eq!(warp2.wg_local_address, "172.16.0.9/32");

        let reexported = sync_store_to_json_sections(&store2, Some(&edited));
        assert_eq!(
            reexported["warp_ui"]["warp_local_address"],
            serde_json::json!(["172.16.0.9/32"])
        );

        // Clearing warp_local_address must clear all tunnel addresses and omit stale key.
        let mut cleared = reexported.clone();
        cleared["warp_ui"]["warp_local_address"] = serde_json::json!([]);
        let mut store3 = RouterStoreData::default();
        store3.import_from_json_sections(cleared.as_object().unwrap());
        let warp3 = store3
            .outbound_sources
            .iter()
            .find(|s| s.id == "warp_ui")
            .expect("warp_ui after clear");
        assert!(warp3.warp_ipv4.is_empty());
        assert!(warp3.warp_ipv6.is_empty());
        assert!(warp3.wg_local_address.is_empty());
        let cleared_exported = sync_store_to_json_sections(&store3, Some(&cleared));
        assert!(
            cleared_exported["warp_ui"]
                .get("warp_local_address")
                .is_none()
        );

        // Connection wizard scalar `option warp_local_address` (IPv4) + separate `option warp_ipv6`
        // (without `warp_ipv4` or list form) must preserve IPv6.
        let wizard_uci = "\
config outbound_source 'warp_wizard'
\toption enabled '1'
\toption name 'WARP Wizard'
\toption source_type 'warp'
\toption warp_server '162.159.192.1'
\toption warp_server_port '2408'
\toption warp_private_key 'WPRIV=='
\toption warp_peer_public_key 'WPUB=='
\toption warp_local_address '172.16.0.2/32'
\toption warp_ipv6 '2606:4700:110:8a36::5/128'
";
        let wizard_parsed = parse_uci_text_to_json_sections(wizard_uci);
        let mut wizard_store = RouterStoreData::default();
        wizard_store.import_from_json_sections(&wizard_parsed);
        let warp_wiz = wizard_store
            .outbound_sources
            .iter()
            .find(|s| s.id == "warp_wizard")
            .expect("warp_wizard source");
        assert_eq!(warp_wiz.warp_ipv4, "172.16.0.2/32");
        assert_eq!(warp_wiz.warp_ipv6, "2606:4700:110:8a36::5/128");
        assert_eq!(
            warp_wiz.wg_local_address,
            "172.16.0.2/32, 2606:4700:110:8a36::5/128"
        );
    }

    #[test]
    fn test_condition_members_and_source_inbounds_uci_json_roundtrip() {
        let initial = serde_json::json!({
            "cond_inb": {
                ".type": "condition",
                ".name": "cond_inb",
                ".index": 0,
                "enabled": "1",
                "name": "Inbound Servers",
                "condition_type": "atomic",
                "source_inbounds": ["srv_vless", "srv_hy2"]
            },
            "cond_dom": {
                ".type": "condition",
                ".name": "cond_dom",
                ".index": 1,
                "enabled": "1",
                "name": "Domains",
                "condition_type": "atomic",
                "domain": ["example.org"]
            },
            "cond_comp": {
                ".type": "condition",
                ".name": "cond_comp",
                ".index": 2,
                "enabled": "1",
                "name": "Composite OR",
                "condition_type": "composite",
                "operator": "or",
                "members": ["cond_inb", "cond_dom", "cond_inb"]
            }
        });

        let mut store = RouterStoreData::default();
        store.import_from_json_sections(initial.as_object().unwrap());

        let inb = store
            .conditions
            .iter()
            .find(|c| c.id == "cond_inb")
            .expect("cond_inb");
        assert_eq!(
            inb.source_inbounds,
            vec!["srv_vless".to_string(), "srv_hy2".to_string()]
        );

        let comp = store
            .conditions
            .iter()
            .find(|c| c.id == "cond_comp")
            .expect("cond_comp");
        assert_eq!(comp.condition_type, "any");
        assert_eq!(
            comp.children,
            vec!["cond_inb".to_string(), "cond_dom".to_string()]
        );

        // Export back to JSON sections and verify UI keys (`condition_type=composite`, `operator=or`, `members`, `source_inbounds`).
        let exported = sync_store_to_json_sections(&store, Some(&initial));
        assert_eq!(
            exported["cond_inb"]["source_inbounds"],
            serde_json::json!(["srv_vless", "srv_hy2"])
        );
        assert_eq!(exported["cond_comp"]["condition_type"], "composite");
        assert_eq!(exported["cond_comp"]["operator"], "or");
        assert_eq!(
            exported["cond_comp"]["members"],
            serde_json::json!(["cond_inb", "cond_dom"])
        );
        assert_eq!(
            exported["cond_comp"]["children"],
            serde_json::json!(["cond_inb", "cond_dom"])
        );

        // Re-import edited members where UI removed one child (even if stale `children` remained).
        let mut edited = exported.clone();
        edited["cond_comp"]["members"] = serde_json::json!(["cond_inb"]);
        let mut store2 = RouterStoreData::default();
        store2.import_from_json_sections(edited.as_object().unwrap());
        let comp2 = store2
            .conditions
            .iter()
            .find(|c| c.id == "cond_comp")
            .expect("cond_comp after edit");
        assert_eq!(comp2.children, vec!["cond_inb".to_string()]);
        assert_eq!(comp2.condition_type, "any");
    }

    #[test]
    fn test_luci_launcher_settings_validation_and_roundtrip() {
        assert_eq!(validate_luci_launcher_url("").unwrap(), "");
        assert_eq!(validate_luci_launcher_url("   ").unwrap(), "");
        assert_eq!(
            validate_luci_launcher_url("HTTPS://panel.example.com:8443/ui").unwrap(),
            "https://panel.example.com:8443/ui"
        );
        assert_eq!(
            validate_luci_launcher_url("http://192.168.1.1:1680/").unwrap(),
            "http://192.168.1.1:1680/"
        );
        assert!(validate_luci_launcher_url("javascript:alert(1)").is_err());
        assert!(validate_luci_launcher_url("ftp://example.com").is_err());
        assert!(validate_luci_launcher_url("https://bad host.example").is_err());
        assert!(validate_luci_launcher_url("https://").is_err());

        let initial = serde_json::json!({
            "settings": {
                ".type": "settings",
                ".name": "settings",
                ".index": 0,
                "luci_launcher_url": "HTTPS://tachyon.example.com/panel",
                "luci_launcher_auto_open": "0"
            }
        });
        let mut store = RouterStoreData::default();
        store.import_from_json_sections(initial.as_object().unwrap());
        assert_eq!(
            store.settings.luci_launcher_url,
            "https://tachyon.example.com/panel"
        );
        assert!(!store.settings.luci_launcher_auto_open);

        let exported = sync_store_to_json_sections(&store, Some(&initial));
        assert_eq!(
            exported["settings"]["luci_launcher_url"],
            "https://tachyon.example.com/panel"
        );
        assert_eq!(exported["settings"]["luci_launcher_auto_open"], "0");

        // Clearing `luci_launcher_url` and re-enabling auto-open in config_sections.json resets them cleanly.
        let mut cleared = exported.clone();
        cleared["settings"]
            .as_object_mut()
            .unwrap()
            .remove("luci_launcher_url");
        cleared["settings"]["luci_launcher_auto_open"] = serde_json::json!("1");
        let mut store_cleared = RouterStoreData::default();
        store_cleared.import_from_json_sections(cleared.as_object().unwrap());
        assert_eq!(store_cleared.settings.luci_launcher_url, "");
        assert!(store_cleared.settings.luci_launcher_auto_open);
        assert!(!GlobalSettings::default().luci_launcher_auto_open);
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_inbound_reverse_proxy_fields_aliases_and_roundtrip() {
        let mut srv_rp: InboundServer = serde_json::from_value(serde_json::json!({
            "id": "srv_rp",
            "protocol": "vless",
            "listen": "127.0.0.1",
            "listen_port": 9443,
            "public_host": "vpn.example.com",
            "external_port": 443,
            "open_firewall_port": false,
            "reverse_proxy": true
        }))
        .expect("deserialize InboundServer aliases");
        assert_eq!(srv_rp.public_port, 443);
        assert!(srv_rp.behind_reverse_proxy);
        assert!(!srv_rp.open_firewall_port);
        assert!(srv_rp.is_loopback_listen());
        assert_eq!(srv_rp.effective_public_port(), 443);

        srv_rp.listen = "::1".to_string();
        assert!(srv_rp.is_loopback_listen());
        srv_rp.listen = "0.0.0.0".to_string();
        assert!(!srv_rp.is_loopback_listen());

        let mut store = RouterStoreData::default();
        store.servers.push(srv_rp);
        store.servers.push(InboundServer {
            id: "srv_direct".to_string(),
            enabled: true,
            protocol: "vless".to_string(),
            listen: "0.0.0.0".to_string(),
            listen_port: 8443,
            public_port: 0,
            open_firewall_port: true,
            behind_reverse_proxy: false,
            ..Default::default()
        });
        assert_eq!(store.servers[1].effective_public_port(), 8443);

        let exported = sync_store_to_json_sections(&store, None);
        assert_eq!(exported["srv_rp"]["public_port"], "443");
        assert_eq!(exported["srv_rp"]["behind_reverse_proxy"], "1");
        assert_eq!(exported["srv_rp"]["open_firewall_port"], "0");
        assert!(
            exported["srv_direct"].get("public_port").is_none(),
            "public_port=0 must not be serialized as \"0\" into config_sections.json"
        );

        let mut reimported = RouterStoreData::default();
        reimported.import_from_json_sections(exported.as_object().unwrap());
        let re_rp = reimported
            .servers
            .iter()
            .find(|s| s.id == "srv_rp")
            .expect("srv_rp reimported");
        assert_eq!(re_rp.public_port, 443);
        assert!(re_rp.behind_reverse_proxy);
        assert!(!re_rp.open_firewall_port);
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_json_inbound_defaults_open_firewall_port_false_across_reimport_issue_631() {
        let mut store = RouterStoreData::default();
        let sections = json!({
            "srv_lan_proxy": {
                ".type": "server",
                ".name": "srv_lan_proxy",
                "enabled": "1",
                "label": "LAN HTTPS Proxy",
                "protocol": "json_inbound",
                "listen": "0.0.0.0",
                "listen_port": "443",
                "inbound_json": "{\"type\":\"http\",\"tag\":\"srv-lan\",\"listen\":\"192.168.10.1\",\"listen_port\":8443}"
            }
        });
        store.import_from_json_sections(sections.as_object().unwrap());
        let srv = store
            .servers
            .iter()
            .find(|s| s.id == "srv_lan_proxy")
            .expect("json_inbound server");
        assert!(
            !srv.open_firewall_port,
            "json_inbound without explicit open_firewall_port must default to false"
        );
        let (eff_listen, eff_port, eff_proto) = srv.effective_firewall_listen_port_proto();
        assert_eq!(eff_listen, "192.168.10.1");
        assert_eq!(eff_port, 8443);
        assert_eq!(eff_proto, "http");
        assert!(InboundServer::is_non_wan_listen_addr(&eff_listen));
        assert!(InboundServer::is_non_wan_listen_addr("127.0.0.1"));
        assert!(InboundServer::is_non_wan_listen_addr("fd00::1"));
        assert!(!InboundServer::is_non_wan_listen_addr("0.0.0.0"));

        let exported = sync_store_to_json_sections(&store, None);
        assert_eq!(exported["srv_lan_proxy"]["open_firewall_port"], "0");
        let mut reimported = RouterStoreData::default();
        reimported.import_from_json_sections(exported.as_object().unwrap());
        let srv2 = reimported
            .servers
            .iter()
            .find(|s| s.id == "srv_lan_proxy")
            .expect("reimported json_inbound");
        assert!(!srv2.open_firewall_port);
    }

    #[tokio::test]
    async fn test_yaml_store_single_file_preserves_sub_nodes_comments_and_dataplane() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon-yaml-store-test-{}-{}",
            std::process::id(),
            unix_now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // 1. Seed legacy tachyon.json (with cached_nodes) + stale tachyon.known_good.json
        //    and verify live tachyon.json wins migration into a single tachyon.yaml without extra sub_cache files.
        let legacy_json_path = dir.join("tachyon.json");
        let legacy_lkg_path = dir.join("tachyon.known_good.json");
        let mut stale_lkg = RouterStoreData::factory_defaults();
        stale_lkg.settings.tun_mtu = 1280;
        std::fs::write(
            &legacy_lkg_path,
            serde_json::to_vec_pretty(&stale_lkg).unwrap(),
        )
        .unwrap();
        let mut seed = RouterStoreData::factory_defaults();
        seed.settings.tun_mtu = 1420;
        if let Some(src) = seed.outbound_sources.first_mut() {
            src.cached_nodes.push(ParsedProxyNode {
                tag: "sub-node-1".to_string(),
                protocol: "vless".to_string(),
                server: "1.2.3.4".to_string(),
                server_port: 443,
                country: "DE".to_string(),
                raw_uri: "vless://11111111-1111-1111-1111-111111111111@1.2.3.4:443".to_string(),
                outbound_json: serde_json::json!({
                    "type": "vless",
                    "tag": "sub-node-1",
                    "server": "1.2.3.4",
                    "server_port": 443,
                    "uuid": "11111111-1111-1111-1111-111111111111"
                }),
            });
        }
        std::fs::write(&legacy_json_path, serde_json::to_vec_pretty(&seed).unwrap()).unwrap();

        let yaml_path = dir.join("tachyon.yaml");
        let state = AppState::load_or_create(&yaml_path).expect("migrate legacy json to yaml");
        assert!(yaml_path.exists());
        assert!(dir.join("backup-pre-yaml").join("tachyon.json").exists());
        assert!(
            dir.join("backup-pre-yaml")
                .join("tachyon.known_good.json")
                .exists()
        );
        assert!(
            !dir.join(".tachyon.sub_cache.json").exists(),
            "cached_nodes must live inside unified tachyon.yaml without extra sub_cache files"
        );
        assert!(
            !legacy_json_path.exists(),
            "legacy tachyon.json must be removed after backup & migration"
        );
        assert!(
            !legacy_lkg_path.exists(),
            "legacy tachyon.known_good.json must be removed after backup & migration"
        );
        assert!(dir.join("tachyon.known_good.yaml").exists());
        assert!(state.lkg_path.ends_with("tachyon.known_good.yaml"));
        assert_eq!(state.data.read().await.settings.tun_mtu, 1420);

        let yaml_raw = std::fs::read_to_string(&yaml_path).unwrap();
        assert!(yaml_raw.contains("schema: tachyon/v1"));
        assert!(yaml_raw.contains("router:"));
        assert!(yaml_raw.contains("routing:"));
        assert!(
            yaml_raw.contains("sub-node-1"),
            "cached_nodes must be persisted inside tachyon.yaml"
        );

        // 2. Cold reload from tachyon.yaml must keep cached_nodes directly from unified file
        let reloaded = AppState::load_or_create(&yaml_path).expect("cold load yaml");
        assert!(
            reloaded
                .data
                .read()
                .await
                .outbound_sources
                .first()
                .is_some_and(|s| s.cached_nodes.iter().any(|n| n.tag == "sub-node-1"))
        );

        // 3. Inject user comment + x-* extension, simulate CoreManager DP update + refresh_disk_fingerprint,
        //    then call state.save() and verify neither DP nor comments/x-* nor cached_nodes are clobbered.
        let annotated = format!("# User header comment\n{yaml_raw}\nx-user-meta:\n  note: keep\n");
        std::fs::write(&yaml_path, &annotated).unwrap();

        let dp_cfg = serde_json::json!({
            "log": { "level": "warn" },
            "outbounds": [
                { "type": "direct", "tag": "direct" },
                { "type": "vless", "tag": "dp-preserved-node", "server": "203.0.113.10", "server_port": 443, "uuid": "22222222-2222-2222-2222-222222222222" }
            ],
            "route": { "final": "direct" }
        });
        assert!(
            crate::core_mgr::CoreManager::write_core_runtime_config_if_changed(&yaml_path, &dp_cfg)
                .expect("write dp sections into unified yaml")
        );
        reloaded.refresh_disk_fingerprint();
        assert!(
            !reloaded.is_disk_modified_externally(),
            "in-process fingerprint refresh must avoid false external-edit detection"
        );

        {
            let mut d = reloaded.data.write().await;
            d.settings.tun_mtu = 1408;
        }
        assert!(reloaded.save().await.unwrap());
        let saved_raw = std::fs::read_to_string(&yaml_path).unwrap();
        assert!(saved_raw.contains("# User header comment"));
        assert!(saved_raw.contains("x-user-meta:"));
        assert!(saved_raw.contains("tun_mtu: 1408"));
        assert!(
            saved_raw.contains("dp-preserved-node"),
            "store.save() must patch Control Plane only and not clobber Data Plane"
        );
        assert!(
            saved_raw.contains("sub-node-1"),
            "store.save() must keep cached_nodes in unified tachyon.yaml"
        );

        // 4. External comment edit marks disk modified; reload_from_disk preserves cached_nodes even if wiped on disk
        let with_ext_comment = format!("# External admin note\n{saved_raw}");
        std::fs::write(&yaml_path, &with_ext_comment).unwrap();
        assert!(reloaded.is_disk_modified_externally());
        reloaded.reload_from_disk().await.unwrap();
        assert!(
            reloaded
                .data
                .read()
                .await
                .outbound_sources
                .first()
                .is_some_and(|s| s.cached_nodes.iter().any(|n| n.tag == "sub-node-1"))
        );

        // 5. effective_core_config_path_for with default legacy path resolves directly to unified tachyon.yaml
        let eff_path = crate::core_mgr::CoreManager::effective_core_config_path_for(
            &reloaded,
            &reloaded.data.read().await.settings,
        );
        assert_eq!(
            eff_path.file_name().and_then(|s| s.to_str()),
            Some("tachyon.yaml")
        );

        // 6. Newer legacy tachyon.json appearing over older tachyon.yaml (temporary rollback scenario)
        //    must migrate cleanly into tachyon.yaml and preserve prior yaml in backup-pre-yaml/tachyon.yaml.prev
        std::thread::sleep(std::time::Duration::from_millis(30));
        let mut rollback_seed = RouterStoreData::factory_defaults();
        rollback_seed.settings.tun_mtu = 1492;
        std::fs::write(
            &legacy_json_path,
            serde_json::to_vec_pretty(&rollback_seed).unwrap(),
        )
        .unwrap();
        let remigrated =
            AppState::load_or_create(&yaml_path).expect("re-migrate newer tachyon.json over yaml");
        assert_eq!(remigrated.data.read().await.settings.tun_mtu, 1492);
        assert!(
            dir.join("backup-pre-yaml")
                .join("tachyon.yaml.prev")
                .exists(),
            "old tachyon.yaml must be backed up as tachyon.yaml.prev on newer json re-migration"
        );
        assert!(!legacy_json_path.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_safe_update_and_desync_failover_settings_roundtrip() {
        let def = GlobalSettings::default();
        assert!(!def.safe_update_enabled);
        assert_eq!(def.safe_update_confirm_mins, 10);
        assert!(!def.priority_desync_degradation_failover);

        assert_eq!(normalize_safe_update_confirm_mins(0), 10);
        assert_eq!(normalize_safe_update_confirm_mins(3), 5);
        assert_eq!(normalize_safe_update_confirm_mins(5), 5);
        assert_eq!(normalize_safe_update_confirm_mins(9), 10);
        assert_eq!(normalize_safe_update_confirm_mins(10), 10);
        assert_eq!(normalize_safe_update_confirm_mins(15), 15);
        assert_eq!(normalize_safe_update_confirm_mins(99), 15);

        let mut store = RouterStoreData::factory_defaults();
        let sections = serde_json::json!({
            "settings": {
                ".type": "settings",
                ".name": "settings",
                "safe_update_enabled": "1",
                "safe_update_confirm_mins": "15",
                "priority_desync_degradation_failover": "1"
            }
        });
        assert!(store.import_from_json_sections(sections.as_object().unwrap()) > 0);
        assert!(store.settings.safe_update_enabled);
        assert_eq!(store.settings.safe_update_confirm_mins, 15);
        assert!(store.settings.priority_desync_degradation_failover);

        let dir =
            std::env::temp_dir().join(format!("tachyon-safe-upd-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let yaml_path = dir.join("tachyon.yaml");
        let app = AppState::load_or_create(&yaml_path).unwrap();
        {
            let mut d = app.data.blocking_write();
            d.settings.safe_update_enabled = true;
            d.settings.safe_update_confirm_mins = 5;
            d.settings.priority_desync_degradation_failover = true;
            app.save_locked(&d).unwrap();
        }
        let reloaded = AppState::load_or_create(&yaml_path).unwrap();
        let d2 = reloaded.data.blocking_read();
        assert!(d2.settings.safe_update_enabled);
        assert_eq!(d2.settings.safe_update_confirm_mins, 5);
        assert!(d2.settings.priority_desync_degradation_failover);
        drop(d2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_warp_auto_edition_capability_and_preserved_counts() {
        let caps = edition_capabilities_json();
        assert_eq!(caps["warp_auto"], json!(cfg!(feature = "warp-auto")));
        let mut store = RouterStoreData::factory_defaults();
        store.outbound_sources.push(OutboundSource {
            id: "wa_1".to_string(),
            enabled: true,
            source_type: "warp_auto".to_string(),
            ..Default::default()
        });
        store.outbound_sources.push(OutboundSource {
            id: "wa_2".to_string(),
            enabled: false,
            source_type: "warp_auto".to_string(),
            ..Default::default()
        });
        assert_eq!(store.preserved_warp_auto_sources_counts(), (2, 1));
    }

    #[tokio::test]
    async fn test_yaml_store_preserves_awg_and_warp_auto_across_full_light_full() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon-yaml-awg-wa-roundtrip-{}-{}",
            std::process::id(),
            unix_now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let yaml_path = dir.join("tachyon.yaml");

        // 1. Seed a Full RouterStoreData with both AWG and WARP Auto + Full-only sections, save to tachyon.yaml.
        let mut full_store = RouterStoreData::factory_defaults();
        full_store.settings.preferred_edition = "full".to_string();
        full_store.settings.preferred_core_edition = "full".to_string();
        full_store.settings.tun_mtu = 1420;
        full_store.outbound_sources = vec![
            OutboundSource {
                id: "awg_yaml".to_string(),
                enabled: true,
                name: "AWG YAML".to_string(),
                source_type: "awg".to_string(),
                server: "198.51.100.70".to_string(),
                server_port: 51820,
                wg_local_address: "10.200.0.2/32, fd00::2/128".to_string(),
                wg_private_key: "PRIV_AWG".to_string(),
                wg_peer_public_key: "PUB_AWG".to_string(),
                wg_reserved: "12, 34, 56".to_string(),
                wg_mtu: 1380,
                awg_jc: 4,
                awg_jmin: 40,
                awg_jmax: 70,
                awg_s1: 15,
                awg_s2: 25,
                awg_h1: "100-200".to_string(),
                awg_i1: "<b 0xc700000001>".to_string(),
                ..Default::default()
            },
            OutboundSource {
                id: "wa_yaml".to_string(),
                enabled: true,
                name: "WARP Auto YAML".to_string(),
                source_type: "warp_auto".to_string(),
                warp_auto_protocol: "masque".to_string(),
                warp_auto_count: 4,
                warp_auto_interval_mins: Some(180),
                warp_auto_replace_degraded: true,
                warp_auto_scanner: "builtin".to_string(),
                warp_auto_sni: Some("consumer-masque.cloudflareclient.com".to_string()),
                warp_auto_awg_jc: Some(0),
                warp_auto_awg_s3: Some(12),
                warp_auto_awg_h1: Some("100-200".to_string()),
                warp_auto_awg_mtu: Some(1360),
                warp_auto_awg_j1: Some("<r 16>".to_string()),
                warp_auto_awg_i1: Some("<b 0x112233>".to_string()),
                warp_auto_awg_i5: Some("<c>".to_string()),
                warp_auto_custom_targets: vec!["https://example.com/probe".to_string()],
                warp_auto_conservative: Some(false),
                warp_auto_pinned_slots: vec![1, 3],
                warp_auto_include_colos: vec!["FRA".to_string(), "AMS".to_string()],
                warp_auto_exclude_colos: vec!["DME".to_string()],
                warp_auto_include_colo_countries: vec!["DE".to_string()],
                warp_auto_exclude_colo_countries: vec!["RU".to_string()],
                warp_auto_include_exit_countries: vec!["NL".to_string()],
                warp_auto_exclude_exit_countries: vec!["US".to_string()],
                warp_auto_min_data_kb: 2048,
                warp_auto_check_youtube: true,
                warp_auto_check_discord: true,
                warp_auto_check_telegram: false,
                warp_auto_check_custom_url: "https://example.org/app".to_string(),
                warp_auto_services: vec!["telegram".to_string(), "youtube".to_string()],
                warp_auto_match_mode: "and".to_string(),
                warp_auto_resource_tier: "low".to_string(),
                cached_nodes: vec![ParsedProxyNode {
                    tag: "warp-auto-wa_yaml-1".to_string(),
                    protocol: "masque".to_string(),
                    server: "162.159.198.1".to_string(),
                    server_port: 8095,
                    outbound_json: serde_json::json!({
                        "type": "masque",
                        "tag": "warp-auto-wa_yaml-1",
                        "server": "162.159.198.1",
                        "server_port": 8095
                    }),
                    ..Default::default()
                }],
                ..Default::default()
            },
        ];

        // Also seed a Full-only section in legacy tachyon.json, then migrate to unified tachyon.yaml
        // and inject user YAML comments + Data Plane keys before Light transition.
        let mut seeded_val = serde_json::to_value(&full_store).unwrap();
        seeded_val["servers"] = serde_json::json!([{
            "id": "srv_yaml_keep",
            "enabled": true,
            "label": "YAML Full Server",
            "protocol": "vless",
            "listen_port": 8443
        }]);
        let seeded_store: RouterStoreData = serde_json::from_value(seeded_val).unwrap();
        std::fs::write(
            dir.join("tachyon.json"),
            serde_json::to_vec_pretty(&seeded_store).unwrap(),
        )
        .unwrap();
        let initial_yaml_state =
            AppState::load_or_create(&yaml_path).expect("migrate seeded store to tachyon.yaml");
        let dp_cfg = serde_json::json!({
            "log": { "level": "warn" },
            "outbounds": [{ "type": "direct", "tag": "direct" }],
            "route": { "final": "direct" }
        });
        assert!(
            crate::core_mgr::CoreManager::write_core_runtime_config_if_changed(&yaml_path, &dp_cfg)
                .unwrap()
        );
        let with_comment = format!(
            "# Full->Light->Full YAML preserve\n{}",
            std::fs::read_to_string(&yaml_path).unwrap()
        );
        std::fs::write(&yaml_path, with_comment).unwrap();
        drop(initial_yaml_state);

        // 2. Load into Light-mode edition settings, perform a config edit & save to tachyon.yaml.
        let light_state = AppState::load_or_create(&yaml_path).unwrap();
        {
            let mut d = light_state.data.write().await;
            d.settings.preferred_edition = "light".to_string();
            d.settings.preferred_core_edition = "light".to_string();
            d.settings.tun_mtu = 1408;
        }
        assert!(light_state.save().await.unwrap());

        // 3. Reload from tachyon.yaml back to Full, verifying every AWG/WARP Auto/cached_node/server survives.
        let restored_state = AppState::load_or_create(&yaml_path).unwrap();
        {
            let mut d = restored_state.data.write().await;
            d.settings.preferred_edition = "full".to_string();
            d.settings.preferred_core_edition = "full".to_string();
        }
        assert!(restored_state.save().await.unwrap());

        let d = restored_state.data.read().await;
        assert_eq!(d.settings.tun_mtu, 1408);
        assert_eq!(d.preserved_servers_counts(), (1, 1));
        assert_eq!(
            d.outbound_sources
                .iter()
                .filter(|s| s.source_type == "warp_auto" && s.enabled)
                .count(),
            1
        );
        let awg = d
            .outbound_sources
            .iter()
            .find(|s| s.id == "awg_yaml")
            .expect("awg_yaml preserved");
        assert_eq!(awg.awg_i1, "<b 0xc700000001>");
        assert_eq!(awg.wg_reserved, "12, 34, 56");
        assert_eq!(awg.wg_local_address, "10.200.0.2/32, fd00::2/128");
        assert_eq!(awg.wg_mtu, 1380);

        let wa = d
            .outbound_sources
            .iter()
            .find(|s| s.id == "wa_yaml")
            .expect("wa_yaml preserved");
        assert_eq!(wa.warp_auto_protocol, "masque");
        assert_eq!(wa.warp_auto_count, 4);
        assert_eq!(wa.warp_auto_interval_mins, Some(180));
        assert!(wa.warp_auto_replace_degraded);
        assert_eq!(wa.warp_auto_scanner, "builtin");
        assert_eq!(
            wa.warp_auto_sni.as_deref(),
            Some("consumer-masque.cloudflareclient.com")
        );
        assert_eq!(wa.warp_auto_awg_jc, Some(0));
        assert_eq!(wa.warp_auto_awg_jmin, None);
        assert_eq!(wa.warp_auto_awg_s3, Some(12));
        assert_eq!(wa.warp_auto_awg_h1.as_deref(), Some("100-200"));
        assert_eq!(wa.warp_auto_awg_mtu, Some(1360));
        assert_eq!(wa.warp_auto_awg_j1.as_deref(), Some("<r 16>"));
        assert_eq!(wa.warp_auto_awg_i1.as_deref(), Some("<b 0x112233>"));
        assert_eq!(wa.warp_auto_awg_i5.as_deref(), Some("<c>"));
        assert_eq!(
            wa.warp_auto_custom_targets,
            vec!["https://example.com/probe".to_string()]
        );
        assert_eq!(wa.warp_auto_conservative, Some(false));
        assert_eq!(wa.warp_auto_pinned_slots, vec![1, 3]);
        assert_eq!(wa.warp_auto_include_colos, vec!["FRA", "AMS"]);
        assert_eq!(wa.warp_auto_exclude_colos, vec!["DME"]);
        assert_eq!(wa.warp_auto_min_data_kb, 2048);
        assert!(wa.warp_auto_check_youtube && wa.warp_auto_check_discord);
        assert!(!wa.warp_auto_check_telegram);
        assert_eq!(wa.warp_auto_check_custom_url, "https://example.org/app");
        assert_eq!(
            wa.warp_auto_services,
            vec!["telegram".to_string(), "youtube".to_string()]
        );
        assert_eq!(wa.warp_auto_match_mode, "and");
        assert_eq!(wa.warp_auto_resource_tier, "low");
        assert_eq!(wa.cached_nodes.len(), 1);
        assert_eq!(wa.cached_nodes[0].tag, "warp-auto-wa_yaml-1");

        // 4. Verify sync_store_to_json_sections <-> import_from_blocks_impl roundtrip for both awg_* and warp_auto_*.
        let exported = sync_store_to_json_sections(&d, None);
        assert_eq!(exported["wa_yaml"]["warp_auto_protocol"], "masque");
        assert_eq!(exported["wa_yaml"]["warp_auto_count"], "4");
        assert_eq!(
            exported["wa_yaml"]["warp_auto_pinned_slots"],
            serde_json::json!(["1", "3"])
        );
        assert_eq!(
            exported["wa_yaml"]["warp_auto_include_colos"],
            serde_json::json!(["FRA", "AMS"])
        );
        assert_eq!(
            exported["wa_yaml"]["warp_auto_services"],
            serde_json::json!(["telegram", "youtube"])
        );
        assert_eq!(exported["wa_yaml"]["warp_auto_match_mode"], "and");
        assert_eq!(exported["wa_yaml"]["warp_auto_resource_tier"], "low");
        assert_eq!(exported["wa_yaml"]["warp_auto_scanner"], "builtin");
        assert_eq!(exported["wa_yaml"]["warp_auto_awg_jc"], "0");
        assert!(exported["wa_yaml"].get("warp_auto_awg_jmin").is_none());
        assert_eq!(exported["awg_yaml"]["awg_i1"], "<b 0xc700000001>");

        let mut via_sections = RouterStoreData::default();
        via_sections.import_from_json_sections(exported.as_object().unwrap());
        let wa_sec = via_sections
            .outbound_sources
            .iter()
            .find(|s| s.id == "wa_yaml")
            .unwrap();
        assert_eq!(wa_sec.warp_auto_pinned_slots, vec![1, 3]);
        assert_eq!(wa_sec.warp_auto_conservative, Some(false));
        assert_eq!(wa_sec.warp_auto_interval_mins, Some(180));
        assert_eq!(wa_sec.warp_auto_min_data_kb, 2048);
        assert_eq!(
            wa_sec.warp_auto_services,
            vec!["telegram".to_string(), "youtube".to_string()]
        );
        assert_eq!(wa_sec.warp_auto_match_mode, "and");
        assert_eq!(wa_sec.warp_auto_resource_tier, "low");
        assert_eq!(wa_sec.warp_auto_scanner, "builtin");
        assert_eq!(wa_sec.warp_auto_awg_jc, Some(0));
        assert_eq!(wa_sec.warp_auto_awg_jmin, None);
        assert_eq!(wa_sec.warp_auto_awg_s3, Some(12));
        assert_eq!(wa_sec.warp_auto_awg_h1.as_deref(), Some("100-200"));
        assert_eq!(wa_sec.warp_auto_awg_mtu, Some(1360));
        assert_eq!(wa_sec.warp_auto_awg_j1.as_deref(), Some("<r 16>"));
        assert_eq!(wa_sec.warp_auto_awg_i1.as_deref(), Some("<b 0x112233>"));
        assert_eq!(wa_sec.warp_auto_awg_i5.as_deref(), Some("<c>"));

        let mut cleared_store = d.clone();
        if let Some(wa_mut) = cleared_store
            .outbound_sources
            .iter_mut()
            .find(|s| s.id == "wa_yaml")
        {
            wa_mut.warp_auto_sni = None;
            wa_mut.warp_auto_awg_jc = None;
            wa_mut.warp_auto_awg_s3 = None;
            wa_mut.warp_auto_awg_h1 = None;
            wa_mut.warp_auto_awg_mtu = None;
            wa_mut.warp_auto_awg_j1 = None;
            wa_mut.warp_auto_awg_i1 = None;
            wa_mut.warp_auto_awg_i5 = None;
        }
        let cleared_exported = sync_store_to_json_sections(&cleared_store, Some(&exported));
        for omitted_key in [
            "warp_auto_sni",
            "warp_auto_awg_jc",
            "warp_auto_awg_s3",
            "warp_auto_awg_h1",
            "warp_auto_awg_mtu",
            "warp_auto_awg_j1",
            "warp_auto_awg_i1",
            "warp_auto_awg_i5",
        ] {
            assert!(
                cleared_exported["wa_yaml"].get(omitted_key).is_none(),
                "clearing {omitted_key} must omit it from config_sections instead of keeping stale value"
            );
        }
        let serialized_json = serde_json::to_value(&cleared_store.outbound_sources[1]).unwrap();
        assert!(serialized_json.get("warp_auto_sni").is_none());
        assert!(serialized_json.get("warp_auto_awg_jc").is_none());
        assert!(serialized_json.get("warp_auto_awg_i1").is_none());
        let empty_parsed: OutboundSource = serde_json::from_value(serde_json::json!({
            "id": "wa_empty_strings",
            "name": "WA Empty",
            "source_type": "warp_auto",
            "warp_auto_sni": "   ",
            "warp_auto_awg_jc": "",
            "warp_auto_awg_mtu": null,
            "warp_auto_awg_i1": "  "
        }))
        .unwrap();
        assert_eq!(empty_parsed.warp_auto_sni, None);
        assert_eq!(empty_parsed.warp_auto_awg_jc, None);
        assert_eq!(empty_parsed.warp_auto_awg_mtu, None);
        assert_eq!(empty_parsed.warp_auto_awg_i1, None);

        drop(d);
        let raw_yaml = std::fs::read_to_string(&yaml_path).unwrap();
        assert!(raw_yaml.contains("# Full->Light->Full YAML preserve"));
        assert!(raw_yaml.contains("srv_yaml_keep"));
        assert!(raw_yaml.contains("warp-auto-wa_yaml-1"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_issue689_multi_address_uci_roundtrip_and_wg_mtu_shadowing() {
        let uci = r#"
config outbound_source 'SenkoDigitalDE'
	option name 'SenkoDigitalDE'
	option enabled '1'
	option source_type 'awg'
	option awg_version '3.0'
	option awg_server_address '198.51.100.10'
	option awg_server_port '51820'
	option awg_private_key 'cGFzc3dvcmRwYXNzd29yZHBhc3N3b3JkcGFzc3dvcmQ='
	option awg_peer_public_key 'QkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI='
	list awg_local_address '10.200.0.6/32'
	list awg_local_address '2001:db8:cafe:1f8e:10:200:0:6/128'
	option awg_mtu '1420'
	option wg_local_address '10.200.0.6/32'
	option wg_mtu '1420'

config outbound_source 'WARP'
	option name 'WARP'
	option enabled '1'
	option source_type 'awg'
	option awg_version '3.1'
	option awg_server_address '198.51.100.20'
	option awg_server_port '2408'
	option awg_private_key 'cGFzc3dvcmRwYXNzd29yZHBhc3N3b3JkcGFzc3dvcmQ='
	option awg_peer_public_key 'QkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI='
	list awg_local_address '172.16.0.2/32'
	list awg_local_address '2606:4700:110:8000::6131/128'
	list awg_local_address '10.8.1.2/32'
	option awg_mtu '1280'
	option wg_endpoint '198.51.100.20:2408'
	option wg_local_address '172.16.0.2/32'
	option wg_mtu '0'

config outbound_source 'test_warp'
	option name 'test-warp'
	option enabled '1'
	option source_type 'warp'
	list warp_local_address '172.16.0.2/32'
	list warp_local_address 'fd00:4700:110:8000::8443/128'
	option warp_private_key 'cGFzc3dvcmRwYXNzd29yZHBhc3N3b3JkcGFzc3dvcmQ='
	option warp_peer_public_key 'bmXOC+F1FxEMF9dyiK2H5/1SUtzH0JuVo51h2wPfgyo='
	option warp_server '198.51.100.30'
	option warp_server_port '2408'
	option warp_reserved '98,154,54'
	option warp_mtu '1280'
"#;
        let blocks = parse_legacy_uci_blocks(uci);
        let mut store = RouterStoreData::default();
        store.import_from_blocks_with_cache(&blocks, Path::new("/nonexistent"));

        let senko = store
            .outbound_sources
            .iter()
            .find(|s| s.id == "SenkoDigitalDE")
            .expect("SenkoDigitalDE");
        assert!(
            senko.wg_local_address.contains("10.200.0.6/32")
                && senko
                    .wg_local_address
                    .contains("2001:db8:cafe:1f8e:10:200:0:6/128"),
            "SenkoDigitalDE must preserve both IPv4 and IPv6 addresses, got: {}",
            senko.wg_local_address
        );
        assert!(
            senko.warp_private_key.is_empty(),
            "awg source must not copy awg_private_key into warp_private_key"
        );

        let warp_awg = store
            .outbound_sources
            .iter()
            .find(|s| s.id == "WARP")
            .expect("WARP");
        assert!(
            warp_awg.wg_local_address.contains("172.16.0.2/32")
                && warp_awg
                    .wg_local_address
                    .contains("2606:4700:110:8000::6131/128")
                && warp_awg.wg_local_address.contains("10.8.1.2/32"),
            "WARP awg source must preserve all 3 addresses, got: {}",
            warp_awg.wg_local_address
        );
        assert_eq!(
            warp_awg.wg_mtu, 1280,
            "wg_mtu='0' must not shadow awg_mtu='1280'"
        );

        let test_warp = store
            .outbound_sources
            .iter()
            .find(|s| s.id == "test_warp")
            .expect("test_warp");
        assert_eq!(test_warp.warp_ipv4, "172.16.0.2/32");
        assert_eq!(test_warp.warp_ipv6, "fd00:4700:110:8000::8443/128");

        let sections = sync_store_to_json_sections(&store, None);
        assert_eq!(
            sections["WARP"]["wg_mtu"], "1280",
            "WARP must export resolved non-zero mtu instead of 0"
        );
        assert!(
            sections["test_warp"].get("wg_mtu").is_none(),
            "zero wg_mtu must be omitted on export"
        );
        assert_eq!(
            sections["SenkoDigitalDE"]["awg_local_address"],
            serde_json::json!(["10.200.0.6/32", "2001:db8:cafe:1f8e:10:200:0:6/128"])
        );
        assert_eq!(
            sections["test_warp"]["warp_local_address"],
            serde_json::json!(["172.16.0.2/32", "fd00:4700:110:8000::8443/128"])
        );

        let mut store_reimported = RouterStoreData::default();
        store_reimported.import_from_json_sections(sections.as_object().unwrap());
        let warp2 = store_reimported
            .outbound_sources
            .iter()
            .find(|s| s.id == "WARP")
            .unwrap();
        assert!(
            warp2
                .wg_local_address
                .contains("2606:4700:110:8000::6131/128")
        );
        assert_eq!(warp2.wg_mtu, 1280);

        let arr_src: OutboundSource = serde_json::from_value(serde_json::json!({
            "id": "legacy_arr",
            "name": "Legacy Arr",
            "source_type": "awg",
            "wg_local_address": ["10.8.0.2/32", "fd00::2/128"]
        }))
        .expect("deserialize array wg_local_address");
        assert_eq!(arr_src.wg_local_address, "10.8.0.2/32, fd00::2/128");
    }

    #[test]
    fn test_issue689_awg_reserved_and_warp_uci_roundtrip() {
        let uci = r#"
config outbound_source 'awg_res'
	option name 'AWG Reserved'
	option enabled '1'
	option source_type 'awg'
	option awg_server_address '198.51.100.10'
	option awg_server_port '51820'
	option awg_private_key 'PRIV'
	option awg_peer_public_key 'PUB'
	list awg_local_address '172.16.0.2/32'
	option awg_reserved '98,154,54'

config outbound_source 'awg_legacy_res'
	option name 'AWG Legacy Reserved'
	option enabled '1'
	option source_type 'awg'
	option awg_server_address '198.51.100.11'
	option awg_server_port '51820'
	option awg_private_key 'PRIV2'
	option awg_peer_public_key 'PUB2'
	list awg_local_address '172.16.0.3/32'
	option reserved 'Ypo2'
"#;
        let blocks = parse_legacy_uci_blocks(uci);
        let mut store = RouterStoreData::default();
        store.import_from_blocks_with_cache(&blocks, Path::new("/nonexistent"));

        let s1 = store
            .outbound_sources
            .iter()
            .find(|s| s.id == "awg_res")
            .expect("awg_res");
        assert_eq!(s1.wg_reserved, "98, 154, 54");

        let s2 = store
            .outbound_sources
            .iter()
            .find(|s| s.id == "awg_legacy_res")
            .expect("awg_legacy_res");
        assert_eq!(s2.wg_reserved, "Ypo2");

        let sections = sync_store_to_json_sections(&store, None);
        assert_eq!(sections["awg_res"]["awg_reserved"], "98, 154, 54");

        let mut reimported = RouterStoreData::default();
        reimported.import_from_json_sections(sections.as_object().unwrap());
        let s1_re = reimported
            .outbound_sources
            .iter()
            .find(|s| s.id == "awg_res")
            .unwrap();
        assert_eq!(s1_re.wg_reserved, "98, 154, 54");
    }

    #[tokio::test]
    async fn test_yaml_sub_guard_fields_persist_across_full_light_full_roundtrip() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon-yaml-sub-guard-flf-{}-{}",
            std::process::id(),
            unix_now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let yaml_path = dir.join("tachyon.yaml");

        // Seed a Full-authored unified tachyon.yaml containing sub_guard_* metadata,
        // cached_nodes, Data Plane sections, and Full-only sections (`servers`, `profiles`, `telegram`).
        let mut seed = RouterStoreData::factory_defaults();
        seed.settings.tun_mtu = 1420;
        seed.outbound_sources.push(OutboundSource {
            id: "sub_guard".to_string(),
            enabled: true,
            name: "MainSub".to_string(),
            source_type: "subscription".to_string(),
            subscription_urls: vec!["https://example.invalid/sub".to_string()],
            sub_title: "LKG Feed".to_string(),
            sub_guard_status: "kept_lkg_partial_shrink".to_string(),
            sub_guard_reason: "Kept 6 cached LKG nodes instead of 1 partial/corrupt nodes"
                .to_string(),
            sub_impacted_sections: vec!["Main".to_string(), "Streaming".to_string()],
            cached_nodes: vec![ParsedProxyNode {
                tag: "sub-node-1".to_string(),
                protocol: "vless".to_string(),
                server: "203.0.113.10".to_string(),
                server_port: 443,
                country: "DE".to_string(),
                raw_uri: "vless://11111111-1111-1111-1111-111111111111@203.0.113.10:443#sub-node-1"
                    .to_string(),
                outbound_json: serde_json::json!({
                    "type": "vless",
                    "tag": "sub-node-1",
                    "server": "203.0.113.10",
                    "server_port": 443,
                    "uuid": "11111111-1111-1111-1111-111111111111"
                }),
            }],
            ..Default::default()
        });
        if let Some(main_sec) = seed.sections.first_mut() {
            main_sec.enabled = true;
            main_sec.outbound_source_refs = vec!["sub_guard".to_string()];
        }
        let mut doc = build_unified_tachyon_yaml_map(&seed);
        doc.insert(
            "upstreams".to_string(),
            serde_json::json!([{ "id": "dp-preserved-node", "type": "direct" }]),
        );
        if let Some(router_obj) = doc.get_mut("router").and_then(Value::as_object_mut) {
            router_obj.insert(
                "servers".to_string(),
                serde_json::json!([{
                    "id": "srv-full-only",
                    "enabled": true,
                    "label": "Full Inbound",
                    "protocol": "vless",
                    "listen_port": 8443
                }]),
            );
        }
        if let Some(policies_obj) = doc.get_mut("policies").and_then(Value::as_object_mut) {
            policies_obj.insert(
                "profiles".to_string(),
                serde_json::json!([{
                    "id": "prof-full-only",
                    "enabled": true,
                    "name": "Kids"
                }]),
            );
        }
        doc.insert(
            "telegram".to_string(),
            serde_json::json!({ "enabled": true, "router_name": "TestRouter" }),
        );
        let full_yaml = crate::yaml_codec::to_yaml_string(&Value::Object(doc));
        std::fs::write(&yaml_path, full_yaml).unwrap();

        let state = AppState::load_or_create(&yaml_path).expect("load unified yaml");
        {
            let mut d = state.data.write().await;
            let src = d
                .outbound_sources
                .iter()
                .find(|s| s.id == "sub_guard")
                .expect("sub_guard source");
            assert_eq!(src.sub_guard_status, "kept_lkg_partial_shrink");
            assert!(src.sub_guard_reason.contains("Kept 6 cached LKG nodes"));
            assert_eq!(
                src.sub_impacted_sections,
                vec!["Main".to_string(), "Streaming".to_string()]
            );
            assert_eq!(src.cached_nodes.len(), 1);
            assert_eq!(d.preserved_servers_counts().0, 1);
            assert_eq!(d.preserved_profiles_count(), 1);
            assert!(d.is_telegram_enabled());
            d.settings.tun_mtu = 1408;
        }
        assert!(state.save().await.unwrap());

        let saved_raw = std::fs::read_to_string(&yaml_path).unwrap();
        assert!(saved_raw.contains("dp-preserved-node"));
        assert!(saved_raw.contains("srv-full-only"));
        assert!(saved_raw.contains("prof-full-only"));
        assert!(saved_raw.contains("kept_lkg_partial_shrink"));
        assert!(saved_raw.contains("Streaming"));

        let reloaded = AppState::load_or_create(&yaml_path).expect("reload after save");
        {
            let mut d = reloaded.data.write().await;
            let src = d
                .outbound_sources
                .iter_mut()
                .find(|s| s.id == "sub_guard")
                .expect("reloaded sub_guard source");
            assert_eq!(src.sub_guard_status, "kept_lkg_partial_shrink");
            assert_eq!(
                src.sub_impacted_sections,
                vec!["Main".to_string(), "Streaming".to_string()]
            );
            assert_eq!(src.cached_nodes[0].tag, "sub-node-1");

            // Clearing guard fields omits them cleanly from tachyon.yaml without touching other fields.
            src.sub_guard_status.clear();
            src.sub_guard_reason.clear();
            src.sub_impacted_sections.clear();
        }
        assert!(reloaded.save().await.unwrap());
        let cleared_raw = std::fs::read_to_string(&yaml_path).unwrap();
        assert!(!cleared_raw.contains("sub_guard_status"));
        assert!(!cleared_raw.contains("sub_guard_reason"));
        assert!(!cleared_raw.contains("sub_impacted_sections"));
        assert!(cleared_raw.contains("dp-preserved-node"));
        assert!(cleared_raw.contains("srv-full-only"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_entware_default_panel_auth_seeds_admin_admin_and_preserves_custom() {
        // OpenWrt (is_entware = false) leaves LuCI defaults and empty custom hash untouched.
        let mut openwrt_settings = GlobalSettings {
            panel_auth_mode: "luci".to_string(),
            admin_user: "admin".to_string(),
            ..Default::default()
        };
        openwrt_settings.admin_pass_hash.clear();
        openwrt_settings.admin_pass_salt.clear();
        assert!(!ensure_entware_default_panel_auth_for(
            &mut openwrt_settings,
            false
        ));
        assert_eq!(openwrt_settings.panel_auth_mode, "luci");
        assert!(openwrt_settings.admin_pass_hash.is_empty());
        assert!(openwrt_settings.admin_pass_salt.is_empty());

        // Broken/fresh Entware config (luci mode, empty user/hash/salt) gets repaired to admin/admin + custom.
        let mut entware_settings = GlobalSettings {
            panel_auth_mode: "luci".to_string(),
            ..Default::default()
        };
        entware_settings.admin_user.clear();
        entware_settings.admin_pass_hash.clear();
        entware_settings.admin_pass_salt.clear();
        assert!(ensure_entware_default_panel_auth_for(
            &mut entware_settings,
            true
        ));
        assert_eq!(entware_settings.panel_auth_mode, "custom");
        assert_eq!(entware_settings.admin_user, "admin");
        assert!(!entware_settings.admin_pass_salt.is_empty());
        assert!(!entware_settings.admin_pass_hash.is_empty());
        assert!(crypto_gen::verify_password(
            "admin",
            &entware_settings.admin_pass_salt,
            &entware_settings.admin_pass_hash,
        ));

        // Second call is idempotent and preserves user-configured credentials.
        let salt = crypto_gen::generate_hex(8);
        let hash = crypto_gen::hash_password("my-secret-pass", &salt);
        entware_settings.admin_user = "routerop".to_string();
        entware_settings.admin_pass_salt = salt.clone();
        entware_settings.admin_pass_hash = hash.clone();
        assert!(!ensure_entware_default_panel_auth_for(
            &mut entware_settings,
            true
        ));
        assert_eq!(entware_settings.admin_user, "routerop");
        assert_eq!(entware_settings.admin_pass_salt, salt);
        assert_eq!(entware_settings.admin_pass_hash, hash);
        assert!(crypto_gen::verify_password(
            "my-secret-pass",
            &entware_settings.admin_pass_salt,
            &entware_settings.admin_pass_hash,
        ));
    }

    #[test]
    fn test_effective_panel_auth_mode_for_platform() {
        assert_eq!(effective_panel_auth_mode_for("luci", true), "custom");
        assert_eq!(effective_panel_auth_mode_for("luci", false), "luci");
        assert_eq!(effective_panel_auth_mode_for("custom", false), "custom");
    }

    #[test]
    fn test_server_subscription_selection_uci_roundtrip() {
        let mut store = RouterStoreData::default();
        store.settings.server_subscription_mode = "selected".to_string();
        store.settings.server_subscription_servers = vec!["srv_a".to_string()];
        store.settings.server_subscription_scheme = "http".to_string();
        store.settings.server_subscription_port = 8443;

        let synced = sync_store_to_json_sections(&store, None);
        let mut reimported = RouterStoreData::default();
        reimported.import_from_json_sections(synced.as_object().expect("sections object"));
        assert_eq!(reimported.settings.server_subscription_mode, "selected");
        assert_eq!(
            reimported.settings.server_subscription_servers,
            vec!["srv_a".to_string()]
        );
        assert_eq!(reimported.settings.server_subscription_scheme, "http");
        assert_eq!(reimported.settings.server_subscription_port, 8443);

        // Incremental UCI update with selected mode and cleared list must empty server_subscription_servers.
        let incremental_uci = r#"
config settings 'settings'
	option server_subscription_mode 'selected'
"#;
        let blocks = parse_legacy_uci_blocks(incremental_uci);
        reimported.import_from_blocks_impl(&blocks, std::path::Path::new("/nonexistent"), false);
        assert_eq!(reimported.settings.server_subscription_mode, "selected");
        assert!(reimported.settings.server_subscription_servers.is_empty());
    }

    #[test]
    fn test_expected_status_by_url_and_adaptive_checkpoint_uci_roundtrip() {
        let mut store = RouterStoreData::default();
        store.settings.adaptive_checkpoint_enabled = true;
        store.settings.adaptive_checkpoint_dir = "/mnt/usb/tachyon-adaptive".to_string();
        store.settings.adaptive_checkpoint_interval_secs = 900;
        store.settings.server_sub_wan_enabled = true;
        store.settings.server_sub_wan_port = 8450;
        store.settings.server_sub_wan_domain = "sub.example.com".to_string();
        store.balancers.push(BalancerConfig {
            id: "bal_http_codes".into(),
            enabled: true,
            name: "HTTP Status Balancer".into(),
            balancer_type: "priority".into(),
            mode: "priority".into(),
            testing_url: "https://www.gstatic.com/generate_204".into(),
            health_urls: vec!["https://sentry.io".into()],
            expected_status_by_url: BTreeMap::from([
                ("https://sentry.io".to_string(), vec![200, 302]),
                (
                    "https://www.gstatic.com/generate_204".to_string(),
                    vec![204],
                ),
            ]),
            ..Default::default()
        });

        let synced = sync_store_to_json_sections(&store, None);
        let mut reimported = RouterStoreData::default();
        reimported.import_from_json_sections(synced.as_object().expect("sections object"));
        assert!(reimported.settings.adaptive_checkpoint_enabled);
        assert_eq!(
            reimported.settings.adaptive_checkpoint_dir,
            "/mnt/usb/tachyon-adaptive"
        );
        assert_eq!(reimported.settings.adaptive_checkpoint_interval_secs, 900);
        assert!(reimported.settings.server_sub_wan_enabled);
        assert_eq!(reimported.settings.server_sub_wan_port, 8450);
        assert_eq!(reimported.settings.server_sub_wan_domain, "sub.example.com");
        let bal = reimported
            .balancers
            .iter()
            .find(|b| b.id == "bal_http_codes")
            .expect("reimported balancer");
        assert_eq!(
            bal.expected_status_by_url.get("https://sentry.io"),
            Some(&vec![200, 302])
        );
        assert_eq!(
            bal.expected_status_by_url
                .get("https://www.gstatic.com/generate_204"),
            Some(&vec![204])
        );
    }

    #[test]
    fn test_uci_migration_dedups_legacy_priority_and_urltest_against_balancer() {
        let uci_legacy_first = r#"
config section 'Main'
	option enabled '1'
	option label 'Main'
	option action 'proxy'

config priority_group 'pg_main'
	option name 'Priority Main'
	option section 'Main'

config priority_level 'lvl_1'
	option group 'pg_main'
	option order '1'
	option name 'Tier 1'
	list include_countries 'NL'

config urltest 'legacy_auto'
	option name 'Auto Main'
	option section 'Main'
	option interval '3m'

config balancer 'bal_Main_prio'
	option name 'Priority Main'
	option balancer_type 'priority'
	option mode 'priority'
	list section 'Main'

config balancer 'bal_Main_auto'
	option name 'Auto Main'
	option balancer_type 'urltest'
	option mode 'least_test'
	list section 'Main'
"#;
        let mut s1 = RouterStoreData::default();
        let blocks1 = parse_legacy_uci_blocks(uci_legacy_first);
        s1.import_from_blocks_with_cache(&blocks1, std::path::Path::new("/nonexistent"));
        assert_eq!(
            s1.balancers.len(),
            2,
            "legacy before balancer must not create duplicate balancers: {:?}",
            s1.balancers
                .iter()
                .map(|b| (&b.id, &b.name, &b.balancer_type))
                .collect::<Vec<_>>()
        );
        let prio1 = s1
            .balancers
            .iter()
            .find(|b| b.id == "bal_Main_prio")
            .expect("canonical priority");
        assert_eq!(prio1.priority_levels.len(), 1);
        assert_eq!(prio1.outbound_group_levels, vec!["lvl_1".to_string()]);
        let main1 = s1.sections.iter().find(|s| s.id == "Main").unwrap();
        assert_eq!(
            main1.balancer_refs,
            vec!["bal_Main_prio".to_string(), "bal_Main_auto".to_string()]
        );

        let uci_balancer_first = r#"
config section 'Main'
	option enabled '1'
	option label 'Main'
	option action 'proxy'

config balancer 'bal_Main_prio'
	option name 'Priority Main'
	option balancer_type 'priority'
	option mode 'priority'
	list section 'Main'

config balancer 'bal_Main_auto'
	option name 'Auto Main'
	option balancer_type 'urltest'
	option mode 'least_test'
	list section 'Main'

config priority_group 'pg_main'
	option name 'Priority Main'
	option section 'Main'

config priority_level 'lvl_1'
	option group 'pg_main'
	option order '1'
	option name 'Tier 1'
	list include_countries 'NL'

config urltest 'legacy_auto'
	option name 'Auto Main'
	option section 'Main'
	option interval '3m'
"#;
        let mut s2 = RouterStoreData::default();
        let blocks2 = parse_legacy_uci_blocks(uci_balancer_first);
        s2.import_from_blocks_with_cache(&blocks2, std::path::Path::new("/nonexistent"));
        assert_eq!(
            s2.balancers.len(),
            2,
            "balancer before legacy must not create duplicate balancers: {:?}",
            s2.balancers
                .iter()
                .map(|b| (&b.id, &b.name, &b.balancer_type))
                .collect::<Vec<_>>()
        );
        let main2 = s2.sections.iter().find(|s| s.id == "Main").unwrap();
        assert_eq!(
            main2.balancer_refs,
            vec!["bal_Main_prio".to_string(), "bal_Main_auto".to_string()]
        );
    }

    #[test]
    fn test_effective_custom_router_name_prefers_settings_and_ignores_factory_default() {
        let mut store = RouterStoreData::factory_defaults();
        assert_eq!(store.effective_custom_router_name(), "");

        #[cfg(feature = "tg-bot")]
        {
            store.telegram.router_name = "DachaGW".to_string();
        }
        #[cfg(not(feature = "tg-bot"))]
        {
            store.telegram["router_name"] = json!("DachaGW");
        }
        assert_eq!(store.effective_custom_router_name(), "DachaGW");

        store.settings.router_name = "MainHomeRouter".to_string();
        assert_eq!(store.effective_custom_router_name(), "MainHomeRouter");
    }

    #[test]
    fn hash_heading_comments_persist_across_reboot_without_existing_issue_761() {
        let dom_raw = "#### 4pda ####\n4pda.ws\n4pda.to\n#### Gemini / Google AI ####\nai.google.dev\naida.googleapis.com";
        let ip_raw = "#### Cloud ####\n1.1.1.0/24\n#### Home ####\n10.10.0.0/16";
        let initial_sections = serde_json::json!({
            "settings": {
                ".type": "settings",
                ".name": "settings",
                ".index": 0,
                "show_tab_outbounds": "0",
                "show_tab_settings_advanced": "0",
                "show_tab_settings_ai": "0"
            },
            "sec_custom": {
                ".type": "section",
                ".name": "sec_custom",
                ".index": 1,
                "label": "Custom",
                "enabled": "1",
                "action": "proxy",
                "connection_type": "proxy",
                "domain": dom_raw,
                "ip_cidr": ip_raw
            },
            "cond_custom": {
                ".type": "condition",
                ".name": "cond_custom",
                ".index": 2,
                "name": "Grouped",
                "condition_type": "atomic",
                "domain": dom_raw,
                "ip_cidr": ip_raw
            }
        });

        let mut store = RouterStoreData::factory_defaults();
        store.import_from_json_sections(initial_sections.as_object().unwrap());

        assert!(!store.settings.show_tab_outbounds);
        assert!(!store.settings.show_tab_settings_advanced);
        assert!(!store.settings.show_tab_settings_ai);

        // Simulate reboot: persist RouterStoreData (`tachyon.json`), reload it, and rebuild
        // `config_sections.json` with `existing = None`.
        let serialized_store = serde_json::to_string(&store).unwrap();
        let reloaded_store: RouterStoreData = serde_json::from_str(&serialized_store).unwrap();

        let rebuilt = sync_store_to_json_sections(&reloaded_store, None);
        assert_eq!(
            rebuilt["settings"]["show_tab_outbounds"].as_str(),
            Some("0")
        );
        assert_eq!(
            rebuilt["settings"]["show_tab_settings_advanced"].as_str(),
            Some("0")
        );
        assert_eq!(
            rebuilt["settings"]["show_tab_settings_ai"].as_str(),
            Some("0")
        );
        assert_eq!(rebuilt["sec_custom"]["domain"].as_str(), Some(dom_raw));
        assert_eq!(rebuilt["sec_custom"]["ip_cidr"].as_str(), Some(ip_raw));
        assert_eq!(rebuilt["cond_custom"]["domain"].as_str(), Some(dom_raw));
        assert_eq!(rebuilt["cond_custom"]["ip_cidr"].as_str(), Some(ip_raw));
        assert!(rebuilt["sec_custom"].get("domains_raw").is_none());
        assert!(rebuilt["sec_custom"].get("user_subnets_raw").is_none());

        // Core config compilation must use only cleaned tokens without any `#` heading lines.
        let compiled = crate::config_gen::compile_core_config(&reloaded_store).unwrap();
        let compiled_str = compiled.to_string();
        assert!(!compiled_str.contains("4pda ####"));
        assert!(compiled_str.contains("4pda.ws"));
        assert!(compiled_str.contains("1.1.1.0/24"));
    }

    #[test]
    fn test_routing_profiles_and_section_mode_overrides_json_roundtrip() {
        let initial_sections = json!({
            "settings": {
                ".type": "settings",
                ".index": 0,
                "routing_profile_mode": "auto",
                "active_routing_profile": "Backup_WAN",
                "routing_profiles": [
                    {
                        "id": "Backup_WAN",
                        "name": "Резервный WAN",
                        "trigger_mode": "wan_iface",
                        "trigger_ifaces": ["wanb", "wanb", "wwan0"],
                        "routing_strategy_override": "full_tunnel",
                        "default_tunnel_section": "sec_vpn",
                        "kick_connections": "affected",
                        "priority": 200
                    }
                ]
            },
            "sec_vpn": {
                ".type": "section",
                ".index": 1,
                "label": "VPN",
                "connection_type": "proxy",
                "action": "connection",
                "mode_overrides": [
                    {
                        "mode": "backup_wan",
                        "behavior": "section",
                        "target_section_id": "sec_backup"
                    },
                    {
                        "mode": "whitelist",
                        "behavior": "inherit"
                    }
                ]
            }
        });

        let mut store = RouterStoreData::factory_defaults();
        store.import_from_json_sections(initial_sections.as_object().unwrap());

        assert_eq!(store.settings.routing_profile_mode, "auto");
        assert_eq!(store.settings.active_routing_profile, "backup_wan");
        assert_eq!(store.settings.routing_profiles.len(), 1);
        assert_eq!(store.settings.routing_profiles[0].id, "backup_wan");
        assert_eq!(
            store.settings.routing_profiles[0].trigger_ifaces,
            vec!["wanb".to_string(), "wwan0".to_string()]
        );

        let sec = store
            .sections
            .iter()
            .find(|s| s.id == "sec_vpn")
            .unwrap()
            .clone();
        assert_eq!(sec.mode_overrides.len(), 1);
        assert_eq!(sec.mode_overrides[0].mode, "backup_wan");
        assert_eq!(sec.mode_overrides[0].behavior, "section");
        assert_eq!(sec.mode_overrides[0].target_section_id, "sec_backup");

        // Re-import settings without profile keys (simulating another settings tab save)
        let partial_settings = json!({
            "settings": {
                ".type": "settings",
                ".index": 0,
                "router_name": "TestRouter"
            },
            "sec_vpn": {
                ".type": "section",
                ".index": 1,
                "label": "VPN Updated"
            }
        });
        store.import_from_json_sections(partial_settings.as_object().unwrap());
        assert_eq!(store.settings.routing_profiles.len(), 1);
        assert_eq!(store.settings.active_routing_profile, "backup_wan");
        assert_eq!(
            store
                .sections
                .iter()
                .find(|s| s.id == "sec_vpn")
                .unwrap()
                .mode_overrides
                .len(),
            1
        );

        let exported = sync_store_to_json_sections(&store, None);
        assert!(exported["settings"]["routing_profiles_json"].is_string());
        assert!(exported["sec_vpn"]["mode_overrides_json"].is_string());
        assert!(exported["settings"].get("routing_profiles").is_none());
        assert!(exported["sec_vpn"].get("mode_overrides").is_none());

        let mut roundtrip = RouterStoreData::factory_defaults();
        roundtrip.import_from_json_sections(exported.as_object().unwrap());
        assert_eq!(
            roundtrip.settings.routing_profiles,
            store.settings.routing_profiles
        );
        assert_eq!(
            roundtrip
                .sections
                .iter()
                .find(|s| s.id == "sec_vpn")
                .unwrap()
                .mode_overrides,
            sec.mode_overrides
        );
    }

    #[test]
    fn test_validate_webrtc_stun_exception_rules() {
        let valid_v4 = WebrtcStunException {
            id: "pc_ts".into(),
            enabled: true,
            label: "PC".into(),
            source: "192.168.1.50".into(),
            target_mode: "cidr".into(),
            target_cidrs: vec!["203.0.113.0/24".into()],
            udp_ports: vec![3478],
        };
        assert!(validate_webrtc_stun_exception(&valid_v4).is_ok());

        let valid_mac = WebrtcStunException {
            source: "aa:bb:cc:dd:ee:ff".into(),
            target_mode: "tailscale_derp".into(),
            target_cidrs: Vec::new(),
            ..valid_v4.clone()
        };
        assert!(validate_webrtc_stun_exception(&valid_mac).is_ok());

        let bad_empty_src = WebrtcStunException {
            source: "".into(),
            ..valid_v4.clone()
        };
        assert!(validate_webrtc_stun_exception(&bad_empty_src).is_err());

        let bad_wild_src = WebrtcStunException {
            source: "0.0.0.0/0".into(),
            ..valid_v4.clone()
        };
        assert!(validate_webrtc_stun_exception(&bad_wild_src).is_err());

        let bad_wild_dst = WebrtcStunException {
            target_cidrs: vec!["::/0".into()],
            ..valid_v4.clone()
        };
        assert!(validate_webrtc_stun_exception(&bad_wild_dst).is_err());

        let bad_empty_dst = WebrtcStunException {
            target_cidrs: Vec::new(),
            ..valid_v4.clone()
        };
        assert!(validate_webrtc_stun_exception(&bad_empty_dst).is_err());

        let bad_port = WebrtcStunException {
            udp_ports: vec![0],
            ..valid_v4
        };
        assert!(validate_webrtc_stun_exception(&bad_port).is_err());
    }

    #[test]
    fn test_user_subnets_edit_and_clear_survives_uci_roundtrip() {
        let mut store = RouterStoreData::default();
        let initial = serde_json::json!({
            "cond_ips": {
                ".type": "condition",
                ".name": "cond_ips",
                ".index": 0,
                "name": "Test IPs",
                "condition_type": "atomic",
                "ip_cidr": "162.159.207.0/32"
            },
            "sec_vpn": {
                ".type": "section",
                ".name": "sec_vpn",
                ".index": 1,
                "label": "VPN",
                "action": "proxy",
                "connection_type": "vless",
                "ip_cidr": "162.159.207.0/32"
            }
        });
        store.import_from_json_sections(initial.as_object().unwrap());

        let cond_subnets = |s: &RouterStoreData| {
            s.conditions
                .iter()
                .find(|c| c.id == "cond_ips")
                .expect("cond_ips")
                .user_subnets
                .clone()
        };
        let sec_subnets = |s: &RouterStoreData| {
            s.sections
                .iter()
                .find(|sec| sec.id == "sec_vpn")
                .expect("sec_vpn")
                .user_subnets
                .clone()
        };

        assert_eq!(cond_subnets(&store), vec!["162.159.207.0/32".to_string()]);
        assert_eq!(sec_subnets(&store), vec!["162.159.207.0/32".to_string()]);

        let exported = sync_store_to_json_sections(&store, Some(&initial));
        assert_eq!(exported["cond_ips"]["ip_cidr"], "162.159.207.0/32");
        assert_eq!(exported["sec_vpn"]["ip_cidr"], "162.159.207.0/32");
        assert!(exported["cond_ips"].get("user_subnets").is_none());
        assert!(exported["sec_vpn"].get("user_subnets").is_none());

        // Simulate replacing the IP in the UI even if a stale `user_subnets` key stayed in the mirror.
        let mut replaced = exported.clone();
        replaced["cond_ips"]["ip_cidr"] = serde_json::json!("104.20.26.136/32");
        replaced["cond_ips"]["user_subnets"] = serde_json::json!(["162.159.207.0/32"]);
        replaced["sec_vpn"]["ip_cidr"] = serde_json::json!("104.20.26.136/32");
        replaced["sec_vpn"]["user_subnets"] = serde_json::json!(["162.159.207.0/32"]);
        store.import_from_json_sections(replaced.as_object().unwrap());
        assert_eq!(cond_subnets(&store), vec!["104.20.26.136/32".to_string()]);
        assert_eq!(sec_subnets(&store), vec!["104.20.26.136/32".to_string()]);

        let reexported = sync_store_to_json_sections(&store, Some(&replaced));
        assert_eq!(reexported["cond_ips"]["ip_cidr"], "104.20.26.136/32");
        assert_eq!(reexported["sec_vpn"]["ip_cidr"], "104.20.26.136/32");
        assert!(reexported["cond_ips"].get("user_subnets").is_none());
        assert!(reexported["sec_vpn"].get("user_subnets").is_none());

        // Clearing `ip_cidr` (removal after re-export or empty string) must completely empty `user_subnets`.
        let mut cleared = reexported.clone();
        cleared["cond_ips"]
            .as_object_mut()
            .unwrap()
            .remove("ip_cidr");
        cleared["sec_vpn"]["ip_cidr"] = serde_json::json!("");
        cleared["sec_vpn"]["user_subnets"] = serde_json::json!(["104.20.26.136/32"]);
        store.import_from_json_sections(cleared.as_object().unwrap());
        assert!(cond_subnets(&store).is_empty());
        assert!(sec_subnets(&store).is_empty());

        let final_export = sync_store_to_json_sections(&store, Some(&cleared));
        assert!(final_export["cond_ips"].get("ip_cidr").is_none());
        assert!(final_export["cond_ips"].get("user_subnets").is_none());
        assert!(final_export["sec_vpn"].get("ip_cidr").is_none());
        assert!(final_export["sec_vpn"].get("user_subnets").is_none());
    }

    #[test]
    fn test_routing_section_mac_in_source_ip_cidr_survives_uci_and_json_roundtrip() {
        let mut store = RouterStoreData::default();
        let initial = serde_json::json!({
            "sec_tv": {
                ".type": "section",
                ".name": "sec_tv",
                ".index": 0,
                "label": "TV",
                "enabled": "1",
                "action": "connection",
                "source_ip_cidr": ["192.168.1.50", "aa:bb:cc:dd:ee:ff", "11-22-33-44-55-66"]
            }
        });
        store.import_from_json_sections(initial.as_object().unwrap());

        let sec = store
            .sections
            .iter()
            .find(|s| s.id == "sec_tv")
            .expect("sec_tv");
        assert_eq!(sec.source_ip_cidr, vec!["192.168.1.50".to_string()]);
        assert_eq!(
            sec.source_macs,
            vec![
                "aa:bb:cc:dd:ee:ff".to_string(),
                "11:22:33:44:55:66".to_string()
            ]
        );

        let exported = sync_store_to_json_sections(&store, Some(&initial));
        assert_eq!(
            exported["sec_tv"]["source_ip_cidr"],
            serde_json::json!(["192.168.1.50"])
        );
        assert_eq!(
            exported["sec_tv"]["source_macs"],
            serde_json::json!(["aa:bb:cc:dd:ee:ff", "11:22:33:44:55:66"])
        );

        let mut store_reimported = RouterStoreData::default();
        store_reimported.import_from_json_sections(exported.as_object().unwrap());
        let sec2 = store_reimported
            .sections
            .iter()
            .find(|s| s.id == "sec_tv")
            .expect("sec_tv after roundtrip");
        assert_eq!(sec2.source_ip_cidr, vec!["192.168.1.50".to_string()]);
        assert_eq!(
            sec2.source_macs,
            vec![
                "aa:bb:cc:dd:ee:ff".to_string(),
                "11:22:33:44:55:66".to_string()
            ]
        );
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_uci_import_mieru_listen_port_range_clears_stale_and_updates_multi_spec() {
        let mut store = RouterStoreData::empty_base();
        let sections = serde_json::json!({
            "srv_stale": {
                ".type": "server",
                ".name": "srv_stale",
                ".index": 0,
                "protocol": "mieru",
                "listen_port": "8443",
                "listen_port_range": "2012-2022"
            },
            "srv_new_range": {
                ".type": "server",
                ".name": "srv_new_range",
                ".index": 1,
                "protocol": "mieru",
                "listen_port": "3000-3010",
                "listen_port_range": "2012-2022"
            },
            "srv_list": {
                ".type": "server",
                ".name": "srv_list",
                ".index": 2,
                "protocol": "mieru",
                "listen_port": "4010, 4020"
            },
            "srv_valid_range": {
                ".type": "server",
                ".name": "srv_valid_range",
                ".index": 3,
                "protocol": "mieru",
                "listen_port": "2012",
                "listen_port_range": "2012-2022"
            }
        });
        store.import_from_json_sections(sections.as_object().unwrap());

        let stale = store
            .servers
            .iter()
            .find(|s| s.id == "srv_stale")
            .expect("srv_stale");
        assert_eq!(stale.listen_port, 8443);
        assert_eq!(stale.listen_port_range, "");

        let new_range = store
            .servers
            .iter()
            .find(|s| s.id == "srv_new_range")
            .expect("srv_new_range");
        assert_eq!(new_range.listen_port, 3000);
        assert_eq!(new_range.listen_port_range, "3000-3010");

        let list = store
            .servers
            .iter()
            .find(|s| s.id == "srv_list")
            .expect("srv_list");
        assert_eq!(list.listen_port, 4010);
        assert_eq!(list.listen_port_range, "4010, 4020");

        let valid = store
            .servers
            .iter()
            .find(|s| s.id == "srv_valid_range")
            .expect("srv_valid_range");
        assert_eq!(valid.listen_port, 2012);
        assert_eq!(valid.listen_port_range, "2012-2022");
    }

    #[test]
    fn test_issue_804_uci_import_and_migration_condition_operator_default_or_v1() {
        // 1. UCI import without condition_operator or with empty condition_operator defaults to "or"
        let uci_raw = "\
config condition 'cond_one'
\toption enabled '1'
\toption name 'Set One'
\tlist user_domains 'one.example'

config condition 'cond_two'
\toption enabled '1'
\toption name 'Set Two'
\tlist user_domains 'two.example'

config section 'sec_two_sets'
\toption enabled '1'
\toption label 'Two Pool Sets'
\toption action 'proxy'
\tlist condition_refs 'cond_one'
\tlist condition_refs 'cond_two'

config section 'sec_empty_op'
\toption enabled '1'
\toption label 'Empty Op'
\toption action 'proxy'
\toption condition_operator ''
\tlist condition_refs 'cond_one'
";
        let blocks = parse_legacy_uci_blocks(uci_raw);
        let mut imported_store = RouterStoreData::empty_base();
        imported_store.import_from_blocks_with_cache(&blocks, Path::new("/nonexistent-sub-cache"));
        let s1 = imported_store
            .sections
            .iter()
            .find(|s| s.id == "sec_two_sets")
            .expect("sec_two_sets");
        assert_eq!(s1.condition_operator, "or");
        let s2 = imported_store
            .sections
            .iter()
            .find(|s| s.id == "sec_empty_op")
            .expect("sec_empty_op");
        assert_eq!(s2.condition_operator, "or");

        // 2. Migration section_condition_operator_default_or_v1:
        //    - restores wiped empty cond_ai ("AI & Cloud Services")
        //    - migrates <2 refs with "and"/"" to "or"
        //    - migrates >=2 destination-only refs with "and" and empty expression to "or"
        //    - preserves intentional device AND destination and TCP AND port intersections
        //    - is idempotent via applied_migrations
        let mut store = RouterStoreData::empty_base();
        store.conditions = vec![
            TrafficCondition {
                id: "cond_ai".to_string(),
                enabled: true,
                name: "AI & Cloud Services".to_string(),
                condition_type: "atomic".to_string(),
                community_subnets: true,
                ..Default::default()
            },
            TrafficCondition {
                id: "cond_media".to_string(),
                enabled: true,
                name: "YouTube & Media".to_string(),
                condition_type: "atomic".to_string(),
                community_lists: vec!["youtube".to_string()],
                ..Default::default()
            },
            TrafficCondition {
                id: "cond_device".to_string(),
                enabled: true,
                name: "Gaming PC".to_string(),
                condition_type: "atomic".to_string(),
                client_ips: vec!["192.168.1.50/32".to_string()],
                ..Default::default()
            },
            TrafficCondition {
                id: "cond_tcp".to_string(),
                enabled: true,
                name: "TCP Only".to_string(),
                condition_type: "atomic".to_string(),
                l4_proto: "tcp".to_string(),
                ..Default::default()
            },
            TrafficCondition {
                id: "cond_port_443".to_string(),
                enabled: true,
                name: "Port 443".to_string(),
                condition_type: "atomic".to_string(),
                ports: vec!["443".to_string()],
                ..Default::default()
            },
        ];
        store.sections = vec![
            RoutingSection {
                id: "sec_single_and".to_string(),
                enabled: true,
                condition_refs: vec!["cond_media".to_string()],
                condition_operator: "and".to_string(),
                ..Default::default()
            },
            RoutingSection {
                id: "sec_two_dest_and".to_string(),
                enabled: true,
                condition_refs: vec!["cond_ai".to_string(), "cond_media".to_string()],
                condition_operator: "and".to_string(),
                ..Default::default()
            },
            RoutingSection {
                id: "sec_device_and_dest".to_string(),
                enabled: true,
                condition_refs: vec!["cond_device".to_string(), "cond_media".to_string()],
                condition_operator: "and".to_string(),
                ..Default::default()
            },
            RoutingSection {
                id: "sec_tcp_and_port".to_string(),
                enabled: true,
                condition_refs: vec!["cond_tcp".to_string(), "cond_port_443".to_string()],
                condition_operator: "and".to_string(),
                ..Default::default()
            },
            RoutingSection {
                id: "sec_explicit_not".to_string(),
                enabled: true,
                condition_refs: vec!["cond_media".to_string()],
                condition_operator: "not".to_string(),
                ..Default::default()
            },
        ];

        assert!(store.apply_section_condition_operator_default_or_v1());
        assert!(
            store
                .applied_migrations
                .iter()
                .any(|m| m == "section_condition_operator_default_or_v1")
        );

        let restored_ai = store
            .conditions
            .iter()
            .find(|c| c.id == "cond_ai")
            .expect("cond_ai");
        assert_eq!(
            restored_ai.community_lists,
            vec![
                "openai".to_string(),
                "anthropic".to_string(),
                "google_ai".to_string()
            ]
        );

        let by_id = |id: &str| {
            store
                .sections
                .iter()
                .find(|s| s.id == id)
                .expect(id)
                .condition_operator
                .as_str()
        };
        assert_eq!(by_id("sec_single_and"), "or");
        assert_eq!(by_id("sec_two_dest_and"), "or");
        assert_eq!(by_id("sec_device_and_dest"), "and");
        assert_eq!(by_id("sec_tcp_and_port"), "and");
        assert_eq!(by_id("sec_explicit_not"), "not");

        // Idempotency: user can explicitly switch a 2-dest section back to "and" or clear cond_ai later
        store.sections[1].condition_operator = "and".to_string();
        store.conditions[0].community_lists.clear();
        assert!(!store.apply_section_condition_operator_default_or_v1());
        assert_eq!(store.sections[1].condition_operator, "and");
        assert!(store.conditions[0].community_lists.is_empty());

        // Boolean expression parser check
        let expr =
            parse_condition_bool_expr("cond_ai OR (cond_device AND NOT cond_media)").expect("expr");
        assert_eq!(
            expr,
            ConditionBoolExpr::Or(vec![
                ConditionBoolExpr::Cond("cond_ai".to_string()),
                ConditionBoolExpr::And(vec![
                    ConditionBoolExpr::Cond("cond_device".to_string()),
                    ConditionBoolExpr::Not(Box::new(ConditionBoolExpr::Cond(
                        "cond_media".to_string()
                    ))),
                ]),
            ])
        );
    }

    #[test]
    fn test_issue839_awg_outbound_fields_survive_yaml_reboot_and_edit_roundtrip() {
        let uci = "\
config outbound_source 'awg_v4'
\toption enabled '1'
\toption name 'AWG IPv4'
\toption source_type 'awg'
\toption awg_version '2.0'
\toption awg_private_key 'PRIVKEY_V4=='
\toption awg_peer_public_key 'PUBKEY_V4=='
\toption awg_preshared_key 'PSK_V4=='
\toption awg_server_address '203.0.113.10'
\toption awg_server_port '51820'
\toption awg_mtu '1408'
\tlist awg_local_address '10.8.0.2/32'

config outbound_source 'awg_v6'
\toption enabled '1'
\toption name 'AWG IPv6'
\toption source_type 'awg'
\toption awg_private_key 'PRIVKEY_V6=='
\toption awg_peer_public_key 'PUBKEY_V6=='
\toption awg_server_address '2001:db8::10'
\toption awg_server_port '2408'
\toption awg_mtu '1280'
\tlist awg_local_address '10.9.0.2/32'
";
        let parsed = parse_uci_text_to_json_sections(uci);
        let mut store = RouterStoreData::default();
        store.import_from_json_sections(&parsed);

        // Simulate router reboot: YAML serialization/deserialization without `existing` UCI sections.
        let store_val = serde_json::to_value(&store).expect("serialize store json");
        let yaml = crate::yaml_codec::to_yaml_string(&store_val);
        let parsed_val = crate::yaml_codec::parse_yaml(&yaml).expect("parse yaml after reboot");
        let rebooted: RouterStoreData =
            serde_json::from_value(parsed_val).expect("deserialize store after reboot");
        let exported = sync_store_to_json_sections(&rebooted, None);

        assert_eq!(exported["awg_v4"]["awg_private_key"], "PRIVKEY_V4==");
        assert_eq!(exported["awg_v4"]["awg_peer_public_key"], "PUBKEY_V4==");
        assert_eq!(exported["awg_v4"]["awg_preshared_key"], "PSK_V4==");
        assert_eq!(exported["awg_v4"]["awg_server_address"], "203.0.113.10");
        assert_eq!(exported["awg_v4"]["awg_server_port"], "51820");
        assert_eq!(exported["awg_v4"]["awg_mtu"], "1408");
        assert_eq!(exported["awg_v4"]["wg_endpoint"], "203.0.113.10:51820");

        assert_eq!(exported["awg_v6"]["awg_private_key"], "PRIVKEY_V6==");
        assert_eq!(exported["awg_v6"]["awg_peer_public_key"], "PUBKEY_V6==");
        assert_eq!(exported["awg_v6"]["awg_server_address"], "2001:db8::10");
        assert_eq!(exported["awg_v6"]["awg_server_port"], "2408");
        assert_eq!(exported["awg_v6"]["awg_mtu"], "1280");
        assert_eq!(exported["awg_v6"]["wg_endpoint"], "[2001:db8::10]:2408");

        // Editing awg_* fields and clearing awg_preshared_key / awg_mtu must not resurrect old wg_* values.
        let mut edited = exported.clone();
        edited["awg_v4"]["awg_private_key"] = serde_json::json!("NEW_PRIV==");
        edited["awg_v4"]["awg_server_address"] = serde_json::json!("198.51.100.77");
        edited["awg_v4"]["awg_server_port"] = serde_json::json!("55555");
        edited["awg_v4"]["awg_preshared_key"] = serde_json::json!("");
        edited["awg_v4"]["awg_mtu"] = serde_json::json!("");

        let mut edited_store = RouterStoreData::default();
        edited_store.import_from_json_sections(edited.as_object().unwrap());
        let src4 = edited_store
            .outbound_sources
            .iter()
            .find(|s| s.id == "awg_v4")
            .unwrap();
        assert_eq!(src4.wg_private_key, "NEW_PRIV==");
        assert_eq!(src4.wg_endpoint, "198.51.100.77:55555");
        assert!(src4.wg_preshared_key.is_empty());
        assert_eq!(src4.wg_mtu, 0);

        let re_exported = sync_store_to_json_sections(&edited_store, Some(&edited));
        assert_eq!(re_exported["awg_v4"]["awg_private_key"], "NEW_PRIV==");
        assert_eq!(re_exported["awg_v4"]["awg_server_address"], "198.51.100.77");
        assert_eq!(re_exported["awg_v4"]["awg_server_port"], "55555");
        assert!(re_exported["awg_v4"].get("awg_preshared_key").is_none());
        assert!(re_exported["awg_v4"].get("awg_mtu").is_none());
    }

    #[test]
    fn test_source_policies_serde_roundtrip_skips_runtime() {
        let cond = TrafficCondition {
            source_macs: vec!["aa:bb:cc:dd:ee:01".into()],
            source_policies: vec!["Policy1".into()],
            resolved_policy_macs: vec!["11:22:33:44:55:66".into()],
            unresolved_source_policies: vec!["Ghost".into()],
            ..Default::default()
        };
        let json = serde_json::to_string(&cond).unwrap();
        assert!(!json.contains("resolved_policy_macs"));
        assert!(!json.contains("unresolved_source_policies"));
        let back: TrafficCondition = serde_json::from_str(&json).unwrap();
        assert_eq!(back.source_policies, vec!["Policy1".to_string()]);
        assert!(back.resolved_policy_macs.is_empty());
    }

    #[tokio::test]
    async fn test_load_or_create_applies_policy_cache() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "tachyon-policy-cache-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");

        let mut data = RouterStoreData::empty_base();
        data.conditions.push(TrafficCondition {
            id: "c1".into(),
            source_policies: vec!["Policy1".into()],
            ..Default::default()
        });
        let store_path = dir.join("store.json");
        std::fs::write(&store_path, serde_json::to_string(&data).unwrap()).unwrap();

        let mut snap = crate::keenetic_policy::PolicySnapshot::default();
        snap.policies
            .push(crate::keenetic_policy::PolicyCacheEntry {
                id: "Policy1".into(),
                description: String::new(),
                macs: vec!["aa:bb:cc:dd:ee:01".into()],
            });
        crate::keenetic_policy::save_cache(&dir.join("keenetic-policy-macs.json"), &mut snap)
            .unwrap();

        let state = AppState::load_or_create(&store_path).unwrap();
        let d = state.data.read().await;
        assert_eq!(
            d.conditions[0].resolved_policy_macs,
            vec!["aa:bb:cc:dd:ee:01".to_string()]
        );
        assert!(d.conditions[0].unresolved_source_policies.is_empty());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn test_effective_source_macs_unions_and_dedups() {
        let mut s = RoutingSection {
            source_macs: vec!["AA:BB:CC:DD:EE:01".into()],
            resolved_policy_macs: vec![
                "aa:bb:cc:dd:ee:01".into(),
                "11:22:33:44:55:66".into(),
                "bogus".into(),
            ],
            ..Default::default()
        };
        let eff = s.effective_source_macs();
        assert_eq!(
            eff,
            vec![
                "aa:bb:cc:dd:ee:01".to_string(),
                "11:22:33:44:55:66".to_string()
            ]
        );
        assert!(!s.source_scope_failed_closed());
        s.source_policies = vec!["Ghost".into()];
        s.unresolved_source_policies = vec!["Ghost".into()];
        assert!(s.source_scope_failed_closed());
    }

    #[test]
    fn test_cleanup_dangling_section_refs_removes_all_links() {
        let mut data = RouterStoreData::default();
        data.settings.default_tunnel_section = "S_YT_copy".to_string();
        data.settings.dns_detour_section = "S_YT_copy".to_string();
        data.settings.routing_profiles.push(RoutingProfile {
            id: "backup".to_string(),
            default_tunnel_section: "S_YT_copy".to_string(),
            ..Default::default()
        });
        data.sections.push(RoutingSection {
            id: "Main".to_string(),
            outbound_detour_enabled: true,
            outbound_detour_section: "S_YT_copy".to_string(),
            dns_detour_section: "S_YT_copy".to_string(),
            mode_overrides: vec![SectionModeOverride {
                mode: "backup".to_string(),
                target_section_id: "S_YT_copy".to_string(),
                ..Default::default()
            }],
            ..Default::default()
        });
        data.balancers.push(BalancerConfig {
            id: "Bl_VPN".to_string(),
            fallback_section: "S_YT_copy".to_string(),
            ..Default::default()
        });
        data.outbound_sources.push(OutboundSource {
            id: "src1".to_string(),
            download_via_proxy_section: "S_YT_copy".to_string(),
            outbound_detour_section: "S_YT_copy".to_string(),
            ..Default::default()
        });

        data.cleanup_dangling_section_refs("S_YT_copy");

        assert!(data.settings.default_tunnel_section.is_empty());
        assert!(data.settings.dns_detour_section.is_empty());
        assert!(
            data.settings.routing_profiles[0]
                .default_tunnel_section
                .is_empty()
        );
        assert!(!data.sections[0].outbound_detour_enabled);
        assert!(data.sections[0].outbound_detour_section.is_empty());
        assert!(data.sections[0].dns_detour_section.is_empty());
        assert!(data.sections[0].mode_overrides.is_empty());
        assert!(data.balancers[0].fallback_section.is_empty());
        assert!(
            data.outbound_sources[0]
                .download_via_proxy_section
                .is_empty()
        );
        assert!(data.outbound_sources[0].outbound_detour_section.is_empty());
    }

    #[test]
    fn test_issues_857_858_sni_custom_json_and_urltest_active_check_sync() {
        let mut data = RouterStoreData::default();
        data.outbound_sources.push(OutboundSource {
            id: "src_naive".to_string(),
            enabled: true,
            source_type: "naive".to_string(),
            server: "new.example.com".to_string(),
            sni: "new.example.com".to_string(),
            tls_sni: "old.example.com".to_string(),
            ..Default::default()
        });
        data.outbound_sources.push(OutboundSource {
            id: "src_legacy_json".to_string(),
            enabled: true,
            source_type: "custom_json".to_string(),
            custom_json:
                r#"{"type":"socks","tag":"legacy-socks","server":"127.0.0.1","server_port":1080}"#
                    .to_string(),
            ..Default::default()
        });
        data.balancers.push(BalancerConfig {
            id: "bal_ut".to_string(),
            enabled: true,
            name: "Fast".to_string(),
            balancer_type: "urltest".to_string(),
            check_interval: 180,
            active_check_interval: "15s".to_string(),
            urltest_active_check_interval: String::new(),
            ..Default::default()
        });

        let synced = sync_store_to_json_sections(&data, None);
        assert_eq!(synced["src_naive"]["sni"], "new.example.com");
        assert_eq!(synced["src_naive"]["tls_sni"], "new.example.com");
        assert_eq!(synced["src_legacy_json"]["source_type"], "outbound_json");
        assert_eq!(
            synced["src_legacy_json"]["outbound_jsons"],
            json!([
                r#"{"type":"socks","tag":"legacy-socks","server":"127.0.0.1","server_port":1080}"#
            ])
        );
        assert!(
            synced["bal_ut"].get("active_check_interval").is_none(),
            "urltest balancer must not export priority active_check_interval=15s"
        );
        assert_eq!(synced["bal_ut"]["check_interval"], "3m");
    }

    #[test]
    fn test_amnezia_premium_source_serde_and_uci_roundtrip() {
        let legacy_json = json!({
            "id": "src_sub",
            "name": "Legacy",
            "source_type": "subscription"
        });
        let legacy: OutboundSource =
            serde_json::from_value(legacy_json).expect("deserialize legacy source");
        assert!(legacy.amnezia_premium_key.is_empty());
        assert!(legacy.amnezia_premium_meta.is_none());
        let serialized = serde_json::to_value(&legacy).expect("serialize legacy");
        assert!(serialized.get("amnezia_premium_key").is_none());
        assert!(serialized.get("amnezia_premium_meta").is_none());

        let mut data = RouterStoreData::default();
        data.outbound_sources.push(OutboundSource {
            id: "amz_prem_1".to_string(),
            enabled: true,
            name: "Amnezia Premium".to_string(),
            source_type: "amnezia_premium".to_string(),
            amnezia_premium_key: "vpn://testkey".to_string(),
            amnezia_premium_endpoint: "https://gw.example.invalid".to_string(),
            amnezia_premium_public_key:
                "-----BEGIN PUBLIC KEY-----\nTEST\n-----END PUBLIC KEY-----".to_string(),
            amnezia_premium_protocol: "all".to_string(),
            amnezia_device_uuid: "11111111-1111-4111-8111-111111111111".to_string(),
            amnezia_wg_privkey: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".to_string(),
            amnezia_xray_uuid: "22222222-2222-4222-8222-222222222222".to_string(),
            amnezia_premium_meta: Some(Box::new(AmneziaPremiumMeta {
                description: "Premium Plan".to_string(),
                api_endpoint: "https://gw.example.invalid".to_string(),
                service_type: "amnezia-premium".to_string(),
                subscription_status: "active".to_string(),
                end_date: "2027-01-01T00:00:00Z".to_string(),
                expire_unix: 1_798_761_600,
                active_device_count: Some(1),
                max_device_count: Some(5),
                locations: vec![AmneziaPremiumLocation {
                    country_code: "DE".to_string(),
                    country_name: "Germany".to_string(),
                    protocols: vec!["awg".to_string(), "xray".to_string()],
                }],
                active_countries: Vec::new(),
                last_error: String::new(),
                last_sync_unix: 1_750_000_000,
                rate_limited_until_unix: 0,
            })),
            ..Default::default()
        });

        let synced = sync_store_to_json_sections(&data, None);
        let mut reimported = RouterStoreData::default();
        reimported.import_from_json_sections(synced.as_object().expect("sections object"));
        let got = reimported
            .outbound_sources
            .iter()
            .find(|s| s.id == "amz_prem_1")
            .expect("amz_prem_1");
        assert_eq!(got.source_type, "amnezia_premium");
        assert_eq!(got.amnezia_premium_key, "vpn://testkey");
        assert_eq!(got.amnezia_premium_endpoint, "https://gw.example.invalid");
        assert_eq!(got.amnezia_premium_protocol, "all");
        assert_eq!(
            got.amnezia_device_uuid,
            "11111111-1111-4111-8111-111111111111"
        );
        assert_eq!(
            got.amnezia_wg_privkey,
            "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="
        );
        assert_eq!(
            got.amnezia_xray_uuid,
            "22222222-2222-4222-8222-222222222222"
        );
        let meta = got.amnezia_premium_meta.as_ref().expect("meta preserved");
        assert_eq!(meta.subscription_status, "active");
        assert_eq!(meta.locations.len(), 1);
        assert_eq!(meta.locations[0].country_code, "DE");
        assert_eq!(meta.locations[0].protocols, vec!["awg", "xray"]);
    }

    #[test]
    fn test_subscription_fetch_settings_change_clears_preferred_user_agent_and_keeps_cache() {
        let mut store = RouterStoreData::default();
        store.outbound_sources.push(OutboundSource {
            id: "sub_1".to_string(),
            enabled: true,
            name: "Sub 1".to_string(),
            source_type: "subscription".to_string(),
            subscription_urls: vec!["https://example.com/sub".to_string()],
            auto_user_agent: true,
            user_agent: String::new(),
            auto_hwid: true,
            hwid: String::new(),
            sub_preferred_user_agent: "Happ/4.6.2".to_string(),
            cached_nodes: vec![ParsedProxyNode {
                tag: "node-1".to_string(),
                protocol: "vless".to_string(),
                server: "1.example.com".to_string(),
                server_port: 443,
                ..Default::default()
            }],
            ..Default::default()
        });

        // 1. Unchanged fetch settings preserve cached_nodes AND sub_preferred_user_agent.
        let same_sections = sync_store_to_json_sections(&store, None);
        store.import_from_json_sections(same_sections.as_object().unwrap());
        let after_same = store
            .outbound_sources
            .iter()
            .find(|s| s.id == "sub_1")
            .unwrap();
        assert_eq!(after_same.cached_nodes.len(), 1);
        assert_eq!(after_same.sub_preferred_user_agent, "Happ/4.6.2");

        // 2. Switching to manual user_agent clears sub_preferred_user_agent while keeping cached_nodes.
        let mut manual_sections = same_sections.clone();
        manual_sections["sub_1"]["auto_user_agent"] = json!("0");
        manual_sections["sub_1"]["user_agent"] = json!("v2rayNG/2.3.15");
        store.import_from_json_sections(manual_sections.as_object().unwrap());
        let after_manual = store
            .outbound_sources
            .iter()
            .find(|s| s.id == "sub_1")
            .unwrap();
        assert_eq!(after_manual.cached_nodes.len(), 1);
        assert!(after_manual.sub_preferred_user_agent.is_empty());

        // 3. Switching back to auto_user_agent=true even if a stale preferred UA remained clears it.
        store.outbound_sources[0].sub_preferred_user_agent = "StaleManual/1.0".to_string();
        let mut auto_sections = manual_sections.clone();
        auto_sections["sub_1"]["auto_user_agent"] = json!("1");
        store.import_from_json_sections(auto_sections.as_object().unwrap());
        let after_auto = store
            .outbound_sources
            .iter()
            .find(|s| s.id == "sub_1")
            .unwrap();
        assert_eq!(after_auto.cached_nodes.len(), 1);
        assert!(after_auto.sub_preferred_user_agent.is_empty());

        // 4. Changing HWID / device headers / accept_language clears sub_preferred_user_agent.
        store.outbound_sources[0].sub_preferred_user_agent = "Happ/4.6.2".to_string();
        let mut hdr_sections = auto_sections.clone();
        hdr_sections["sub_1"]["accept_language"] = json!("ru-RU");
        store.import_from_json_sections(hdr_sections.as_object().unwrap());
        let after_hdr = store
            .outbound_sources
            .iter()
            .find(|s| s.id == "sub_1")
            .unwrap();
        assert!(after_hdr.sub_preferred_user_agent.is_empty());

        let base = OutboundSource {
            subscription_urls: vec!["https://example.com/sub".to_string()],
            auto_user_agent: true,
            auto_hwid: true,
            ..Default::default()
        };
        let mut changed = base.clone();
        changed.device_os = "Android".to_string();
        assert!(subscription_fetch_settings_changed(&base, &changed));
        assert!(!subscription_fetch_settings_changed(&base, &base));
    }
}
