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
pub(super) struct FallbackAtomicU64(pub(super) std::sync::Mutex<u64>);

#[cfg(any(not(target_has_atomic = "64"), test))]
impl FallbackAtomicU64 {
    const fn new(val: u64) -> Self {
        Self(std::sync::Mutex::new(val))
    }

    pub(super) fn load(&self, _order: Ordering) -> u64 {
        *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn store(&self, val: u64, _order: Ordering) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = val;
    }

    pub(super) fn fetch_add(&self, val: u64, _order: Ordering) -> u64 {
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

#[inline(never)]
pub(crate) fn parse_value_from_str(s: &str) -> serde_json::Result<Value> {
    serde_json::from_str(s)
}

#[inline(never)]
pub(crate) fn parse_value_from_slice(b: &[u8]) -> serde_json::Result<Value> {
    serde_json::from_slice(b)
}

#[inline(never)]
pub(crate) fn pretty_string_from_value(v: &Value) -> serde_json::Result<String> {
    serde_json::to_string_pretty(v)
}

#[inline(never)]
pub(crate) fn pretty_vec_from_value(v: &Value) -> serde_json::Result<Vec<u8>> {
    serde_json::to_vec_pretty(v)
}

pub fn to_json_value_via_compact<T: Serialize>(v: &T) -> serde_json::Result<Value> {
    let s = serde_json::to_string(v)?;
    parse_value_from_str(&s)
}

pub fn to_json_string_pretty_via_compact<T: Serialize>(v: &T) -> serde_json::Result<String> {
    let val = to_json_value_via_compact(v)?;
    pretty_string_from_value(&val)
}

pub fn to_json_vec_pretty_via_compact<T: Serialize>(v: &T) -> serde_json::Result<Vec<u8>> {
    let val = to_json_value_via_compact(v)?;
    pretty_vec_from_value(&val)
}

pub fn from_json_str_via_value<T: serde::de::DeserializeOwned>(s: &str) -> serde_json::Result<T> {
    serde_json::from_value(parse_value_from_str(s)?)
}

pub fn from_json_slice_via_value<T: serde::de::DeserializeOwned>(
    b: &[u8],
) -> serde_json::Result<T> {
    serde_json::from_value(parse_value_from_slice(b)?)
}

pub(crate) trait JsonMapExt {
    fn set_str(&mut self, k: &str, v: &str);
    fn set_bool(&mut self, k: &str, v: bool);
    fn set_val(&mut self, k: &str, v: Value);
}

#[inline(never)]
fn json_val_insert(target: &mut Value, k: &str, v: Value) {
    if target.is_null() {
        *target = Value::Object(serde_json::Map::new());
    }
    if let Value::Object(map) = target {
        map.insert(k.to_string(), v);
    } else {
        target[k] = v;
    }
}

impl JsonMapExt for serde_json::Map<String, Value> {
    #[inline(never)]
    fn set_str(&mut self, k: &str, v: &str) {
        self.insert(k.to_string(), Value::String(v.to_string()));
    }

    #[inline(never)]
    fn set_bool(&mut self, k: &str, v: bool) {
        self.insert(k.to_string(), Value::Bool(v));
    }

    #[inline(never)]
    fn set_val(&mut self, k: &str, v: Value) {
        self.insert(k.to_string(), v);
    }
}

impl JsonMapExt for Value {
    #[inline(never)]
    fn set_str(&mut self, k: &str, v: &str) {
        json_val_insert(self, k, Value::String(v.to_string()));
    }

    #[inline(never)]
    fn set_bool(&mut self, k: &str, v: bool) {
        json_val_insert(self, k, Value::Bool(v));
    }

    #[inline(never)]
    fn set_val(&mut self, k: &str, v: Value) {
        json_val_insert(self, k, v);
    }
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

pub(super) fn default_true() -> bool {
    true
}

pub(super) fn default_panel_auth_mode() -> String {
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

pub(super) fn default_ui_mode() -> String {
    "simple".to_string()
}

pub(super) fn default_ipv6_mode() -> String {
    "auto".to_string()
}

pub(super) fn default_tun_inet4() -> String {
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

pub(super) fn default_sidebar_pos() -> String {
    "left".to_string()
}

pub(super) fn default_sub_wan_port() -> u16 {
    8449
}

pub(super) fn default_adaptive_checkpoint_interval_secs() -> u64 {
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
            && let Ok(obj) = from_json_str_via_value::<BTreeMap<String, Vec<u16>>>(trimmed)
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

pub(super) fn deserialize_expected_status_by_url<'de, D>(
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

pub(super) fn default_accent_theme() -> String {
    "blue".to_string()
}

pub(super) fn default_lang() -> String {
    "ru".to_string()
}

pub(super) fn default_dashboard_preset() -> String {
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

pub(super) fn default_ebpf_proto() -> String {
    "tcp,udp".to_string()
}

pub(super) fn default_proxy_mode() -> String {
    "tproxy".to_string()
}

pub(super) fn default_tun_iface() -> String {
    "tun0".to_string()
}

pub(super) fn default_tun_stack() -> String {
    "mixed".to_string()
}

pub(super) fn default_tun_mtu() -> u16 {
    1400
}

pub(super) fn default_dns_type() -> String {
    "udp".to_string()
}

pub(super) fn deserialize_bool_from_str_or_bool<'de, D>(de: D) -> Result<bool, D::Error>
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

pub(super) fn deserialize_opt_bool_from_str_or_bool<'de, D>(de: D) -> Result<Option<bool>, D::Error>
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

pub(super) fn deserialize_u32_from_str_or_num<'de, D>(de: D) -> Result<u32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    match serde_json::Value::deserialize(de)? {
        Value::Number(n) => Ok(n.as_u64().and_then(|v| u32::try_from(v).ok()).unwrap_or(0)),
        Value::String(s) => Ok(s.trim().parse::<u32>().unwrap_or(0)),
        _ => Ok(0),
    }
}

pub(super) fn parse_detect_server_country_uci(raw: Option<&str>) -> (bool, String) {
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

pub(super) fn format_detect_server_country_uci(enabled: bool, mode: &str) -> &str {
    if !enabled {
        "none"
    } else {
        let trimmed = mode.trim();
        if trimmed.is_empty() { "1" } else { trimmed }
    }
}

pub(super) fn default_dns_strategy() -> String {
    "prefer_ipv4".to_string()
}

pub(super) fn default_entware_dns_mode() -> String {
    "redirect".to_string()
}

pub(super) fn default_entware_dns_port() -> u16 {
    1053
}

pub(super) fn default_stream_port() -> u16 {
    8090
}

pub(super) fn default_dns_ttl() -> u32 {
    60
}

pub(super) fn default_latency_url() -> String {
    "https://www.gstatic.com/generate_204".to_string()
}

pub(super) fn default_balancer_tolerance() -> u32 {
    50
}

pub(super) fn default_log_level() -> String {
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

pub(super) fn default_sub_format() -> String {
    "base64".to_string()
}

pub(super) fn default_sub_mode() -> String {
    "all".to_string()
}

pub(super) fn default_sub_scheme() -> String {
    "https".to_string()
}

pub(super) fn default_sub_title() -> String {
    "Tachyon Router".to_string()
}

pub(super) fn default_tab_name() -> String {
    "dashboard".to_string()
}

pub(super) fn default_routing_strategy() -> String {
    "split".to_string()
}

#[cfg(feature = "tg-bot")]
pub(super) fn default_quiet_start() -> String {
    "23:00".to_string()
}

#[cfg(feature = "tg-bot")]
pub(super) fn default_quiet_end() -> String {
    "07:00".to_string()
}

pub(super) fn default_tunnel_section_name() -> String {
    "Main".to_string()
}

pub(super) fn default_tun_udp_timeout() -> String {
    "5m".to_string()
}

pub(super) fn default_tcp_profile() -> String {
    "default".to_string()
}

pub(super) fn default_threshold_3() -> u32 {
    3
}

pub(super) fn default_threshold_2() -> u32 {
    2
}

pub(super) fn default_threshold_5() -> u32 {
    5
}

pub(super) fn default_interval_60() -> u32 {
    60
}

pub(super) fn default_interval_180() -> u32 {
    180
}

pub(super) fn deserialize_string_or_number<'de, D>(deserializer: D) -> Result<String, D::Error>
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

pub(super) fn deserialize_opt_non_empty_string<'de, D>(
    deserializer: D,
) -> Result<Option<String>, D::Error>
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

pub(super) fn deserialize_opt_u16_from_str_or_num<'de, D>(
    deserializer: D,
) -> Result<Option<u16>, D::Error>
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

pub(super) fn deserialize_string_or_string_list<'de, D>(deserializer: D) -> Result<String, D::Error>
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

pub(super) fn default_retention_24() -> u32 {
    24
}

pub(super) fn default_dns_check_interval() -> String {
    "30s".to_string()
}

pub(super) fn default_dns_rec_interval() -> String {
    "60s".to_string()
}

pub(super) fn default_dns_check_timeout() -> String {
    "5s".to_string()
}

pub(super) fn default_fakeip_v4() -> String {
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

pub(super) fn default_fakeip_exclude() -> Vec<String> {
    DEFAULT_FAKEIP_EXCLUDE_DOMAINS
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

pub const DEFAULT_FAKEIP_V6: &str = "2001:2::/48";
pub const LEGACY_FAKEIP_V6: &str = "fc00::/18";

pub(super) fn default_fakeip_v6() -> String {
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

#[cfg(any(test, target_os = "linux"))]
pub(super) fn is_non_tunnel_ifname(ifname: &str) -> bool {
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

#[cfg(any(test, target_os = "linux"))]
pub(super) fn parse_proc_if_inet6_line(line: &str) -> Option<(std::net::Ipv6Addr, u8, u8, String)> {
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

#[cfg(any(test, target_os = "linux"))]
pub(super) fn is_global_routable_v6(ip: &std::net::Ipv6Addr) -> bool {
    let segs = ip.segments();
    // 2000::/3 global unicast, excluding 2001:db8::/32 docs and 2001:20::/28 ORCHIDv2
    let is_global_unicast = (segs[0] & 0xe000) == 0x2000;
    let is_doc = segs[0] == 0x2001 && segs[1] == 0x0db8;
    let is_orchid = segs[0] == 0x2001 && (segs[1] & 0xfff0) == 0x0020;
    is_global_unicast && !is_doc && !is_orchid
}

#[cfg(any(test, target_os = "linux"))]
pub(crate) fn compute_wan6_runtime_state_from_proc(
    if_inet6: &str,
    ipv6_route: &str,
) -> RuntimeIpv6Cache {
    let mut default_v6_ifaces = std::collections::HashSet::new();
    for line in ipv6_route.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() >= 10
            && cols[0] == "00000000000000000000000000000000"
            && cols[1] == "00"
            && is_non_tunnel_ifname(cols[9])
        {
            default_v6_ifaces.insert(cols[9].to_string());
        }
    }
    let has_default_v6_route = !default_v6_ifaces.is_empty();

    let mut wan_addrs = Vec::new();
    let mut lan_addrs = Vec::new();
    let mut prefixes = Vec::new();
    for line in if_inet6.lines() {
        let Some((ip, plen, scope, ifname)) = parse_proc_if_inet6_line(line) else {
            continue;
        };
        if scope != 0 || !is_non_tunnel_ifname(&ifname) || !is_global_routable_v6(&ip) {
            continue;
        }
        let lower_if = ifname.to_ascii_lowercase();
        let is_wan_iface = default_v6_ifaces.contains(&ifname)
            || lower_if == "wan"
            || lower_if == "wan6"
            || lower_if.starts_with("wan")
            || lower_if.starts_with("br-wan")
            || lower_if.contains("-wan")
            || lower_if.contains("_wan")
            || lower_if.starts_with("pppoe-")
            || lower_if.starts_with("wwan");
        let is_lan = !is_wan_iface
            && (lower_if == "br-lan"
                || lower_if == "br0"
                || lower_if.starts_with("br-")
                || lower_if.starts_with("lan"));
        if is_lan {
            let s = ip.to_string();
            if !lan_addrs.contains(&s) {
                lan_addrs.push(s);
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
    RuntimeIpv6Cache {
        wan6_available: !wan_addrs.is_empty() || !lan_addrs.is_empty() || has_default_v6_route,
        wan_ipv6: wan_addrs,
        lan_ipv6: lan_addrs,
        wan6_prefixes: prefixes,
        updated_at: 0,
    }
}

pub fn probe_wan6_runtime_state() -> RuntimeIpv6Cache {
    #[cfg_attr(not(all(target_os = "linux", not(test))), allow(unused_mut))]
    let mut cache = RuntimeIpv6Cache {
        updated_at: unix_now_secs(),
        ..Default::default()
    };
    #[cfg(all(target_os = "linux", not(test)))]
    {
        let raw_if6 = std::fs::read_to_string("/proc/net/if_inet6").unwrap_or_default();
        let raw_rt6 = std::fs::read_to_string("/proc/net/ipv6_route").unwrap_or_default();
        cache = compute_wan6_runtime_state_from_proc(&raw_if6, &raw_rt6);
        cache.updated_at = unix_now_secs();
        persist_wan6_runtime_cache(&runtime_state_dir().join("ipv6-state.json"), &mut cache);
    }
    cache
}

/// Write the IPv6 probe result only when the observed addresses changed. The
/// watchdog calls this every 15 s; a fresh `updated_at` must not turn an
/// otherwise identical snapshot into a write.
#[cfg(any(test, all(target_os = "linux", not(test))))]
pub(super) fn persist_wan6_runtime_cache(path: &std::path::Path, cache: &mut RuntimeIpv6Cache) {
    if let Ok(raw) = std::fs::read_to_string(path)
        && let Ok(prev) = from_json_str_via_value::<RuntimeIpv6Cache>(&raw)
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
        && let Ok(parsed) = from_json_str_via_value::<RuntimeIpv6Cache>(&raw)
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

pub(super) fn default_sub_engine() -> String {
    "core".to_string()
}

pub(super) fn default_update_channel() -> String {
    "auto".to_string()
}

pub(super) fn default_comp_check_int() -> String {
    "12h".to_string()
}

pub(super) fn default_auto_upd_mode() -> String {
    "immediate".to_string()
}

pub fn normalize_component_auto_update_mode(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "schedule" | "scheduled" => "schedule".to_string(),
        _ => "immediate".to_string(),
    }
}

pub(super) fn default_auto_upd_time() -> String {
    "04:00".to_string()
}

pub(super) fn default_scheduled_restart_time() -> String {
    "04:30".to_string()
}

pub(super) fn default_latency_mode() -> String {
    "standard".to_string()
}

pub(super) fn default_engine_variant() -> String {
    "tachyon-core".to_string()
}

pub(super) fn default_qos_engine() -> String {
    "auto".to_string()
}

pub(super) fn default_off_str() -> String {
    "off".to_string()
}

pub(super) fn default_self_heal_mode() -> String {
    "safe_auto".to_string()
}

pub fn normalize_self_heal_mode(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "observe" | "off" | "diagnostic" => "observe",
        "full_auto" | "full" | "aggressive" => "full_auto",
        _ => "safe_auto",
    }
}

pub(super) fn default_auto_str() -> String {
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

pub(super) fn effective_auto_flag(flag: bool, mode: &str, fail_closed: bool) -> bool {
    match mode.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => true,
        "0" | "false" | "no" | "off" => false,
        _ => flag || fail_closed,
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

pub(super) fn default_snapshot_max() -> u32 {
    10
}

pub(super) fn default_session_ttl() -> u32 {
    86_400
}

pub(super) fn default_ai_temp() -> f32 {
    0.3
}

pub(super) fn default_ai_max_tokens() -> u32 {
    2048
}

pub(super) fn default_ai_doctor_timeout() -> u64 {
    30
}

pub(super) fn default_dns_fastest_ip_timeout_ms() -> u64 {
    200
}

pub(super) fn default_desync_addr_fail_threshold() -> u32 {
    3
}

pub(super) fn default_desync_addr_quarantine_secs() -> u64 {
    600
}

pub(super) fn default_safe_update_confirm_mins() -> u16 {
    10
}

pub(super) fn default_clash_mode() -> String {
    "rule".to_string()
}

pub(super) fn default_routing_profile_mode() -> String {
    "auto".to_string()
}

pub(super) fn default_routing_profile_priority() -> i32 {
    100
}

pub(super) fn default_kick_connections() -> String {
    "affected".to_string()
}

pub(super) fn default_trigger_mode() -> String {
    "manual".to_string()
}

pub(super) fn default_override_behavior() -> String {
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

pub(super) fn default_probe_interval_secs() -> u32 {
    30
}

pub(super) fn default_probe_timeout_ms() -> u32 {
    3000
}

pub(super) fn default_probe_threshold() -> u32 {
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

pub(super) fn default_stun_target_mode() -> String {
    "cidr".to_string()
}

pub(super) fn default_stun_ports() -> Vec<u16> {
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

pub(super) fn is_valid_mac_addr(s: &str) -> bool {
    let parts: Vec<&str> = s.split(':').collect();
    parts.len() == 6
        && parts
            .iter()
            .all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub(super) fn is_valid_ip_or_scoped_cidr(raw: &str, allow_source: bool) -> bool {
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
    from_json_str_via_value::<Vec<WebrtcStunException>>(trimmed)
        .ok()
        .map(normalize_webrtc_stun_exceptions)
}

pub fn parse_routing_profiles_json(raw: &str) -> Option<Vec<RoutingProfile>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Some(Vec::new());
    }
    from_json_str_via_value::<Vec<RoutingProfile>>(trimmed)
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
    from_json_str_via_value::<Vec<SectionModeOverride>>(trimmed)
        .ok()
        .map(normalize_section_mode_overrides)
}

pub(super) fn default_dns_spoof_rcodes() -> Vec<String> {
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

mod io;
mod migrations;
mod schema;
mod telemetry;
mod uci_parser;
mod uci_sync;

#[cfg(test)]
mod tests;

pub use io::*;
pub use migrations::*;
pub use schema::*;
pub use telemetry::*;
pub use uci_parser::*;
pub use uci_sync::*;

#[cfg(feature = "server-inbounds")]
pub(crate) use schema::port_in_range_spec;
pub(crate) use uci_parser::url_encode_component;
