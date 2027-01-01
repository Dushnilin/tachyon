//! Built-in Telegram Bot long-polling daemon, interactive dispatcher, and
//! diagnostic engine for `tachyon`.
//!
//! Public and `pub(crate)` API coordinates `menus`, `ops`, `transport`, `api`,
//! `ubus_bridge`, and `updater`.

pub(crate) mod fleet;
pub(crate) mod markers;
mod menus;
mod ops;
#[cfg(test)]
mod tests;
pub(crate) mod transport;

use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::sync::Notify;

use crate::core_mgr::CoreManager;
use crate::crypto_gen;
use crate::store::{AppState, PortableAtomicU64, RouterStoreData, unix_now_secs};
use crate::updater;

static TG_POLL_ACTIVE: AtomicBool = AtomicBool::new(false);
// 0 = follow store `d.telegram.enabled`, 1 = force stopped, 2 = force running
static TG_RUNTIME_OVERRIDE: AtomicU8 = AtomicU8::new(0);
static TG_WAKEUP_NOTIFY: Notify = Notify::const_new();
static UPDATE_NOTICE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static OUTBOX_SEQ: PortableAtomicU64 = PortableAtomicU64::new(0);
static CB_TOKEN_SEQ: PortableAtomicU64 = PortableAtomicU64::new(1);
static PROMPT_SEQ: PortableAtomicU64 = PortableAtomicU64::new(1);

fn tg_outbox_dir() -> std::path::PathBuf {
    crate::store::runtime_state_dir().join("telegram-outbox")
}

pub(crate) fn tg_heartbeat_file() -> std::path::PathBuf {
    crate::store::runtime_state_dir().join("telegram.heartbeat")
}

pub(crate) fn tg_route_alert_stamp_file() -> std::path::PathBuf {
    crate::store::runtime_state_dir().join("telegram-route-alert.stamp")
}
fn tg_notified_updates_file() -> std::path::PathBuf {
    #[cfg(all(target_os = "linux", not(test)))]
    {
        crate::platform::paths()
            .data_dir
            .join("tg_notified_updates.json")
    }
    #[cfg(not(all(target_os = "linux", not(test))))]
    {
        crate::store::runtime_state_dir().join("tg_notified_updates.json")
    }
}
pub(crate) const TG_OUTBOX_MAX_FILES: usize = 50;
pub(crate) const TG_POLL_TIMEOUT_SECS: u64 = 25;
pub(crate) const TG_ROUTE_ALERT_COOLDOWN_SECS: i64 = 21_600;
#[allow(dead_code)]
pub(crate) const MAX_CB_TOKENS: usize = 512;
pub(crate) const MAX_CHAT_STATES: usize = 32;
pub(crate) const CHAT_PROMPT_TTL_SECS: u64 = 600;
const MAX_SEEN_FINISHED_JOBS: usize = 64;

#[derive(Clone, Debug)]
pub(crate) struct BotDocument {
    pub filename: String,
    pub bytes: Vec<u8>,
    pub caption: String,
}

#[derive(Clone, Debug)]
pub(crate) struct BotReply {
    pub text: String,
    pub keyboard: Option<serde_json::Value>,
    pub document: Option<BotDocument>,
    pub prefer_new_message: bool,
}

impl BotReply {
    pub(crate) fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            keyboard: None,
            document: None,
            prefer_new_message: false,
        }
    }

    pub(crate) fn with_kb(text: impl Into<String>, kb: serde_json::Value) -> Self {
        Self {
            text: text.into(),
            keyboard: Some(kb),
            document: None,
            prefer_new_message: false,
        }
    }

    pub(crate) fn with_doc(
        text: impl Into<String>,
        kb: Option<serde_json::Value>,
        filename: impl Into<String>,
        bytes: Vec<u8>,
        caption: impl Into<String>,
    ) -> Self {
        Self {
            text: text.into(),
            keyboard: kb,
            document: Some(BotDocument {
                filename: filename.into(),
                bytes,
                caption: caption.into(),
            }),
            prefer_new_message: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PendingPromptKind {
    AddDomainToSection {
        sec_id: String,
    },
    RemoveDomainFromSection {
        sec_id: String,
    },
    AddIpToSection {
        sec_id: String,
    },
    UpdateFptnToken {
        sec_id: String,
    },
    UpdateSourceFptnToken {
        src_id: String,
    },
    AddSubscriptionOrUri,
    RouteTraceInput,
    DnsCheckInput,
    AiDoctorQuestion,
    #[cfg(feature = "fuzzer")]
    FuzzerCustomTarget,
    CreateSnapshotName,
    ImportSnapshotPayload,
    SetRouterName,
    SetQuietHours,
    SetBotFallbackSocks,
    AddAdminId,
    CreateSectionLabel,
    RenameSection {
        sec_id: String,
    },
    FleetAddName,
    FleetAddUrl {
        name: String,
    },
    FleetAddToken {
        name: String,
        url: String,
    },
}

#[derive(Default)]
struct CallbackTokenStore {
    map: HashMap<String, String>,
    rev: HashMap<String, String>,
    order: VecDeque<String>,
}

fn callback_token_store() -> &'static Mutex<CallbackTokenStore> {
    static STORE: OnceLock<Mutex<CallbackTokenStore>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(CallbackTokenStore::default()))
}

struct PromptEntry {
    kind: PendingPromptKind,
    expires_at: Instant,
    seq: u64,
}

fn chat_prompt_store() -> &'static Mutex<HashMap<i64, PromptEntry>> {
    static STORE: OnceLock<Mutex<HashMap<i64, PromptEntry>>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn purge_expired_prompts(map: &mut HashMap<i64, PromptEntry>, now: Instant) {
    map.retain(|_, v| v.expires_at > now);
}

pub(crate) fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn is_ru(d: &RouterStoreData) -> bool {
    !d.telegram.language.trim().eq_ignore_ascii_case("en")
}

pub(crate) fn tr<'a>(ru: bool, ru_s: &'a str, en_s: &'a str) -> &'a str {
    if ru { ru_s } else { en_s }
}

pub(crate) fn cb_btn(label: &str, cmd: &str) -> serde_json::Value {
    if cmd.len() <= 60 {
        return json!({
            "text": label,
            "callback_data": cmd,
        });
    }

    let mut guard = callback_token_store()
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    if let Some(existing) = guard.rev.get(cmd).cloned() {
        if let Some(pos) = guard.order.iter().position(|k| k == &existing) {
            guard.order.remove(pos);
        }
        guard.order.push_back(existing.clone());
        return json!({
            "text": label,
            "callback_data": existing,
        });
    }

    while guard.map.len() >= MAX_CB_TOKENS {
        if let Some(oldest_key) = guard.order.pop_front() {
            if let Some(old_cmd) = guard.map.remove(&oldest_key) {
                guard.rev.remove(&old_cmd);
            }
        } else {
            break;
        }
    }

    let id = CB_TOKEN_SEQ.fetch_add(1, Ordering::Relaxed);
    let key = format!("@t:{id:x}");
    guard.map.insert(key.clone(), cmd.to_string());
    guard.rev.insert(cmd.to_string(), key.clone());
    guard.order.push_back(key.clone());

    json!({
        "text": label,
        "callback_data": key,
    })
}

pub(crate) fn resolve_callback_data(raw: &str) -> String {
    if raw.starts_with("@t:") {
        let guard = callback_token_store()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(full) = guard.map.get(raw) {
            return full.clone();
        }
    }
    raw.to_string()
}

pub(crate) fn inline_kb(rows: Vec<Vec<serde_json::Value>>) -> serde_json::Value {
    let filtered: Vec<Vec<serde_json::Value>> =
        rows.into_iter().filter(|r| !r.is_empty()).collect();
    json!({
        "inline_keyboard": filtered,
    })
}

pub(crate) fn set_chat_prompt(chat_id: i64, kind: PendingPromptKind) {
    let now = Instant::now();
    let mut guard = chat_prompt_store()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    purge_expired_prompts(&mut guard, now);

    if !guard.contains_key(&chat_id)
        && guard.len() >= MAX_CHAT_STATES
        && let Some(oldest_chat) = guard
            .iter()
            .min_by_key(|(_, entry)| (entry.expires_at, entry.seq))
            .map(|(k, _)| *k)
    {
        guard.remove(&oldest_chat);
    }

    let seq = PROMPT_SEQ.fetch_add(1, Ordering::Relaxed);
    guard.insert(
        chat_id,
        PromptEntry {
            kind,
            expires_at: now + Duration::from_secs(CHAT_PROMPT_TTL_SECS),
            seq,
        },
    );
}

pub(crate) fn clear_chat_prompt(chat_id: i64) {
    let mut guard = chat_prompt_store()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    guard.remove(&chat_id);
}

pub(crate) fn take_chat_prompt(chat_id: i64) -> Option<PendingPromptKind> {
    let now = Instant::now();
    let mut guard = chat_prompt_store()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    purge_expired_prompts(&mut guard, now);
    guard.remove(&chat_id).map(|e| e.kind)
}

#[allow(dead_code)]
pub(crate) fn peek_chat_prompt(chat_id: i64) -> Option<PendingPromptKind> {
    let now = Instant::now();
    let mut guard = chat_prompt_store()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    purge_expired_prompts(&mut guard, now);
    guard.get(&chat_id).map(|e| e.kind.clone())
}

fn normalize_tg_proxy_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains("://") {
        Some(trimmed.to_string())
    } else {
        Some(format!("socks5h://{trimmed}"))
    }
}

pub(crate) fn parse_proxy_host_port(proxy_url: &str) -> Option<(String, u16)> {
    let trimmed = proxy_url.trim();
    if trimmed.is_empty()
        || trimmed
            .bytes()
            .any(|b| matches!(b, b'\r' | b'\n' | b'\0' | b' ' | b'\t'))
    {
        return None;
    }
    let without_scheme = if let Some((scheme, rest)) = trimmed.split_once("://") {
        let s = scheme.to_ascii_lowercase();
        if !matches!(
            s.as_str(),
            "socks5" | "socks5h" | "socks4" | "socks4a" | "http" | "https"
        ) {
            return None;
        }
        rest
    } else {
        trimmed
    };
    let authority = without_scheme
        .split_once('/')
        .map_or(without_scheme, |(a, _)| a);
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, hp)| hp);
    if let Some(rest) = host_port.strip_prefix('[') {
        let (host, port_s) = rest.split_once("]:")?;
        if host.trim().is_empty() {
            return None;
        }
        let port = port_s.parse::<u16>().ok().filter(|&p| p > 0)?;
        Some((host.to_string(), port))
    } else {
        let (host, port_s) = host_port.rsplit_once(':')?;
        if host.trim().is_empty() || host.contains(':') {
            return None;
        }
        let port = port_s.parse::<u16>().ok().filter(|&p| p > 0)?;
        Some((host.to_string(), port))
    }
}

pub(crate) fn validate_fallback_socks(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if parse_proxy_host_port(trimmed).is_none() {
        return Err(
            "invalid fallback_socks proxy address (expected host:port or socks5h://host:port)",
        );
    }
    Ok(trimmed.to_string())
}

pub(crate) fn effective_direct_fallback(d: &RouterStoreData) -> bool {
    d.telegram
        .bot_proxy_section
        .trim()
        .eq_ignore_ascii_case("direct")
        || d.telegram.bot_direct_fallback
}

pub(crate) fn mask_proxy_credentials(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some((scheme, rest)) = trimmed.split_once("://") {
        let (auth, path) = rest.split_once('/').map_or((rest, ""), |(a, p)| (a, p));
        if let Some((_, host_port)) = auth.rsplit_once('@') {
            if path.is_empty() {
                return format!("{scheme}://***@{host_port}");
            }
            return format!("{scheme}://***@{host_port}/{path}");
        }
        return trimmed.to_string();
    }
    if let Some((_, host_port)) = trimmed.rsplit_once('@') {
        return format!("***@{host_port}");
    }
    trimmed.to_string()
}

pub(crate) fn find_core_inbound_port_in_file(cfg_path: &std::path::Path, tag: &str) -> Option<u16> {
    let raw = std::fs::read_to_string(cfg_path).ok()?;
    let val = crate::yaml_codec::parse_json_or_yaml(&raw)?;
    val.get("inbounds")
        .or_else(|| val.get("listeners"))
        .or_else(|| {
            val.get("data_plane")
                .and_then(|dp| dp.get("inbounds").or_else(|| dp.get("listeners")))
        })
        .and_then(Value::as_array)
        .and_then(|arr| {
            arr.iter().find_map(|ib| {
                if crate::yaml_codec::extract_inbound_tag(ib) == tag {
                    crate::yaml_codec::extract_inbound_port(ib)
                } else {
                    None
                }
            })
        })
}

#[cfg(test)]
pub(crate) fn read_core_inbound_port_from(
    cfg_path: &std::path::Path,
    tag: &str,
    default_port: u16,
) -> u16 {
    find_core_inbound_port_in_file(cfg_path, tag).unwrap_or(default_port)
}

fn find_active_tg_core_config(d: &RouterStoreData) -> Option<std::path::PathBuf> {
    let configured = d.settings.core_config_path.trim();
    if !configured.is_empty() {
        let cfg_path = std::path::Path::new(configured);
        if crate::store::is_yaml_store_path(cfg_path) && cfg_path.is_file() {
            return Some(cfg_path.to_path_buf());
        }
    }
    let data_yaml = crate::platform::paths().data_dir.join("tachyon.yaml");
    if data_yaml.is_file() {
        return Some(data_yaml);
    }
    if !configured.is_empty() {
        let cfg_path = std::path::Path::new(configured);
        if cfg_path.is_file() {
            return Some(cfg_path.to_path_buf());
        }
    }
    None
}

pub(crate) fn resolve_tg_proxy_url(d: &RouterStoreData, core_running: bool) -> Option<String> {
    let sec_id = d.telegram.bot_proxy_section.trim();
    let fallback_socks = normalize_tg_proxy_url(&d.telegram.fallback_socks);
    if sec_id.eq_ignore_ascii_case("direct") {
        return None;
    }
    if sec_id.eq_ignore_ascii_case("fallback_socks") {
        return fallback_socks;
    }
    if !sec_id.is_empty()
        && let Some(sec) = d
            .sections
            .iter()
            .find(|s| s.enabled && (s.id == sec_id || s.label.eq_ignore_ascii_case(sec_id)))
    {
        if sec.mixed_proxy_enabled && sec.mixed_proxy_port > 0 && !sec.mixed_proxy_auth_enabled {
            return Some(format!("http://127.0.0.1:{}", sec.mixed_proxy_port));
        }
        if core_running {
            let port = find_active_tg_core_config(d)
                .and_then(|p| {
                    find_core_inbound_port_in_file(&p, "tg-bot-in")
                        .or_else(|| find_core_inbound_port_in_file(&p, "service-mixed-in"))
                })
                .unwrap_or(4535);
            return Some(format!("http://127.0.0.1:{port}"));
        }
        return fallback_socks;
    }
    if core_running {
        let port = find_active_tg_core_config(d)
            .and_then(|p| find_core_inbound_port_in_file(&p, "service-mixed-in"))
            .unwrap_or(4534);
        Some(format!("http://127.0.0.1:{port}"))
    } else {
        fallback_socks
    }
}

pub(crate) fn parse_hhmm(raw: &str) -> Option<u16> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if !trimmed.contains(':') {
        if trimmed.len() <= 2 && trimmed.bytes().all(|b| b.is_ascii_digit()) {
            let h = trimmed.parse::<u16>().ok()?;
            if h < 24 {
                return Some(h * 60);
            }
        }
        return None;
    }
    let (h_s, m_s) = trimmed.split_once(':')?;
    let h_trim = h_s.trim();
    let m_trim = m_s.trim();
    if h_trim.is_empty()
        || m_trim.is_empty()
        || !h_trim.bytes().all(|b| b.is_ascii_digit())
        || !m_trim.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let h = h_trim.parse::<u16>().ok()?;
    let m = m_trim.parse::<u16>().ok()?;
    if h >= 24 || m >= 60 {
        return None;
    }
    Some(h * 60 + m)
}

pub(crate) fn is_in_quiet_hours_at(now_secs: i64, start: &str, end: &str) -> bool {
    let (Some(start_m), Some(end_m)) = (parse_hhmm(start), parse_hhmm(end)) else {
        return false;
    };
    if start_m == end_m {
        return false;
    }
    let now_m = (now_secs.rem_euclid(86400) / 60) as u16;
    if start_m < end_m {
        now_m >= start_m && now_m < end_m
    } else {
        now_m >= start_m || now_m < end_m
    }
}

fn parse_posix_fixed_tz_offset_secs(tz: &str) -> Option<i64> {
    let t = tz.trim();
    if t.is_empty() {
        return None;
    }
    let after_name = if let Some(rest) = t.strip_prefix('<') {
        rest.split_once('>')?.1
    } else {
        t.trim_start_matches(|c: char| c.is_ascii_alphabetic())
    };
    if after_name.is_empty() {
        return None;
    }
    // POSIX TZ format appends optional DST suffix after the fixed offset (e.g. `EST5EDT`).
    // If alphabetical DST characters remain, fall back to cached OS `date +%z` resolution.
    let mut sign = 1i64;
    let digits_part = if let Some(r) = after_name.strip_prefix('-') {
        sign = -1;
        r
    } else if let Some(r) = after_name.strip_prefix('+') {
        r
    } else {
        after_name
    };
    if digits_part.is_empty() || !digits_part.bytes().all(|b| b.is_ascii_digit() || b == b':') {
        return None;
    }
    let mut parts = digits_part.split(':');
    let h: i64 = parts.next()?.parse().ok()?;
    let m: i64 = match parts.next() {
        Some(v) => v.parse().ok()?,
        None => 0,
    };
    let s: i64 = match parts.next() {
        Some(v) => v.parse().ok()?,
        None => 0,
    };
    if parts.next().is_some()
        || !(0..=24).contains(&h)
        || !(0..=59).contains(&m)
        || !(0..=59).contains(&s)
    {
        return None;
    }
    // POSIX TZ sign is inverted relative to UTC (`MSK-3` means UTC+3).
    Some(-sign * (h * 3600 + m * 60 + s))
}

fn parse_utc_numeric_offset_secs(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if s.len() < 5 {
        return None;
    }
    let sign = match s.as_bytes()[0] {
        b'+' => 1i64,
        b'-' => -1i64,
        _ => return None,
    };
    let h: i64 = s.get(1..3)?.parse().ok()?;
    let m: i64 = s.get(3..5)?.parse().ok()?;
    if !(0..=23).contains(&h) || !(0..=59).contains(&m) {
        return None;
    }
    Some(sign * (h * 3600 + m * 60))
}

fn local_secs_for_quiet_check() -> i64 {
    static CACHED_TZ_OFFSET: std::sync::OnceLock<std::sync::Mutex<Option<(i64, i64)>>> =
        std::sync::OnceLock::new();
    let now_unix = unix_now_secs();
    if let Ok(tz_env) = std::env::var("TZ")
        && let Some(off) = parse_posix_fixed_tz_offset_secs(&tz_env)
    {
        return now_unix.saturating_add(off);
    }
    if let Ok(etc_tz) = std::fs::read_to_string("/etc/TZ")
        && let Some(off) = parse_posix_fixed_tz_offset_secs(&etc_tz)
    {
        return now_unix.saturating_add(off);
    }
    let slot = CACHED_TZ_OFFSET.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(guard) = slot.lock()
        && let Some((cached_at, off)) = *guard
        && now_unix >= cached_at
        && now_unix.saturating_sub(cached_at) < 3600
    {
        return now_unix.saturating_add(off);
    }
    if let Ok(out) = std::process::Command::new("date").arg("+%z").output()
        && out.status.success()
        && let Some(off) = parse_utc_numeric_offset_secs(&String::from_utf8_lossy(&out.stdout))
    {
        if let Ok(mut guard) = slot.lock() {
            *guard = Some((now_unix, off));
        }
        return now_unix.saturating_add(off);
    }
    now_unix
}

pub(crate) fn is_quiet_hours_now(tg: &crate::store::TgBotConfig) -> bool {
    tg.quiet_hours_enabled
        && is_in_quiet_hours_at(
            local_secs_for_quiet_check(),
            &tg.quiet_hours_start,
            &tg.quiet_hours_end,
        )
}

pub(crate) fn is_critical_notification(kind: &str, text: &str) -> bool {
    match kind {
        "crash" | "dns_leak" | "honeypot" => true,
        "wan" => text.contains("потеря связи") || text.contains("uplink unreachable"),
        _ => false,
    }
}

pub(crate) fn should_suppress_for_quiet_hours_at(
    now_local_secs: i64,
    tg: &crate::store::TgBotConfig,
    is_critical: bool,
) -> bool {
    let bypass = is_critical && tg.quiet_hours_critical_bypass;
    !bypass
        && tg.quiet_hours_enabled
        && is_in_quiet_hours_at(now_local_secs, &tg.quiet_hours_start, &tg.quiet_hours_end)
}

pub(crate) fn is_critical_outbox_message(raw: &str, dedup_key: Option<&str>) -> bool {
    if let Some(key) = dedup_key
        && (key == "route_alert" || key.starts_with("upd_"))
    {
        return false;
    }
    let lower = raw.to_ascii_lowercase();
    raw.contains("<b>Сбой ядра:")
        || raw.contains("<b>Core Crash:")
        || raw.contains("tachyon-core</code> остановлен")
        || raw.contains("process stopped")
        || raw.contains("утечки DNS")
        || raw.contains("DNS leak")
        || raw.contains("возможна утечка DNS")
        || raw.contains("прямой маршрутизации IPv6")
        || lower.contains("ipv6 direct routing leak")
        || raw.contains("<b>Honeypot:")
        || raw.contains("<b>WAN:</b> потеря связи")
        || raw.contains("<b>WAN:</b> uplink unreachable")
}

pub(crate) fn build_message_header(d: &RouterStoreData) -> String {
    let name = d.telegram.router_name.trim();
    if name.is_empty() {
        String::new()
    } else {
        format!("<b>[{}]</b>\n", escape_html(name))
    }
}

pub fn set_runtime_override(active: Option<bool>) {
    let val = match active {
        None => 0,
        Some(false) => 1,
        Some(true) => 2,
    };
    TG_RUNTIME_OVERRIDE.store(val, Ordering::Release);
}

pub fn notify_bot_wakeup() {
    TG_WAKEUP_NOTIFY.notify_one();
}

pub(crate) fn is_bot_effectively_running_parts(
    enabled: bool,
    token_present: bool,
    admins_present: bool,
) -> bool {
    let enabled = match TG_RUNTIME_OVERRIDE.load(Ordering::Acquire) {
        1 => false,
        2 => true,
        _ => enabled,
    };
    enabled && token_present && admins_present
}

pub fn is_bot_effectively_running(d: &RouterStoreData) -> bool {
    is_bot_effectively_running_parts(
        d.telegram.enabled,
        !d.telegram.bot_token.trim().is_empty(),
        !d.telegram.admin_ids.is_empty(),
    )
}

pub(crate) fn read_live_bot_pid() -> Option<u32> {
    let raw = std::fs::read_to_string(tg_heartbeat_file()).ok()?;
    let val = serde_json::from_str::<serde_json::Value>(&raw).ok()?;
    let ts = val.get("ts").and_then(serde_json::Value::as_i64)?;
    let now = unix_now_secs();
    if now < ts || now.saturating_sub(ts) > 90 {
        return None;
    }
    if let Some(pid) = val
        .get("pid")
        .and_then(serde_json::Value::as_u64)
        .and_then(|p| u32::try_from(p).ok())
        .filter(|&p| p > 0)
    {
        #[cfg(target_os = "linux")]
        if !std::path::Path::new(&format!("/proc/{pid}")).exists() {
            return None;
        }
        return Some(pid);
    }
    let daemon_pid_raw =
        std::fs::read_to_string(crate::store::runtime_state_dir().join("daemon.pid")).ok()?;
    let pid = daemon_pid_raw
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|&p| p > 0)?;
    #[cfg(target_os = "linux")]
    if !std::path::Path::new(&format!("/proc/{pid}")).exists() {
        return None;
    }
    Some(pid)
}

pub async fn probe_bot_status(token: &str) -> (bool, String, String) {
    transport::probe_bot_status_via(token, None).await
}

pub async fn diagnose_bot_connection(state: &Arc<AppState>, core: &Arc<CoreManager>) -> Value {
    let (
        enabled,
        eff_running,
        token,
        admins,
        bot_proxy_section,
        direct_fallback,
        ru,
        header,
        marker_style,
        d_snap,
    ) = {
        let d = state.data.read().await;
        (
            d.telegram.enabled,
            is_bot_effectively_running(&d),
            d.telegram.bot_token.trim().to_string(),
            d.telegram.admin_ids.clone(),
            d.telegram.bot_proxy_section.trim().to_string(),
            effective_direct_fallback(&d),
            is_ru(&d),
            build_message_header(&d),
            d.telegram.marker_style.clone(),
            d.clone(),
        )
    };
    markers::set_marker_style(&marker_style);
    let core_running = state.live.read().await.core_running
        || core.has_spawned_child().await
        || crate::sys_info::find_running_process_by_name("tachyon-core").is_some();
    let proxy_url_live = resolve_tg_proxy_url(&d_snap, core_running);
    let proxy_url_when_core_up = resolve_tg_proxy_url(&d_snap, true);

    let token_ok = !token.is_empty();
    let admins_ok = !admins.is_empty();
    let configured = token_ok && admins_ok;
    let is_direct_mode = bot_proxy_section.eq_ignore_ascii_case("direct");

    let (target_host, target_port) = proxy_url_when_core_up
        .as_deref()
        .and_then(parse_proxy_host_port)
        .unwrap_or_else(|| ("127.0.0.1".to_string(), 4534));

    let proxy_desc = proxy_url_live
        .as_deref()
        .map(mask_proxy_credentials)
        .unwrap_or_else(|| {
            if is_direct_mode {
                "direct".to_string()
            } else {
                "none".to_string()
            }
        });

    let port_fut = async {
        if is_direct_mode {
            (
                true,
                "Direct WAN route configured (no local proxy port needed)".to_string(),
            )
        } else {
            match tokio::time::timeout(
                Duration::from_millis(500),
                TcpStream::connect((target_host.as_str(), target_port)),
            )
            .await
            {
                Ok(Ok(_)) => {
                    let msg = if target_host == "127.0.0.1" {
                        format!("Proxy port {target_port} is listening")
                    } else {
                        format!("Proxy {target_host}:{target_port} is reachable")
                    };
                    (true, msg)
                }
                _ => {
                    let msg = if target_host == "127.0.0.1" {
                        format!("Local proxy port {target_port} is not listening")
                    } else {
                        format!("Proxy {target_host}:{target_port} is unreachable")
                    };
                    (false, msg)
                }
            }
        }
    };

    let dns_fut = async {
        if let Ok(Ok(mut addrs)) = tokio::time::timeout(
            Duration::from_secs(3),
            tokio::net::lookup_host("api.telegram.org:443"),
        )
        .await
        {
            addrs.next().is_some()
        } else {
            false
        }
    };

    let direct_fut = async {
        if token_ok {
            probe_bot_status(&token).await
        } else {
            (false, String::new(), "Bot token is missing".to_string())
        }
    };

    let proxy_fut = async {
        if !token_ok || is_direct_mode || proxy_url_live.is_none() {
            (false, String::new(), String::new())
        } else {
            transport::probe_bot_status_via(&token, proxy_url_live.as_deref()).await
        }
    };

    let ((port_ok, port_msg), dns_ok, (direct_ok, direct_uname, _), (proxy_ok, proxy_uname, _)) =
        tokio::join!(port_fut, dns_fut, direct_fut, proxy_fut);

    let bot_username = if !proxy_uname.is_empty() {
        proxy_uname
    } else {
        direct_uname
    };

    let (test_msg_ok, test_msg_text) = if !admins_ok {
        (
            false,
            "No admin_ids set — cannot send test message".to_string(),
        )
    } else if !token_ok || !(proxy_ok || (direct_fallback && direct_ok)) {
        (
            false,
            "Failed to send test message — check admin_ids and bot permissions".to_string(),
        )
    } else {
        let send_proxy = if proxy_ok || !direct_fallback {
            proxy_url_live.as_deref()
        } else {
            None
        };
        let ping_body = tr(
            ru,
            "[OK] Диагностика Telegram-бота: связь подтверждена.",
            "[OK] Telegram bot diagnostic check passed.",
        );
        let ping_msg = format!("{header}{ping_body}");
        let mut sent = 0usize;
        for &cid in &admins {
            if transport::send_tg_message(
                &token,
                cid,
                &ping_msg,
                None,
                false,
                send_proxy,
                direct_fallback,
            )
            .await
            .is_ok()
            {
                sent += 1;
            }
        }
        if sent > 0 {
            (true, "Test message sent to chat".to_string())
        } else {
            (
                false,
                "Failed to send test message — check admin_ids and bot permissions".to_string(),
            )
        }
    };

    let proxy_check = if is_direct_mode {
        json!({
            "name": "proxy_api",
            "ok": true,
            "message": "Direct WAN route configured (no local proxy port needed)",
        })
    } else {
        json!({
            "name": "proxy_api",
            "ok": proxy_ok,
            "message": if proxy_ok {
                "Proxy route to Telegram API works"
            } else {
                "Proxy route to Telegram API failed — check proxy outbound config"
            },
        })
    };

    let checks = vec![
        json!({
            "name": "token",
            "ok": token_ok,
            "message": if token_ok { "Bot token is configured" } else { "Bot token is missing" },
        }),
        json!({
            "name": "admin_ids",
            "ok": admins_ok,
            "count": admins.len(),
            "message": if admins_ok { "Admin Chat IDs configured" } else { "No admin_ids configured" },
        }),
        json!({
            "name": "core",
            "ok": core_running,
            "message": if core_running {
                "Tachyon Core is running"
            } else {
                "Tachyon Core is NOT running — bot cannot route through proxy"
            },
        }),
        json!({
            "name": "proxy_port",
            "ok": port_ok,
            "message": port_msg,
        }),
        json!({
            "name": "dns",
            "ok": dns_ok,
            "message": if dns_ok {
                "DNS resolves api.telegram.org"
            } else {
                "DNS cannot resolve api.telegram.org — check DNS settings"
            },
        }),
        json!({
            "name": "direct_api",
            "ok": direct_ok,
            "message": if direct_ok {
                "Direct IPv4 to Telegram API works"
            } else if token_ok {
                "Cannot reach Telegram API directly (IPv4 blocked by ISP?)"
            } else {
                "Direct API connection failed"
            },
        }),
        proxy_check,
        json!({
            "name": "test_message",
            "ok": test_msg_ok,
            "message": test_msg_text,
        }),
    ];

    let overall_ok =
        token_ok && admins_ok && (proxy_ok || (direct_fallback && direct_ok)) && test_msg_ok;

    json!({
        "ok": overall_ok,
        "success": overall_ok,
        "enabled": enabled,
        "running": eff_running,
        "configured": configured,
        "bot_username": bot_username,
        "proxy_url": proxy_desc,
        "status": if eff_running { "running" } else { "stopped" },
        "checks": checks,
    })
}

pub(crate) fn parse_outbox_sort_key(name: &str) -> (u64, u64, &str) {
    let stem = name
        .strip_suffix(".txt")
        .or_else(|| name.strip_suffix(".json"))
        .unwrap_or(name);
    if let Some((ts_str, seq_str)) = stem.split_once('_')
        && let (Ok(ts), Ok(seq)) = (ts_str.parse::<u64>(), seq_str.parse::<u64>())
    {
        return (ts, seq, name);
    }
    (0, 0, name)
}

pub(crate) fn bot_id_from_token(token: &str) -> String {
    token
        .trim()
        .split(':')
        .next()
        .unwrap_or("")
        .trim()
        .to_string()
}

fn default_outbox_parse_mode() -> String {
    "HTML".to_string()
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub(crate) struct OutboxJsonNotice {
    pub bot_id: String,
    pub chat_id: i64,
    pub text: String,
    #[serde(default = "default_outbox_parse_mode")]
    pub parse_mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dedup_key: Option<String>,
    pub created_at: i64,
    #[serde(default)]
    pub critical: bool,
}

fn set_private_dir_mode(dir: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    let _ = dir;
}

fn list_outbox_entries(dir: &std::path::Path) -> Vec<(String, std::path::PathBuf)> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries: Vec<(String, std::path::PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let name = path.file_name()?.to_str()?.to_string();
            if (name.ends_with(".txt") || name.ends_with(".json")) && path.is_file() {
                Some((name, path))
            } else {
                None
            }
        })
        .collect();
    entries.sort_by(|a, b| parse_outbox_sort_key(&a.0).cmp(&parse_outbox_sort_key(&b.0)));
    entries
}

pub fn enforce_outbox_limit(dir: &std::path::Path, max_files: usize) {
    let entries = list_outbox_entries(dir);
    if entries.len() <= max_files {
        return;
    }
    let excess = entries.len() - max_files;
    for (_, old_path) in entries.into_iter().take(excess) {
        let _ = std::fs::remove_file(old_path);
    }
}

pub(crate) fn submit_outbox_notice_in(
    dir: &std::path::Path,
    token: &str,
    chat_id: i64,
    text: &str,
    dedup_key: Option<&str>,
) -> anyhow::Result<std::path::PathBuf> {
    if text.trim().is_empty() {
        anyhow::bail!("Empty outbox notice");
    }
    let bot_id = bot_id_from_token(token);
    if bot_id.is_empty() || chat_id == 0 {
        anyhow::bail!("Invalid Telegram bot ID or chat ID for outbox");
    }
    std::fs::create_dir_all(dir)?;
    set_private_dir_mode(dir);

    let dedup = dedup_key
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let now = unix_now_secs();
    let payload = OutboxJsonNotice {
        bot_id: bot_id.clone(),
        chat_id,
        text: text.to_string(),
        parse_mode: "HTML".to_string(),
        dedup_key: dedup.clone(),
        created_at: now,
        critical: is_critical_outbox_message(text, dedup.as_deref()),
    };
    let serialized = serde_json::to_vec(&payload)?;

    let entries = list_outbox_entries(dir);
    if let Some(ref dk) = dedup {
        for (name, existing_path) in &entries {
            if !name.ends_with(".json") {
                continue;
            }
            if let Ok(raw) = std::fs::read(existing_path)
                && let Ok(existing) =
                    crate::store::from_json_slice_via_value::<OutboxJsonNotice>(&raw)
                && existing.bot_id == bot_id
                && existing.chat_id == chat_id
                && existing.dedup_key.as_deref() == Some(dk.as_str())
            {
                std::fs::write(existing_path, serialized)?;
                return Ok(existing_path.clone());
            }
        }
    }

    if entries.len() >= TG_OUTBOX_MAX_FILES {
        anyhow::bail!("Telegram outbox full ({} items)", entries.len());
    }

    let seq = OUTBOX_SEQ.fetch_add(1, Ordering::Relaxed);
    let path = dir.join(format!("{now}_{seq}.json"));
    std::fs::write(&path, serialized)?;
    Ok(path)
}

pub(crate) fn write_heartbeat_to(path: &std::path::Path, now_secs: i64) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
        set_private_dir_mode(parent);
    }
    let body = serde_json::json!({
        "ts": now_secs,
        "pid": std::process::id(),
        "version": crate::store::TACHYON_VERSION,
    })
    .to_string();
    let _ = std::fs::write(path, body);
}

pub(crate) async fn sleep_with_heartbeat_to(mut remaining_secs: u64, hb_path: &std::path::Path) {
    if remaining_secs == 0 {
        return;
    }
    while remaining_secs > 0 {
        write_heartbeat_to(hb_path, unix_now_secs());
        let chunk = remaining_secs.min(15);
        tokio::select! {
            _ = TG_WAKEUP_NOTIFY.notified() => {
                return;
            }
            _ = tokio::time::sleep(Duration::from_secs(chunk)) => {}
        }
        remaining_secs -= chunk;
    }
    write_heartbeat_to(hb_path, unix_now_secs());
}

async fn sleep_with_heartbeat(secs: u64) {
    let hb = tg_heartbeat_file();
    sleep_with_heartbeat_to(secs, &hb).await;
}

pub(crate) fn route_alert_recent(
    stamp_path: &std::path::Path,
    now_secs: i64,
    cooldown_secs: i64,
) -> bool {
    let Ok(raw) = std::fs::read_to_string(stamp_path) else {
        return false;
    };
    let Ok(last_ts) = raw.trim().parse::<i64>() else {
        return false;
    };
    now_secs >= last_ts && (now_secs - last_ts) < cooldown_secs.max(0)
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct RouteAlertParams<'a> {
    pub token: &'a str,
    pub admins: &'a [i64],
    pub header: &'a str,
    pub ru: bool,
    pub failures: u32,
    pub direct_fallback: bool,
    pub quiet_enabled: bool,
    pub quiet_start: &'a str,
    pub quiet_end: &'a str,
    pub now_utc_secs: i64,
    pub local_now_secs: i64,
    pub outbox_dir: &'a std::path::Path,
    pub stamp_path: &'a std::path::Path,
    pub cooldown_secs: i64,
}

pub(crate) fn format_route_alert_body(
    header: &str,
    ru: bool,
    failures: u32,
    direct_fallback: bool,
) -> String {
    if ru {
        format!(
            "{}<b>Предупреждение маршрута Telegram-бота</b>\n\
             Не удалось подключиться к Telegram API за {} попыток подряд ({}).\n\
             Проверьте секцию прокси для бота или доступность сети.",
            header,
            failures,
            if direct_fallback {
                "резервный прямой маршрут активен"
            } else {
                "прямой резервный маршрут отключён"
            }
        )
    } else {
        format!(
            "{}<b>Telegram bot route warning</b>\n\
             Failed to reach Telegram API after {} consecutive poll attempts ({}).\n\
             Check the bot proxy section or upstream network reachability.",
            header,
            failures,
            if direct_fallback {
                "direct fallback enabled"
            } else {
                "direct fallback disabled"
            }
        )
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn maybe_alert_route_failure_at(params: &RouteAlertParams<'_>) -> bool {
    if params.token.trim().is_empty() || params.admins.is_empty() {
        return false;
    }
    if params.quiet_enabled
        && is_in_quiet_hours_at(params.local_now_secs, params.quiet_start, params.quiet_end)
    {
        return false;
    }
    if route_alert_recent(params.stamp_path, params.now_utc_secs, params.cooldown_secs) {
        return true;
    }

    let body = format_route_alert_body(
        params.header,
        params.ru,
        params.failures,
        params.direct_fallback,
    );

    let mut any_queued = false;
    for &admin_id in params.admins {
        if submit_outbox_notice_in(
            params.outbox_dir,
            params.token,
            admin_id,
            &body,
            Some("route_alert"),
        )
        .is_ok()
        {
            any_queued = true;
        }
    }
    if any_queued {
        if let Some(parent) = params.stamp_path.parent() {
            let _ = std::fs::create_dir_all(parent);
            set_private_dir_mode(parent);
        }
        let _ = std::fs::write(params.stamp_path, params.now_utc_secs.to_string());
    }
    any_queued
}

pub(crate) fn format_update_available_notice_text(
    comp: &str,
    current: &str,
    latest: &str,
    ru: bool,
) -> String {
    let display_comp = crate::updater::public_component_name(comp);
    if ru {
        format!(
            "Доступно обновление <b>{}</b>: <code>{}</code> -> <code>{}</code>",
            escape_html(display_comp),
            escape_html(current),
            escape_html(latest)
        )
    } else {
        format!(
            "Update available for <b>{}</b>: <code>{}</code> -> <code>{}</code>",
            escape_html(display_comp),
            escape_html(current),
            escape_html(latest)
        )
    }
}

pub(crate) fn submit_update_available_notice_in(
    outbox_dir: &std::path::Path,
    state_path: &std::path::Path,
    d: &crate::store::RouterStoreData,
    comp: &str,
    current: &str,
    latest: &str,
) -> bool {
    let token = d.telegram.bot_token.trim();
    let latest_clean = latest.trim();
    if !d.telegram.enabled
        || !d.telegram.notify_update_available
        || token.is_empty()
        || d.telegram.admin_ids.is_empty()
        || latest_clean.is_empty()
        || latest_clean == current.trim()
        || is_quiet_hours_now(&d.telegram)
    {
        return false;
    }

    let lock = UPDATE_NOTICE_LOCK.get_or_init(|| Mutex::new(()));
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());

    let canon = crate::updater::canonical_component(comp);
    let mut notified: std::collections::BTreeMap<String, String> =
        std::fs::read_to_string(state_path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
    if notified.get(canon).map(String::as_str) == Some(latest_clean) {
        return false;
    }

    let text = format_update_available_notice_text(comp, current, latest_clean, is_ru(d));
    let dedup = format!("upd_{canon}_{latest_clean}");
    let mut queued = false;
    for cid in crate::store::dedup_admin_ids(d.telegram.admin_ids.iter().copied()) {
        if submit_outbox_notice_in(outbox_dir, token, cid, &text, Some(&dedup)).is_ok() {
            queued = true;
        }
    }
    if queued {
        notified.insert(canon.to_string(), latest_clean.to_string());
        if let Ok(serialized) = serde_json::to_vec(&notified) {
            if let Some(parent) = state_path.parent() {
                let _ = std::fs::create_dir_all(parent);
                set_private_dir_mode(parent);
            }
            let tmp = state_path.with_extension(format!("json.tmp.{}", std::process::id()));
            if std::fs::write(&tmp, &serialized).is_err()
                || std::fs::rename(&tmp, state_path).is_err()
            {
                let _ = std::fs::remove_file(&tmp);
                let _ = std::fs::write(state_path, &serialized);
            }
        }
    }
    queued
}

pub(crate) fn submit_update_available_notice(
    d: &crate::store::RouterStoreData,
    comp: &str,
    current: &str,
    latest: &str,
) {
    if submit_update_available_notice_in(
        &tg_outbox_dir(),
        &tg_notified_updates_file(),
        d,
        comp,
        current,
        latest,
    ) {
        notify_bot_wakeup();
    }
}

pub(crate) fn should_emit_notification_at(
    d: &crate::store::RouterStoreData,
    kind: &str,
    text: &str,
    local_now_secs: i64,
) -> bool {
    if !d.telegram.enabled || text.trim().is_empty() {
        return false;
    }
    let enabled = match kind {
        "crash" => d.telegram.notify_crash,
        "restart" => d.telegram.notify_restart,
        "server_switch" => d.telegram.notify_server_switch,
        "failover" => d.telegram.notify_failover,
        "wan" => d.telegram.notify_wan,
        "dns_leak" => d.telegram.notify_dns_leak,
        "subscription" => d.telegram.notify_subscription,
        "parental" => d.telegram.notify_parental,
        "cert" => d.telegram.notify_cert,
        "honeypot" => d.telegram.notify_honeypot,
        "smart_detect" => d.telegram.notify_smart_detect,
        "auto_update" => d.telegram.notify_auto_update,
        _ => false,
    };
    if !enabled {
        return false;
    }
    !should_suppress_for_quiet_hours_at(
        local_now_secs,
        &d.telegram,
        is_critical_notification(kind, text),
    )
}

pub fn notify_if_enabled(d: &crate::store::RouterStoreData, kind: &str, text: &str) {
    notify_if_enabled_with_wake(d, kind, text, true);
}

fn notify_if_enabled_with_wake(
    d: &crate::store::RouterStoreData,
    kind: &str,
    text: &str,
    wake_loop: bool,
) {
    if !d.telegram.enabled || text.trim().is_empty() {
        return;
    }
    let local_secs = if d.telegram.quiet_hours_enabled && !is_critical_notification(kind, text) {
        local_secs_for_quiet_check()
    } else {
        0
    };
    if should_emit_notification_at(d, kind, text, local_secs) {
        queue_or_send_notification_with_wake(text, wake_loop);
    }
}

pub(crate) fn queue_plain_outbox_notice_in(outbox_dir: &std::path::Path, text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    let _ = std::fs::create_dir_all(outbox_dir);
    if let Ok(entries) = std::fs::read_dir(outbox_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("txt") {
                continue;
            }
            if let Ok(existing) = std::fs::read_to_string(&path)
                && existing.trim() == trimmed
            {
                return false;
            }
        }
    }
    let now = unix_now_secs();
    let seq = OUTBOX_SEQ.fetch_add(1, Ordering::Relaxed);
    let path = outbox_dir.join(format!("{now}_{seq}.txt"));
    if std::fs::write(path, text).is_err() {
        return false;
    }
    enforce_outbox_limit(outbox_dir, TG_OUTBOX_MAX_FILES);
    true
}

fn queue_or_send_notification_with_wake(text: impl Into<String>, wake_loop: bool) {
    let msg = text.into();
    let outbox = tg_outbox_dir();
    if queue_plain_outbox_notice_in(&outbox, &msg) && wake_loop {
        notify_bot_wakeup();
    }
}

fn format_outbox_html(raw: &str, header: &str) -> String {
    let trimmed = raw.trim();
    let looks_html = trimmed.contains("<b>")
        || trimmed.contains("<code>")
        || trimmed.contains("<pre>")
        || trimmed.contains("<i>");
    let body = if looks_html {
        trimmed.to_string()
    } else {
        escape_html(trimmed)
    };
    if header.is_empty() || body.starts_with(header) || body.starts_with("<b>[") {
        body
    } else {
        format!("{header}{body}")
    }
}

#[derive(Default)]
pub(crate) struct OutboxRetryState {
    entries: HashMap<std::path::PathBuf, (u8, i64)>,
}

impl OutboxRetryState {
    pub(crate) fn is_backoff_active(&self, path: &std::path::Path, now: i64) -> bool {
        self.entries
            .get(path)
            .is_some_and(|&(_, last_fail)| now.saturating_sub(last_fail) < 60)
    }

    pub(crate) fn record_failure_should_drop(
        &mut self,
        path: &std::path::Path,
        err: &anyhow::Error,
        now: i64,
    ) -> bool {
        if transport::is_ambiguous_delivery_error(err) {
            self.entries.remove(path);
            return true;
        }
        if self.entries.len() >= 128 {
            self.entries.clear();
        }
        let entry = self.entries.entry(path.to_path_buf()).or_insert((0, 0));
        entry.0 = entry.0.saturating_add(1);
        entry.1 = now;
        if entry.0 >= 3 {
            self.entries.remove(path);
            return true;
        }
        false
    }

    pub(crate) fn record_success(&mut self, path: &std::path::Path) {
        self.entries.remove(path);
    }
}

fn should_suppress_outbox_message(
    quiet_now: bool,
    critical: bool,
    quiet_hours_critical_bypass: bool,
) -> bool {
    quiet_now && (!critical || !quiet_hours_critical_bypass)
}

struct OutboxDrainCtx<'a> {
    token: &'a str,
    admins: &'a [i64],
    header: &'a str,
    quiet_now: bool,
    quiet_hours_critical_bypass: bool,
    proxy_url: Option<&'a str>,
    direct_fallback: bool,
}

async fn drain_telegram_outbox(ctx: &OutboxDrainCtx<'_>, retry_state: &mut OutboxRetryState) {
    let current_bot_id = bot_id_from_token(ctx.token);
    let outbox = tg_outbox_dir();
    let entries = list_outbox_entries(&outbox);
    let now = unix_now_secs();

    for (name, path) in entries {
        if retry_state.is_backoff_active(&path, now) {
            continue;
        }
        let Ok(raw_text) = std::fs::read_to_string(&path) else {
            let _ = std::fs::remove_file(&path);
            retry_state.record_success(&path);
            continue;
        };
        if raw_text.trim().is_empty() {
            let _ = std::fs::remove_file(&path);
            retry_state.record_success(&path);
            continue;
        }
        if name.ends_with(".json") {
            let Ok(notice) = crate::store::from_json_str_via_value::<OutboxJsonNotice>(&raw_text)
            else {
                let _ = std::fs::remove_file(&path);
                retry_state.record_success(&path);
                continue;
            };
            if notice.chat_id == 0
                || (!current_bot_id.is_empty()
                    && notice.bot_id != current_bot_id
                    && now.saturating_sub(notice.created_at) > 3600)
            {
                let _ = std::fs::remove_file(&path);
                retry_state.record_success(&path);
                continue;
            }
            if current_bot_id.is_empty() || notice.bot_id != current_bot_id {
                continue;
            }
            let critical = notice.critical
                || is_critical_outbox_message(&notice.text, notice.dedup_key.as_deref());
            if should_suppress_outbox_message(
                ctx.quiet_now,
                critical,
                ctx.quiet_hours_critical_bypass,
            ) {
                let _ = std::fs::remove_file(&path);
                retry_state.record_success(&path);
                continue;
            }
            match transport::send_tg_message(
                ctx.token,
                notice.chat_id,
                &notice.text,
                None,
                false,
                ctx.proxy_url,
                ctx.direct_fallback,
            )
            .await
            {
                Ok(()) => {
                    let _ = std::fs::remove_file(&path);
                    retry_state.record_success(&path);
                    tokio::time::sleep(Duration::from_millis(60)).await;
                }
                Err(e) => {
                    let is_api_rejected = e
                        .downcast_ref::<transport::TelegramSendError>()
                        .is_some_and(|te| {
                            te.kind == transport::TelegramTransportErrKind::ApiRejected
                        });
                    if retry_state.record_failure_should_drop(&path, &e, now) {
                        let _ = std::fs::remove_file(&path);
                    } else if is_api_rejected {
                        continue;
                    } else {
                        break;
                    }
                }
            }
            continue;
        }
        let critical = is_critical_outbox_message(&raw_text, None);
        if should_suppress_outbox_message(ctx.quiet_now, critical, ctx.quiet_hours_critical_bypass)
        {
            let _ = std::fs::remove_file(&path);
            retry_state.record_success(&path);
            continue;
        }
        let html = format_outbox_html(&raw_text, ctx.header);
        let mut any_ok = false;
        let mut last_err: Option<anyhow::Error> = None;
        for chat_id in crate::store::dedup_admin_ids(ctx.admins.iter().copied()) {
            match transport::send_tg_message(
                ctx.token,
                chat_id,
                &html,
                None,
                false,
                ctx.proxy_url,
                ctx.direct_fallback,
            )
            .await
            {
                Ok(()) => any_ok = true,
                Err(e) => last_err = Some(e),
            }
        }
        if any_ok {
            let _ = std::fs::remove_file(&path);
            retry_state.record_success(&path);
            tokio::time::sleep(Duration::from_millis(60)).await;
        } else if let Some(err) = last_err {
            let is_api_rejected = err
                .downcast_ref::<transport::TelegramSendError>()
                .is_some_and(|te| te.kind == transport::TelegramTransportErrKind::ApiRejected);
            if retry_state.record_failure_should_drop(&path, &err, now) {
                let _ = std::fs::remove_file(&path);
            } else if !is_api_rejected {
                break;
            }
        } else {
            break;
        }
    }
}

pub async fn send_test_notification(state: &Arc<AppState>) -> anyhow::Result<usize> {
    let (token, admins, proxy_opt, direct_fallback, header, ru, marker_style) = {
        let d = state.data.read().await;
        let core_running = state.live.read().await.core_running;
        (
            d.telegram.bot_token.trim().to_string(),
            d.telegram.admin_ids.clone(),
            resolve_tg_proxy_url(&d, core_running),
            effective_direct_fallback(&d),
            build_message_header(&d),
            is_ru(&d),
            d.telegram.marker_style.clone(),
        )
    };
    markers::set_marker_style(&marker_style);
    if token.is_empty() || admins.is_empty() {
        anyhow::bail!(
            "{}",
            tr(
                ru,
                "Укажите Bot Token и хотя бы один Admin ID в настройках Telegram",
                "Set Bot Token and at least one Admin ID in Telegram settings",
            )
        );
    }

    let body = tr(
        ru,
        "<b>Tachyon Router: Тестовое уведомление</b>\nСвязь с роутером установлена.",
        "<b>Tachyon Router: Test Notification</b>\nConnection to router is working.",
    );
    let text = format!("{header}{body}");
    let mut sent = 0usize;
    let mut last_err: Option<anyhow::Error> = None;
    for chat_id in admins {
        match transport::send_tg_message(
            &token,
            chat_id,
            &text,
            None,
            false,
            proxy_opt.as_deref(),
            direct_fallback,
        )
        .await
        {
            Ok(()) => sent += 1,
            Err(e) => last_err = Some(e),
        }
    }
    if sent == 0
        && let Some(err) = last_err
    {
        return Err(err);
    }
    Ok(sent)
}

fn split_cmd_arg(raw: &str) -> (&str, &str) {
    let trimmed = raw.trim();
    if let Some(pos) = trimmed.find(char::is_whitespace) {
        (&trimmed[..pos], trimmed[pos..].trim())
    } else {
        (trimmed, "")
    }
}

fn strip_bot_mention(cmd: &str) -> &str {
    if cmd.starts_with('/') {
        cmd.split('@').next().unwrap_or(cmd)
    } else {
        cmd
    }
}

fn looks_like_transfer_payload(text: &str) -> bool {
    let trimmed = text.trim();
    trimmed.len() >= 14
        && trimmed
            .get(..14)
            .is_some_and(|p| p.eq_ignore_ascii_case("tachyon://rs2/"))
}

fn looks_like_proxy_uri(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.starts_with('{') && crate::config_gen::decode_fptn_token_json(trimmed).is_some() {
        return true;
    }
    let Some(first_line) = trimmed.lines().map(str::trim).find(|l| !l.is_empty()) else {
        return false;
    };
    let lower = first_line.to_ascii_lowercase();
    const PREFIXES: [&str; 16] = [
        "vless://",
        "vmess://",
        "trojan://",
        "ss://",
        "hy2://",
        "hysteria2://",
        "tuic://",
        "mierus://",
        "mieru://",
        "wg://",
        "awg://",
        "fptn:",
        "fptn//",
        "fptnb:",
        "fptnb//",
        "https://",
    ];
    PREFIXES.iter().any(|p| lower.starts_with(p))
}

fn dispatch_command_or_callback<'a>(
    cmd: &'a str,
    arg: &'a str,
    chat_id: i64,
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> Pin<Box<dyn Future<Output = BotReply> + Send + 'a>> {
    Box::pin(async move {
        if let Some(reply) = Box::pin(menus::try_handle_menu(cmd, arg, chat_id, state, core)).await
        {
            return reply;
        }
        if let Some(reply) = Box::pin(ops::try_handle_ops(cmd, arg, chat_id, state, core)).await {
            return reply;
        }
        let ru = {
            let d = state.data.read().await;
            is_ru(&d)
        };
        let msg = tr(
            ru,
            "Неизвестная команда. Нажмите /start для открытия главного меню.",
            "Unknown command. Send /start to open the main menu.",
        );
        let kb = inline_kb(vec![vec![cb_btn(
            tr(ru, "Главное меню", "Main Menu"),
            "/start",
        )]]);
        BotReply::with_kb(msg, kb)
    })
}

#[inline(never)]
fn dispatch_menu_prompt_boxed<'a>(
    kind: PendingPromptKind,
    text: &'a str,
    chat_id: i64,
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> Pin<Box<dyn Future<Output = Option<BotReply>> + Send + 'a>> {
    Box::pin(menus::handle_menu_prompt(kind, text, chat_id, state, core))
}

#[inline(never)]
fn dispatch_ops_prompt_boxed<'a>(
    kind: PendingPromptKind,
    text: &'a str,
    chat_id: i64,
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> Pin<Box<dyn Future<Output = Option<BotReply>> + Send + 'a>> {
    Box::pin(ops::handle_ops_prompt(kind, text, chat_id, state, core))
}

#[inline(never)]
fn dispatch_try_ops_boxed<'a>(
    cmd: &'a str,
    text: &'a str,
    chat_id: i64,
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> Pin<Box<dyn Future<Output = Option<BotReply>> + Send + 'a>> {
    Box::pin(ops::try_handle_ops(cmd, text, chat_id, state, core))
}

#[inline(never)]
fn dispatch_try_menu_boxed<'a>(
    cmd: &'a str,
    text: &'a str,
    chat_id: i64,
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> Pin<Box<dyn Future<Output = Option<BotReply>> + Send + 'a>> {
    Box::pin(menus::try_handle_menu(cmd, text, chat_id, state, core))
}

fn dispatch_text_message<'a>(
    chat_id: i64,
    raw_text: &'a str,
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> Pin<Box<dyn Future<Output = BotReply> + Send + 'a>> {
    Box::pin(async move {
        let text = raw_text.trim();
        if text.is_empty() {
            return dispatch_command_or_callback("/start", "", chat_id, state, core).await;
        }

        let (first_tok, rest_arg) = split_cmd_arg(text);
        let cmd_clean = strip_bot_mention(first_tok);
        let cmd_lower = if cmd_clean.starts_with('/') {
            cmd_clean.to_ascii_lowercase()
        } else {
            cmd_clean.to_string()
        };

        if cmd_lower == "/cancel" {
            clear_chat_prompt(chat_id);
            return dispatch_command_or_callback("/start", "", chat_id, state, core).await;
        }
        if matches!(cmd_lower.as_str(), "/start" | "/menu" | "/help") {
            clear_chat_prompt(chat_id);
            return dispatch_command_or_callback(&cmd_lower, rest_arg, chat_id, state, core).await;
        }
        if first_tok.starts_with('/') && first_tok.len() > 1 && !first_tok[1..].contains('/') {
            clear_chat_prompt(chat_id);
            return dispatch_command_or_callback(&cmd_lower, rest_arg, chat_id, state, core).await;
        }

        if let Some(prompt_kind) = take_chat_prompt(chat_id) {
            if let Some(reply) =
                dispatch_menu_prompt_boxed(prompt_kind.clone(), text, chat_id, state, core).await
            {
                return reply;
            }
            if let Some(reply) =
                dispatch_ops_prompt_boxed(prompt_kind, text, chat_id, state, core).await
            {
                return reply;
            }
        }

        if !text.starts_with('/') {
            if looks_like_transfer_payload(text)
                && let Some(reply) =
                    dispatch_try_ops_boxed("quick_import", text, chat_id, state, core).await
            {
                return reply;
            }
            if looks_like_proxy_uri(text)
                && let Some(reply) =
                    dispatch_try_menu_boxed("quick_add_uri", text, chat_id, state, core).await
            {
                return reply;
            }
        }

        dispatch_command_or_callback(&cmd_lower, rest_arg, chat_id, state, core).await
    })
}

fn dispatch_callback_query<'a>(
    chat_id: i64,
    raw_data: &'a str,
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> Pin<Box<dyn Future<Output = BotReply> + Send + 'a>> {
    Box::pin(async move {
        clear_chat_prompt(chat_id);
        let resolved = resolve_callback_data(raw_data);
        let trimmed = resolved.trim();
        if raw_data.trim().starts_with("@t:") && trimmed == raw_data.trim() {
            let ru = {
                let d = state.data.read().await;
                is_ru(&d)
            };
            return BotReply::with_kb(
                tr(
                    ru,
                    "[!] Кнопка устарела. Обновите меню и повторите действие.",
                    "[!] This button has expired. Please refresh the menu and try again.",
                ),
                inline_kb(vec![vec![cb_btn(
                    tr(ru, "Главное меню", "Main Menu"),
                    "/start",
                )]]),
            );
        }
        if trimmed.is_empty() {
            return dispatch_command_or_callback("/start", "", chat_id, state, core).await;
        }

        if trimmed.starts_with("srv:select:")
            || trimmed.starts_with("rule:toggle:")
            || trimmed.starts_with("fix:apply:")
        {
            return dispatch_command_or_callback(trimmed, "", chat_id, state, core).await;
        }

        let (first_tok, rest_arg) = split_cmd_arg(trimmed);
        let cmd_clean = strip_bot_mention(first_tok);
        let cmd_norm = if cmd_clean.starts_with('/') {
            cmd_clean.to_ascii_lowercase()
        } else {
            cmd_clean.to_string()
        };

        dispatch_command_or_callback(&cmd_norm, rest_arg, chat_id, state, core).await
    })
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) async fn handle_incoming_text(
    chat_id: i64,
    text: &str,
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> Option<BotReply> {
    let authorized = {
        let d = state.data.read().await;
        d.telegram.admin_ids.contains(&chat_id)
    };
    if !authorized {
        return None;
    }
    Some(dispatch_text_message(chat_id, text, state, core).await)
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) async fn handle_incoming_callback(
    chat_id: i64,
    raw_data: &str,
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> Option<BotReply> {
    let authorized = {
        let d = state.data.read().await;
        d.telegram.admin_ids.contains(&chat_id)
    };
    if !authorized {
        return None;
    }
    Some(dispatch_callback_query(chat_id, raw_data, state, core).await)
}

fn prepend_header_if_missing(text: &str, header: &str) -> String {
    if header.is_empty() || text.is_empty() || text.starts_with(header) || text.starts_with("<b>[")
    {
        text.to_string()
    } else {
        format!("{header}{text}")
    }
}

async fn deliver_bot_reply(
    token: &str,
    chat_id: i64,
    edit_message_id: Option<i64>,
    reply: BotReply,
    header: &str,
    proxy_url: Option<&str>,
    direct_fallback: bool,
) {
    let final_text = prepend_header_if_missing(&reply.text, header);
    let kb_ref = reply.keyboard.as_ref();

    if let Some(doc) = reply.document {
        let caption_src = if doc.caption.trim().is_empty() {
            &final_text
        } else {
            &doc.caption
        };
        let caption = prepend_header_if_missing(caption_src, header);
        let text_differs = !final_text.trim().is_empty()
            && !doc.caption.trim().is_empty()
            && final_text.trim() != caption.trim();

        if text_differs {
            if let Some(mid) = edit_message_id.filter(|_| !reply.prefer_new_message) {
                let _ = transport::edit_tg_message(
                    token,
                    chat_id,
                    mid,
                    &final_text,
                    None,
                    proxy_url,
                    direct_fallback,
                )
                .await;
            } else {
                let _ = transport::send_tg_message(
                    token,
                    chat_id,
                    &final_text,
                    None,
                    false,
                    proxy_url,
                    direct_fallback,
                )
                .await;
            }
        }

        let tg_doc = transport::TgDocument {
            filename: &doc.filename,
            bytes: &doc.bytes,
            caption: &caption,
            keyboard: kb_ref,
            disable_notification: false,
        };
        if let Err(err) =
            transport::send_tg_document(token, chat_id, &tg_doc, proxy_url, direct_fallback).await
        {
            let fallback = format!(
                "{final_text}\n\n[!] Upload error: {}",
                escape_html(&err.to_string())
            );
            let _ = transport::send_tg_message(
                token,
                chat_id,
                &fallback,
                kb_ref,
                false,
                proxy_url,
                direct_fallback,
            )
            .await;
        }
        return;
    }

    if let Some(mid) = edit_message_id.filter(|_| !reply.prefer_new_message) {
        let _ = transport::edit_tg_message(
            token,
            chat_id,
            mid,
            &final_text,
            kb_ref,
            proxy_url,
            direct_fallback,
        )
        .await;
    } else {
        let _ = transport::send_tg_message(
            token,
            chat_id,
            &final_text,
            kb_ref,
            false,
            proxy_url,
            direct_fallback,
        )
        .await;
    }
}

async fn sleep_or_wakeup(secs: u64) {
    if secs == 0 {
        return;
    }
    tokio::select! {
        _ = TG_WAKEUP_NOTIFY.notified() => {}
        _ = tokio::time::sleep(Duration::from_secs(secs)) => {}
    }
}

struct JobNotifyCtx<'a> {
    token: &'a str,
    admins: &'a [i64],
    header: &'a str,
    ru: bool,
    quiet_now: bool,
    notify_auto_update: bool,
    proxy_url: Option<&'a str>,
    direct_fallback: bool,
}

async fn check_and_notify_finished_jobs(
    prev_active_jobs: &mut HashSet<String>,
    seen_finished_jobs: &mut VecDeque<String>,
    ctx: &JobNotifyCtx<'_>,
) {
    let current_active: HashSet<String> = updater::active_component_job_ids().into_iter().collect();
    for finished_id in prev_active_jobs.difference(&current_active) {
        if seen_finished_jobs.iter().any(|s| s == finished_id) {
            continue;
        }
        let st = updater::read_job_status(finished_id);
        if st.get("running").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        if seen_finished_jobs.len() >= MAX_SEEN_FINISHED_JOBS {
            seen_finished_jobs.pop_front();
        }
        seen_finished_jobs.push_back(finished_id.clone());

        let action = st.get("action").and_then(Value::as_str).unwrap_or("");
        if action == "check" || action == "check_update" {
            continue;
        }
        if !ctx.notify_auto_update || ctx.quiet_now {
            continue;
        }

        let comp = st
            .get("component")
            .and_then(Value::as_str)
            .unwrap_or("component");
        let disp = updater::component_display_name(comp);
        let ok = st.get("success").and_then(Value::as_bool).unwrap_or(false);
        if ok
            && matches!(comp, "tachyon" | "sing_box" | "tachyon-core")
            && (action.starts_with("install") || action == "reinstall")
        {
            continue;
        }
        let raw_msg = st.get("message").and_then(Value::as_str).unwrap_or(if ok {
            "Completed"
        } else {
            "Failed"
        });
        let safe_msg = escape_html(&crypto_gen::redact_string(raw_msg));
        let tag = if ok { "[OK]" } else { "[!]" };
        let title = if ctx.ru {
            format!(
                "{tag} Задача обновления <b>{}</b> ({})",
                escape_html(disp),
                escape_html(action)
            )
        } else {
            format!(
                "{tag} Update job <b>{}</b> ({})",
                escape_html(disp),
                escape_html(action)
            )
        };
        let text = format!("{}{title}\n{safe_msg}", ctx.header);
        for &cid in ctx.admins {
            let _ = transport::send_tg_message(
                ctx.token,
                cid,
                &text,
                None,
                ctx.quiet_now,
                ctx.proxy_url,
                ctx.direct_fallback,
            )
            .await;
        }
    }
    *prev_active_jobs = current_active;
}

const SEEN_EVENT_KEY_CAP: usize = crate::store::MAX_EVENTS_RING * 4;
const SEEN_HONEYPOT_KEY_CAP: usize = 512;
const RECENT_NOTICE_DEDUP_SECS: i64 = 300;
const STORE_SWITCH_CLASH_SUPPRESS_SECS: i64 = 45;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct SubObservedState {
    pub(crate) updated_unix: i64,
    pub(crate) last_error: String,
    pub(crate) nodes_fingerprint: String,
}

fn fnv1a_update(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    h
}

pub(crate) fn subscription_nodes_fingerprint(src: &crate::store::OutboundSource) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for node in &src.cached_nodes {
        h = fnv1a_update(h, node.tag.as_bytes());
        h = fnv1a_update(h, b"|");
        h = fnv1a_update(h, node.server.as_bytes());
        h = fnv1a_update(h, b"|");
        h = fnv1a_update(h, &node.server_port.to_le_bytes());
        h = fnv1a_update(h, b"\n");
    }
    format!("{}:{h:016x}", src.cached_nodes.len())
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SwitchAlertThrottle {
    pub(crate) last_sent_at: i64,
    pub(crate) consecutive_count: u32,
    pub(crate) suppressed_count: u32,
}

#[derive(Default)]
pub(crate) struct BotEventObserver {
    initialized: bool,
    seen_event_keys: VecDeque<String>,
    seen_honeypot_keys: VecDeque<String>,
    last_seen_event_seq: u64,
    last_core_pid: Option<u32>,
    last_core_running: bool,
    last_wan_healthy: bool,
    last_dns_healthy: bool,
    dns_grace_until_unix: i64,
    dns_unhealthy_streak: u8,
    section_active_nodes: HashMap<String, String>,
    clash_active_nodes: HashMap<String, String>,
    sub_state: HashMap<String, SubObservedState>,
    #[cfg(feature = "parental")]
    parental_blocked: HashMap<String, bool>,
    smart_detect_domain_count: usize,
    smart_detect_domains: HashSet<String>,
    last_clash_poll_unix: i64,
    #[cfg(feature = "server-inbounds")]
    last_cert_check_unix: i64,
    #[cfg(feature = "server-inbounds")]
    warned_cert_paths: HashSet<String>,
    pub(crate) alert_cooldown_secs: i64,
    pub(crate) last_crash_alerts: HashMap<String, i64>,
    pub(crate) last_restart_alerts: HashMap<String, i64>,
    pub(crate) last_switch_alerts: HashMap<String, SwitchAlertThrottle>,
    pub(crate) notified_switch_events: HashMap<String, (String, u64)>,
    pub(crate) notified_switch_transitions: HashMap<(String, String, String), i64>,
    store_switched_at: HashMap<String, i64>,
    recent_notices: HashMap<String, i64>,
}

impl BotEventObserver {
    fn effective_cooldown(&self) -> i64 {
        if self.alert_cooldown_secs > 0 {
            self.alert_cooldown_secs
        } else {
            300
        }
    }

    fn should_emit_rate_limited(
        map: &mut HashMap<String, i64>,
        key: &str,
        now: i64,
        cooldown_secs: i64,
    ) -> bool {
        map.retain(|_, ts| now.saturating_sub(*ts) < cooldown_secs);
        if let Some(&last_ts) = map.get(key)
            && now.saturating_sub(last_ts) < cooldown_secs
        {
            return false;
        }
        if map.len() >= 64 {
            map.clear();
        }
        map.insert(key.to_string(), now);
        true
    }

    pub(crate) fn should_emit_crash_alert(&mut self, key: &str, now: i64) -> bool {
        let cd = self.effective_cooldown();
        Self::should_emit_rate_limited(&mut self.last_crash_alerts, key, now, cd)
    }

    pub(crate) fn should_emit_restart_alert(&mut self, key: &str, now: i64) -> bool {
        let cd = self.effective_cooldown();
        Self::should_emit_rate_limited(&mut self.last_restart_alerts, key, now, cd)
    }

    pub(crate) fn should_emit_deduped_notice(&mut self, kind: &str, text: &str, now: i64) -> bool {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return false;
        }
        let key = format!("{kind}\0{trimmed}");
        Self::should_emit_rate_limited(
            &mut self.recent_notices,
            &key,
            now,
            RECENT_NOTICE_DEDUP_SECS,
        )
    }
}

fn emit_observed_notice(
    obs: &mut BotEventObserver,
    d: &RouterStoreData,
    kind: &str,
    text: &str,
    now: i64,
) {
    if obs.should_emit_deduped_notice(kind, text, now) {
        notify_if_enabled_with_wake(d, kind, text, false);
    }
}

#[cfg(test)]
pub(crate) fn collect_section_store_switch_notifications(
    obs: &mut BotEventObserver,
    d: &RouterStoreData,
    ru: bool,
) -> (HashSet<String>, Vec<(&'static str, String)>) {
    collect_section_store_switch_notifications_at(obs, d, ru, unix_now_secs())
}

pub(crate) fn collect_section_store_switch_notifications_at(
    obs: &mut BotEventObserver,
    d: &RouterStoreData,
    ru: bool,
    now: i64,
) -> (HashSet<String>, Vec<(&'static str, String)>) {
    let mut switched_sections = HashSet::new();
    let mut notices = Vec::new();
    let tag_map = crate::ubus_bridge::build_telemetry_tag_display_map(d);
    for sec in &d.sections {
        if !sec.active_selected_tag.is_empty()
            && obs
                .section_active_nodes
                .get(&sec.id)
                .is_some_and(|prev| prev != &sec.active_selected_tag)
        {
            let sec_label = if !sec.label.trim().is_empty() {
                sec.label.trim()
            } else {
                sec.id.as_str()
            };
            let node_label = crate::ubus_bridge::resolve_telemetry_tag_display_name(
                &sec.active_selected_tag,
                &tag_map,
                d,
            );
            let txt = if ru {
                format!(
                    "<b>Смена узла:</b> секция <b>{}</b> -> <code>{}</code>",
                    escape_html(sec_label),
                    escape_html(&node_label)
                )
            } else {
                format!(
                    "<b>Server Switch:</b> section <b>{}</b> -> <code>{}</code>",
                    escape_html(sec_label),
                    escape_html(&node_label)
                )
            };
            switched_sections.insert(sec.id.clone());
            obs.store_switched_at.insert(sec.id.clone(), now);
            let sel_key = format!("{}::sel-{}", sec.id, sec.id);
            obs.clash_active_nodes
                .insert(sel_key, sec.active_selected_tag.clone());
            notices.push(("server_switch", txt));
        }
        if !sec.active_selected_tag.is_empty() {
            obs.section_active_nodes
                .insert(sec.id.clone(), sec.active_selected_tag.clone());
        }
    }
    (switched_sections, notices)
}

fn is_per_flow_balancer_group(d: &RouterStoreData, sec_id: &str, group_tag: &str) -> bool {
    let prefix = format!("bal-{sec_id}-");
    let Some(bal_id) = group_tag.strip_prefix(&prefix) else {
        return false;
    };
    let Some(bal) = d.balancers.iter().find(|b| b.id == bal_id) else {
        return false;
    };
    matches!(
        bal.mode.trim().to_ascii_lowercase().as_str(),
        "sticky"
            | "round_robin"
            | "random"
            | "least_load"
            | "least_connections"
            | "weighted"
            | "hedged"
            | "throughput"
            | "quota"
    )
}

#[cfg(test)]
pub(crate) fn collect_clash_node_switch_notifications(
    obs: &mut BotEventObserver,
    d: &RouterStoreData,
    px_map: &serde_json::Map<String, Value>,
    store_switched_sections: &HashSet<String>,
    ru: bool,
) -> Vec<(&'static str, String)> {
    collect_clash_node_switch_notifications_at(
        obs,
        d,
        px_map,
        store_switched_sections,
        ru,
        unix_now_secs(),
    )
}

pub(crate) fn collect_clash_node_switch_notifications_at(
    obs: &mut BotEventObserver,
    d: &RouterStoreData,
    px_map: &serde_json::Map<String, Value>,
    store_switched_sections: &HashSet<String>,
    ru: bool,
    now: i64,
) -> Vec<(&'static str, String)> {
    let mut notices = Vec::new();
    let mut seen_switches_in_pass: HashSet<(String, String, String)> = HashSet::new();
    let tag_map = crate::ubus_bridge::build_telemetry_tag_display_map(d);
    for sec in &d.sections {
        let sel_tag = format!("sel-{}", sec.id);
        let active_pair: Option<(String, String)> = if let Some(sel_now) = px_map
            .get(&sel_tag)
            .and_then(|g| g.get("now"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            if let Some(bal_now) = px_map
                .get(sel_now)
                .and_then(|g| g.get("now"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                Some((sel_now.to_string(), bal_now.to_string()))
            } else {
                Some((sel_tag, sel_now.to_string()))
            }
        } else {
            let mut candidates: Vec<String> = sec
                .balancer_refs
                .iter()
                .map(|b| format!("bal-{}-{b}", sec.id))
                .collect();
            let prefix = format!("bal-{}-", sec.id);
            for k in px_map.keys() {
                if k.starts_with(&prefix) && !candidates.contains(k) {
                    candidates.push(k.clone());
                }
            }
            candidates.push(format!("{}-out", sec.id));
            candidates.into_iter().find_map(|gtag| {
                px_map
                    .get(&gtag)
                    .and_then(|g| g.get("now"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(|now_tag| (gtag, now_tag.to_string()))
            })
        };

        let Some((active_group, resolved_node)) = active_pair else {
            continue;
        };
        let track_key = format!("{}::{}", sec.id, active_group);
        let prev_opt = obs.clash_active_nodes.get(&track_key).cloned();
        let sec_prefix = format!("{}::", sec.id);
        obs.clash_active_nodes
            .retain(|k, _| !k.starts_with(&sec_prefix) || k == &track_key);

        if is_per_flow_balancer_group(d, &sec.id, &active_group) {
            obs.clash_active_nodes.insert(track_key, resolved_node);
            continue;
        }
        let store_recently_switched = store_switched_sections.contains(&sec.id)
            || obs
                .store_switched_at
                .get(&sec.id)
                .is_some_and(|&ts| now.saturating_sub(ts) < STORE_SWITCH_CLASH_SUPPRESS_SECS);
        let switch_cd = obs.effective_cooldown();
        if let Some(prev) = prev_opt
            && prev != resolved_node
            && !store_recently_switched
            && d.telegram.notify_server_switch
        {
            let shared_group = active_group
                .strip_prefix(&format!("bal-{}-", sec.id))
                .map(|bal_id| format!("bal:{bal_id}"))
                .unwrap_or_else(|| active_group.clone());
            let switch_gen = px_map
                .get(&active_group)
                .and_then(|g| g.get("switch_generation"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty());
            let switch_seq = px_map
                .get(&active_group)
                .and_then(|g| g.get("switch_sequence"))
                .and_then(Value::as_u64);
            let switch_token = match (switch_gen, switch_seq) {
                (Some(gen_s), Some(seq)) if seq > 0 => Some((gen_s.to_string(), seq)),
                _ => None,
            };
            let same_switch_seq = switch_token
                .as_ref()
                .is_some_and(|tok| obs.notified_switch_events.get(&shared_group) == Some(tok));
            let transition_window = switch_cd.max(RECENT_NOTICE_DEDUP_SECS);
            obs.notified_switch_transitions
                .retain(|_, ts| now.saturating_sub(*ts) < transition_window);
            let transition_key = (shared_group.clone(), prev.clone(), resolved_node.clone());
            let recently_sent_transition = obs
                .notified_switch_transitions
                .get(&transition_key)
                .is_some_and(|&ts| now.saturating_sub(ts) < transition_window);
            let already_notified_shared =
                !seen_switches_in_pass.insert((shared_group.clone(), prev, resolved_node.clone()))
                    || same_switch_seq
                    || recently_sent_transition;
            const SWITCH_FLAP_RESET_SECS: i64 = 1_800;
            const SWITCH_MAX_BACKOFF_SECS: i64 = 3_600;
            let (suppress, suppressed_count, next_consecutive) = if already_notified_shared {
                obs.last_switch_alerts.insert(
                    track_key.clone(),
                    SwitchAlertThrottle {
                        last_sent_at: now,
                        consecutive_count: 0,
                        suppressed_count: 0,
                    },
                );
                (true, 0, 0)
            } else if let Some(entry) = obs.last_switch_alerts.get_mut(&track_key) {
                let elapsed = now.saturating_sub(entry.last_sent_at);
                if elapsed >= SWITCH_FLAP_RESET_SECS {
                    (false, entry.suppressed_count, 0)
                } else {
                    let mult = 1i64 << entry.consecutive_count.min(3);
                    let eff_cd = switch_cd.saturating_mul(mult).min(SWITCH_MAX_BACKOFF_SECS);
                    if elapsed < eff_cd {
                        entry.suppressed_count = entry.suppressed_count.saturating_add(1);
                        (true, 0, entry.consecutive_count)
                    } else {
                        let next_c = entry.consecutive_count.saturating_add(1).min(3);
                        (false, entry.suppressed_count, next_c)
                    }
                }
            } else {
                (false, 0, 0)
            };
            if !suppress {
                if let Some(tok) = switch_token {
                    if obs.notified_switch_events.len() >= 128 {
                        obs.notified_switch_events.clear();
                    }
                    obs.notified_switch_events.insert(shared_group, tok);
                }
                if obs.notified_switch_transitions.len() >= 128 {
                    obs.notified_switch_transitions.clear();
                }
                obs.notified_switch_transitions.insert(transition_key, now);
                obs.last_switch_alerts.insert(
                    track_key.clone(),
                    SwitchAlertThrottle {
                        last_sent_at: now,
                        consecutive_count: next_consecutive,
                        suppressed_count: 0,
                    },
                );
                let sec_label = if !sec.label.trim().is_empty() {
                    sec.label.trim()
                } else {
                    sec.id.as_str()
                };
                let group_label = crate::ubus_bridge::resolve_telemetry_tag_display_name(
                    &active_group,
                    &tag_map,
                    d,
                );
                let node_label = crate::ubus_bridge::resolve_telemetry_tag_display_name(
                    &resolved_node,
                    &tag_map,
                    d,
                );
                let group_suffix =
                    if group_label.is_empty() || group_label.eq_ignore_ascii_case(sec_label) {
                        String::new()
                    } else {
                        format!(" ({})", escape_html(&group_label))
                    };
                let probe_suffix = px_map
                    .get(&active_group)
                    .and_then(|g| g.get("last_switch"))
                    .and_then(|ls| ls.get("probe"))
                    .and_then(|p| p.get("category").and_then(Value::as_str))
                    .map(|cat| {
                        let label = switch_probe_category_label(cat, ru);
                        let code = px_map
                            .get(&active_group)
                            .and_then(|g| g.pointer("/last_switch/probe/http_status"))
                            .and_then(Value::as_u64);
                        match code {
                            Some(st) if st > 0 => format!(" [{label} · HTTP {st}]"),
                            _ => format!(" [{label}]"),
                        }
                    })
                    .unwrap_or_default();
                let window_suffix = if suppressed_count > 0 {
                    if ru {
                        format!(" (подавлено переключений: +{suppressed_count})")
                    } else {
                        format!(" (+{suppressed_count} suppressed switches)")
                    }
                } else {
                    String::new()
                };
                let txt = if ru {
                    format!(
                        "<b>Переключение узла:</b> <b>{}</b>{} -> <code>{}</code>{}{}",
                        escape_html(sec_label),
                        group_suffix,
                        escape_html(&node_label),
                        probe_suffix,
                        window_suffix
                    )
                } else {
                    format!(
                        "<b>Node Switch:</b> <b>{}</b>{} -> <code>{}</code>{}{}",
                        escape_html(sec_label),
                        group_suffix,
                        escape_html(&node_label),
                        probe_suffix,
                        window_suffix
                    )
                };
                notices.push(("server_switch", txt));
            }
        }
        obs.clash_active_nodes.insert(track_key, resolved_node);
    }
    notices
}

fn switch_probe_category_label(cat: &str, ru: bool) -> String {
    match cat {
        "timeout" => {
            if ru {
                "таймаут проверки".to_string()
            } else {
                "probe timeout".to_string()
            }
        }
        "connect_refused" => {
            if ru {
                "отказ соединения".to_string()
            } else {
                "connection refused".to_string()
            }
        }
        "dns_error" => {
            if ru {
                "ошибка DNS".to_string()
            } else {
                "DNS error".to_string()
            }
        }
        "dial_error" => {
            if ru {
                "ошибка подключения".to_string()
            } else {
                "dial error".to_string()
            }
        }
        "tls_error" => {
            if ru {
                "ошибка TLS".to_string()
            } else {
                "TLS error".to_string()
            }
        }
        "http_error" => {
            if ru {
                "ошибка HTTP-ответа".to_string()
            } else {
                "HTTP error".to_string()
            }
        }
        "no_result" => {
            if ru {
                "нет данных пробы".to_string()
            } else {
                "no probe data".to_string()
            }
        }
        "stability_cost_exceeded" => {
            if ru {
                "превышен порог стабильности".to_string()
            } else {
                "stability threshold exceeded".to_string()
            }
        }
        "quarantined" => {
            if ru {
                "узел в карантине".to_string()
            } else {
                "member quarantined".to_string()
            }
        }
        _ => escape_html(cat),
    }
}

fn push_bounded_key(q: &mut VecDeque<String>, key: String, max: usize) -> bool {
    if q.iter().any(|k| k == &key) {
        return false;
    }
    if q.len() >= max {
        q.pop_front();
    }
    q.push_back(key);
    true
}

#[cfg(feature = "server-inbounds")]
async fn check_cert_expiring_soon(path: &str) -> bool {
    if cfg!(windows) || path.trim().is_empty() || !std::path::Path::new(path).exists() {
        return false;
    }
    let out = tokio::process::Command::new("openssl")
        .args(["x509", "-noout", "-checkend", "1209600", "-in", path])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .await;
    matches!(out, Ok(st) if !st.success())
}

pub(crate) fn classify_event_notification(
    obs: &mut BotEventObserver,
    subsystem: &str,
    message: &str,
    now: i64,
    ru: bool,
) -> Option<(&'static str, String)> {
    let sub_low = subsystem.to_ascii_lowercase();
    let msg_low = message.to_lowercase();
    let watchdog_maintenance = sub_low == "watchdog"
        && (msg_low.contains("l1_memory_trim")
            || msg_low.contains("l1_dns_flush")
            || msg_low.contains("l1_iptables_reconcile")
            || msg_low.contains("flushed dns")
            || msg_low.contains("reconcile")
            || msg_low.contains("memory trim")
            || msg_low.contains("dns cache")
            || msg_low.contains("сжатие памяти")
            || msg_low.contains("кэш dns"));
    let looks_like_crash = sub_low != "blackbox"
        && (msg_low.contains("stopped unexpectedly")
            || msg_low.contains("crash")
            || (sub_low == "watchdog"
                && (msg_low.contains("failed")
                    || msg_low.contains("dead")
                    || msg_low.contains("not running")
                    || msg_low.contains("killed")
                    || msg_low.contains("oom")
                    || msg_low.contains("panic")
                    || msg_low.contains("упал")
                    || msg_low.contains("сбой")
                    || msg_low.contains("не отвечает")
                    || msg_low.contains("аварий"))));
    let watchdog_restart = sub_low == "watchdog"
        && !looks_like_crash
        && (msg_low.contains("l2_config_drift_reload")
            || msg_low.contains("core restarted")
            || msg_low.contains("restarting")
            || msg_low.contains("lkg")
            || msg_low.contains("rollback")
            || msg_low.contains("перезапущ")
            || msg_low.contains("откат"));
    if watchdog_maintenance {
        None
    } else if looks_like_crash {
        let dedup_key = msg_low.trim().to_string();
        if !obs.should_emit_crash_alert(&dedup_key, now) {
            return None;
        }
        let txt = if ru {
            format!("<b>Сбой ядра:</b> {}", escape_html(message))
        } else {
            format!("<b>Core Crash:</b> {}", escape_html(message))
        };
        Some(("crash", txt))
    } else if watchdog_restart {
        let key = if msg_low.contains("l2_config_drift_reload") {
            "watchdog:l2_config_drift_reload"
        } else {
            "watchdog:restart"
        };
        if !obs.should_emit_restart_alert(key, now) {
            return None;
        }
        let txt = if ru {
            format!("<b>Перезапуск ядра:</b> {}", escape_html(message))
        } else {
            format!("<b>Core Restart:</b> {}", escape_html(message))
        };
        Some(("restart", txt))
    } else if sub_low == "core_mgr"
        && (msg_low.contains("started")
            || msg_low.contains("reloaded")
            || msg_low.contains("restart"))
    {
        if !obs.should_emit_restart_alert("core_mgr:restart", now) {
            return None;
        }
        let txt = if ru {
            format!("<b>Перезапуск ядра:</b> {}", escape_html(message))
        } else {
            format!("<b>Core Restart:</b> {}", escape_html(message))
        };
        Some(("restart", txt))
    } else if sub_low == "routing_profile" {
        let txt = if ru {
            format!("<b>Сценарий маршрутизации:</b> {}", escape_html(message))
        } else {
            format!("<b>Routing Profile:</b> {}", escape_html(message))
        };
        Some(("failover", txt))
    } else if sub_low.contains("failover") || msg_low.contains("failover") {
        let txt = if ru {
            format!(
                "<b>Переключение канала (Failover):</b> {}",
                escape_html(message)
            )
        } else {
            format!("<b>Failover:</b> {}", escape_html(message))
        };
        Some(("failover", txt))
    } else if sub_low.contains("smart_detect") || msg_low.contains("smart detect") {
        let txt = format!("<b>Smart Detect:</b> {}", escape_html(message));
        Some(("smart_detect", txt))
    } else if sub_low.contains("parental") {
        let txt = if ru {
            format!("<b>Семейный режим:</b> {}", escape_html(message))
        } else {
            format!("<b>Parental Control:</b> {}", escape_html(message))
        };
        Some(("parental", txt))
    } else {
        None
    }
}

pub(crate) fn collect_observed_event_notifications(
    obs: &mut BotEventObserver,
    events: &[crate::store::EventRecord],
    now: i64,
    ru: bool,
) -> (Vec<(&'static str, String)>, bool) {
    let mut emitted_restart = false;
    let mut out = Vec::new();
    for ev in events {
        if ev.seq > 0 {
            if ev.seq <= obs.last_seen_event_seq {
                continue;
            }
            obs.last_seen_event_seq = ev.seq;
        } else {
            let key = format!("{}|{}|{}", ev.timestamp, ev.subsystem, ev.message);
            if !push_bounded_key(&mut obs.seen_event_keys, key, SEEN_EVENT_KEY_CAP) {
                continue;
            }
        }
        if let Some((kind, txt)) =
            classify_event_notification(obs, &ev.subsystem, &ev.message, now, ru)
        {
            if kind == "restart" {
                emitted_restart = true;
            }
            out.push((kind, txt));
        }
    }
    (out, emitted_restart)
}

pub(crate) fn collect_subscription_notifications(
    obs: &mut BotEventObserver,
    d: &RouterStoreData,
    ru: bool,
) -> Vec<(&'static str, String)> {
    let mut cur_sub_state = HashMap::new();
    let mut notices = Vec::new();
    for src in &d.outbound_sources {
        if src.source_type != "subscription" {
            continue;
        }
        let state = SubObservedState {
            updated_unix: src.last_updated_unix,
            last_error: src.sub_last_error.clone(),
            nodes_fingerprint: subscription_nodes_fingerprint(src),
        };
        if obs.initialized
            && let Some(prev) = obs.sub_state.get(&src.id)
        {
            let label = if src.name.trim().is_empty() {
                src.id.as_str()
            } else {
                src.name.trim()
            };
            if state.last_error != prev.last_error && !state.last_error.is_empty() {
                let txt = if ru {
                    format!(
                        "<b>Подписка <code>{}</code>:</b> ошибка обновления — {}",
                        escape_html(label),
                        escape_html(&state.last_error)
                    )
                } else {
                    format!(
                        "<b>Subscription <code>{}</code>:</b> update error — {}",
                        escape_html(label),
                        escape_html(&state.last_error)
                    )
                };
                notices.push(("subscription", txt));
            } else if state.last_error.is_empty()
                && (!prev.last_error.is_empty()
                    || (state.updated_unix > prev.updated_unix
                        && (state.nodes_fingerprint != prev.nodes_fingerprint
                            || (prev.updated_unix == 0 && !src.cached_nodes.is_empty()))))
            {
                let nodes_cnt = src.cached_nodes.len();
                let txt = if ru {
                    format!(
                        "<b>Подписка <code>{}</code>:</b> обновлена (узлов: {nodes_cnt})",
                        escape_html(label)
                    )
                } else {
                    format!(
                        "<b>Subscription <code>{}</code>:</b> updated ({nodes_cnt} nodes)",
                        escape_html(label)
                    )
                };
                notices.push(("subscription", txt));
            }
        }
        cur_sub_state.insert(src.id.clone(), state);
    }
    obs.sub_state = cur_sub_state;
    notices
}

pub(crate) fn build_smart_detect_diff_notice(
    cur_smart_domains: &[String],
    obs: &BotEventObserver,
    cur_smart_count: usize,
    ru: bool,
) -> String {
    let added_domains: Vec<String> = cur_smart_domains
        .iter()
        .filter(|dom| !obs.smart_detect_domains.contains(*dom))
        .cloned()
        .collect();
    let added = cur_smart_count.saturating_sub(obs.smart_detect_domain_count);
    let dom_preview = if added_domains.is_empty() {
        String::new()
    } else {
        let listed: Vec<String> = added_domains
            .iter()
            .take(10)
            .map(|s| format!("<code>{}</code>", escape_html(s)))
            .collect();
        let extra = added_domains
            .len()
            .checked_sub(10)
            .filter(|&n| n > 0)
            .map(|n| format!(" (+{n})"))
            .unwrap_or_default();
        format!(": {}{extra}", listed.join(", "))
    };
    if ru {
        format!(
            "<b>Smart Detect:</b> добавлено доменов: {added}{dom_preview} (всего {cur_smart_count})"
        )
    } else {
        format!(
            "<b>Smart Detect:</b> added {added} domain(s){dom_preview} (total {cur_smart_count})"
        )
    }
}

pub(crate) fn finalize_smart_detect_tick(
    obs: &mut BotEventObserver,
    cur_smart_domains: &[String],
    emitted_smart_detect_event: bool,
    ru: bool,
) -> Option<String> {
    let cur_smart_count = cur_smart_domains.len();
    let cur_smart_set: HashSet<String> = cur_smart_domains.iter().cloned().collect();
    let mut notice = None;
    if obs.smart_detect_domains.is_empty()
        && cur_smart_count > 0
        && obs.smart_detect_domain_count == cur_smart_count
    {
        obs.smart_detect_domains = cur_smart_set.clone();
    } else if !emitted_smart_detect_event && cur_smart_count > obs.smart_detect_domain_count {
        notice = Some(build_smart_detect_diff_notice(
            cur_smart_domains,
            obs,
            cur_smart_count,
            ru,
        ));
    }
    obs.smart_detect_domain_count = cur_smart_count;
    obs.smart_detect_domains = cur_smart_set;
    notice
}

const DNS_RESTART_GRACE_SECS: i64 = 45;

pub(crate) fn evaluate_dns_leak_alert(
    obs: &mut BotEventObserver,
    core_running: bool,
    core_restarted: bool,
    dns_healthy: bool,
    now: i64,
) -> bool {
    if core_restarted || !core_running {
        obs.dns_grace_until_unix = obs.dns_grace_until_unix.max(now + DNS_RESTART_GRACE_SECS);
        obs.dns_unhealthy_streak = 0;
        if !core_running {
            obs.last_dns_healthy = dns_healthy;
        }
        return false;
    }
    if dns_healthy {
        obs.dns_unhealthy_streak = 0;
        obs.last_dns_healthy = true;
        return false;
    }
    if now < obs.dns_grace_until_unix {
        obs.dns_unhealthy_streak = 0;
        return false;
    }
    obs.dns_unhealthy_streak = obs.dns_unhealthy_streak.saturating_add(1);
    if obs.last_dns_healthy && obs.dns_unhealthy_streak >= 2 {
        obs.last_dns_healthy = false;
        return true;
    }
    false
}

async fn observe_and_notify_events(
    obs: &mut BotEventObserver,
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) {
    let d = state.data.read().await.clone();
    // The observer only needs these fields; avoid cloning throughput, jobs, logs,
    // incidents, node latency maps and the rest of the full LiveTelemetry snapshot.
    let (core_pid, core_running, wan_healthy, dns_healthy, events, honeypot_hits) = {
        let live = state.live.read().await;
        (
            live.core_pid,
            live.core_running,
            live.wan_healthy,
            live.dns_healthy,
            live.events.clone(),
            live.honeypot_hits.clone(),
        )
    };
    let now = unix_now_secs();
    let ru = is_ru(&d);
    obs.alert_cooldown_secs = i64::from(d.telegram.alert_cooldown_secs.clamp(30, 86_400));

    #[cfg(feature = "parental")]
    let cur_parental = {
        let mut map = HashMap::new();
        for prof in &d.profiles {
            let blocked = prof.enabled
                && (prof.paused_until_unix > now
                    || (prof.daily_quota_minutes > 0
                        && prof.used_minutes_today >= prof.daily_quota_minutes));
            map.insert(prof.id.clone(), blocked);
        }
        map
    };

    let mut cur_smart_domains: Vec<String> = Vec::new();
    for cond in d
        .conditions
        .iter()
        .filter(|c| c.id.contains("smart") || c.name.to_ascii_lowercase().contains("smart"))
    {
        for dom in &cond.user_domains {
            let trimmed = dom.trim();
            if !trimmed.is_empty() && !cur_smart_domains.iter().any(|x| x == trimmed) {
                cur_smart_domains.push(trimmed.to_string());
            }
        }
    }
    let cur_smart_count = cur_smart_domains.len();

    if !obs.initialized {
        obs.last_seen_event_seq = events.iter().map(|ev| ev.seq).max().unwrap_or(0);
        for ev in &events {
            if ev.seq == 0 {
                push_bounded_key(
                    &mut obs.seen_event_keys,
                    format!("{}|{}|{}", ev.timestamp, ev.subsystem, ev.message),
                    SEEN_EVENT_KEY_CAP,
                );
            }
        }
        for hit in &honeypot_hits {
            push_bounded_key(
                &mut obs.seen_honeypot_keys,
                format!("{}|{}|{}", hit.timestamp, hit.ip, hit.path),
                SEEN_HONEYPOT_KEY_CAP,
            );
        }
        obs.last_core_pid = core_pid;
        obs.last_core_running = core_running;
        obs.last_wan_healthy = wan_healthy;
        obs.last_dns_healthy = dns_healthy;
        for sec in &d.sections {
            if !sec.active_selected_tag.is_empty() {
                obs.section_active_nodes
                    .insert(sec.id.clone(), sec.active_selected_tag.clone());
            }
        }
        let _ = collect_subscription_notifications(obs, &d, ru);
        #[cfg(feature = "parental")]
        {
            obs.parental_blocked = cur_parental;
        }
        obs.smart_detect_domain_count = cur_smart_count;
        obs.smart_detect_domains = cur_smart_domains.into_iter().collect();
        obs.last_clash_poll_unix = now;
        obs.initialized = true;
        return;
    }

    let mut emitted_smart_detect_event = false;
    let (event_notices, emitted_restart) =
        collect_observed_event_notifications(obs, &events, now, ru);
    for (kind, txt) in event_notices {
        if kind == "smart_detect" {
            emitted_smart_detect_event = true;
        }
        emit_observed_notice(obs, &d, kind, &txt, now);
    }

    let core_pid_changed =
        core_pid.is_some() && obs.last_core_pid.is_some() && core_pid != obs.last_core_pid;
    let core_restarted =
        emitted_restart || core_pid_changed || (!obs.last_core_running && core_running);

    if !emitted_restart && core_running && core_pid_changed {
        let txt = if ru {
            format!(
                "<b>Перезапуск ядра:</b> новый PID <code>{}</code>",
                core_pid.unwrap_or(0)
            )
        } else {
            format!(
                "<b>Core Restarted:</b> new PID <code>{}</code>",
                core_pid.unwrap_or(0)
            )
        };
        emit_observed_notice(obs, &d, "restart", &txt, now);
    }
    if obs.last_core_running && !core_running {
        let txt = if ru {
            "<b>Внимание:</b> процесс <code>tachyon-core</code> остановлен"
        } else {
            "<b>Warning:</b> <code>tachyon-core</code> process stopped"
        };
        emit_observed_notice(obs, &d, "crash", txt, now);
    }
    obs.last_core_pid = core_pid;
    obs.last_core_running = core_running;

    for hit in &honeypot_hits {
        let key = format!("{}|{}|{}", hit.timestamp, hit.ip, hit.path);
        if push_bounded_key(&mut obs.seen_honeypot_keys, key, SEEN_HONEYPOT_KEY_CAP) {
            let txt = if ru {
                format!(
                    "<b>Honeypot:</b> заблокирована попытка с <code>{}</code> (<code>{}</code> — {})",
                    escape_html(&hit.ip),
                    escape_html(&hit.path),
                    escape_html(&hit.reason)
                )
            } else {
                format!(
                    "<b>Honeypot:</b> probe from <code>{}</code> (<code>{}</code> — {})",
                    escape_html(&hit.ip),
                    escape_html(&hit.path),
                    escape_html(&hit.reason)
                )
            };
            emit_observed_notice(obs, &d, "honeypot", &txt, now);
        }
    }

    if wan_healthy != obs.last_wan_healthy {
        let txt = if wan_healthy {
            if ru {
                "<b>WAN:</b> внешний канал восстановлен"
            } else {
                "<b>WAN:</b> uplink restored"
            }
        } else if ru {
            "<b>WAN:</b> потеря связи на внешнем канале"
        } else {
            "<b>WAN:</b> uplink unreachable"
        };
        if d.telegram.notify_wan {
            emit_observed_notice(obs, &d, "wan", txt, now);
        } else if d.settings.wan_failover_enabled {
            emit_observed_notice(obs, &d, "failover", txt, now);
        }
        obs.last_wan_healthy = wan_healthy;
    }

    if evaluate_dns_leak_alert(obs, core_running, core_restarted, dns_healthy, now) {
        let txt = if ru {
            "<b>DNS:</b> локальный резолвер <code>127.0.0.42:53</code> недоступен — риск утечки DNS"
        } else {
            "<b>DNS:</b> local resolver <code>127.0.0.42:53</code> unavailable — DNS leak risk"
        };
        emit_observed_notice(obs, &d, "dns_leak", txt, now);
    }

    let (store_switched_sections, store_notices) =
        collect_section_store_switch_notifications_at(obs, &d, ru, now);
    for (kind, txt) in store_notices {
        emit_observed_notice(obs, &d, kind, &txt, now);
    }

    if core_running
        && d.telegram.notify_server_switch
        && now.saturating_sub(obs.last_clash_poll_unix) >= 30
    {
        obs.last_clash_poll_unix = now;
        if let Ok(px) = core.clash_request("GET", "/proxies", None).await
            && let Some(px_map) = px.get("proxies").and_then(Value::as_object)
        {
            for (kind, txt) in collect_clash_node_switch_notifications_at(
                obs,
                &d,
                px_map,
                &store_switched_sections,
                ru,
                now,
            ) {
                emit_observed_notice(obs, &d, kind, &txt, now);
            }
        }
    }

    for (kind, txt) in collect_subscription_notifications(obs, &d, ru) {
        emit_observed_notice(obs, &d, kind, &txt, now);
    }

    #[cfg(feature = "parental")]
    {
        for (pid, &blocked) in &cur_parental {
            if obs.parental_blocked.get(pid).copied() == Some(false) && blocked {
                let txt = if ru {
                    format!(
                        "<b>Семейный режим:</b> профиль <code>{}</code> ограничен (пауза или квота)",
                        escape_html(pid)
                    )
                } else {
                    format!(
                        "<b>Parental Control:</b> profile <code>{}</code> paused or quota reached",
                        escape_html(pid)
                    )
                };
                emit_observed_notice(obs, &d, "parental", &txt, now);
            }
        }
        obs.parental_blocked = cur_parental;
    }

    if let Some(notice) =
        finalize_smart_detect_tick(obs, &cur_smart_domains, emitted_smart_detect_event, ru)
    {
        emit_observed_notice(obs, &d, "smart_detect", &notice, now);
    }

    #[cfg(feature = "server-inbounds")]
    if d.telegram.notify_cert && now.saturating_sub(obs.last_cert_check_unix) >= 6 * 3600 {
        obs.last_cert_check_unix = now;
        for srv in d
            .servers
            .iter()
            .filter(|s| s.enabled && s.security == "tls")
        {
            let cp = srv.tls_certificate_path.trim();
            if !cp.is_empty()
                && !obs.warned_cert_paths.contains(cp)
                && check_cert_expiring_soon(cp).await
            {
                obs.warned_cert_paths.insert(cp.to_string());
                let txt = if ru {
                    format!(
                        "<b>Сертификаты:</b> срок TLS-сертификата <code>{}</code> истекает менее чем через 14 дней",
                        escape_html(cp)
                    )
                } else {
                    format!(
                        "<b>Certificates:</b> TLS certificate <code>{}</code> expires within 14 days",
                        escape_html(cp)
                    )
                };
                emit_observed_notice(obs, &d, "cert", &txt, now);
            }
        }
    }
}

fn tg_update_offset_file() -> std::path::PathBuf {
    crate::store::runtime_state_dir().join("telegram-update-offset.txt")
}

pub(crate) fn load_update_offset_from(path: &std::path::Path, bot_id: &str) -> i64 {
    if bot_id.trim().is_empty() {
        return 0;
    }
    let Ok(raw) = std::fs::read_to_string(path) else {
        return 0;
    };
    let Some((stored_bot, off_str)) = raw.trim().split_once(':') else {
        return 0;
    };
    if stored_bot.trim() != bot_id.trim() {
        return 0;
    }
    off_str.trim().parse::<i64>().unwrap_or(0).max(0)
}

pub(crate) fn save_update_offset_to(path: &std::path::Path, bot_id: &str, offset: i64) {
    if bot_id.trim().is_empty() || offset <= 0 {
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
        set_private_dir_mode(parent);
    }
    let _ = std::fs::write(path, format!("{}:{offset}", bot_id.trim()));
}

fn is_priority_tg_update(upd: &Value) -> bool {
    if let Some(msg) = upd.get("message") {
        let text = msg
            .get("text")
            .or_else(|| msg.get("caption"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let cmd = strip_bot_mention(split_cmd_arg(text).0);
        return cmd.eq_ignore_ascii_case("/cancel");
    }
    if let Some(cb) = upd.get("callback_query") {
        let data = cb.get("data").and_then(Value::as_str).unwrap_or("").trim();
        return data == "speed_stop";
    }
    false
}

async fn process_tg_update(upd: Value, state: Arc<AppState>, core: Arc<CoreManager>) {
    let (token, admins, header, proxy_opt, direct_fallback, marker_style) = {
        let d = state.data.read().await;
        let core_running = state.live.read().await.core_running;
        (
            d.telegram.bot_token.trim().to_string(),
            crate::store::dedup_admin_ids(d.telegram.admin_ids.iter().copied()),
            build_message_header(&d),
            resolve_tg_proxy_url(&d, core_running),
            effective_direct_fallback(&d),
            d.telegram.marker_style.clone(),
        )
    };
    markers::set_marker_style(&marker_style);
    if token.is_empty() {
        return;
    }

    if let Some(msg) = upd.get("message") {
        let chat_id = msg.pointer("/chat/id").and_then(Value::as_i64).unwrap_or(0);
        if !admins.contains(&chat_id) {
            return;
        }
        let text = msg
            .get("text")
            .or_else(|| msg.get("caption"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let owned_doc_text = if !text.starts_with('/')
            && let Some(doc) = msg.get("document")
            && let Some(file_id) = doc
                .get("file_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            const MAX_TG_DOC_BYTES: u64 = 262_144;
            let too_big = doc
                .get("file_size")
                .and_then(Value::as_u64)
                .is_some_and(|sz| sz > MAX_TG_DOC_BYTES);
            if too_big {
                if peek_chat_prompt(chat_id).is_some() {
                    let ru = {
                        let d = state.data.read().await;
                        is_ru(&d)
                    };
                    let err_reply = BotReply::text(tr(
                        ru,
                        "[ERR] Файл слишком большой (максимум 256 КБ).",
                        "[ERR] File is too large (max 256 KB).",
                    ));
                    Box::pin(deliver_bot_reply(
                        &token,
                        chat_id,
                        None,
                        err_reply,
                        &header,
                        proxy_opt.as_deref(),
                        direct_fallback,
                    ))
                    .await;
                }
                return;
            }
            match transport::download_telegram_document_text(
                &token,
                file_id,
                proxy_opt.as_deref(),
                direct_fallback,
            )
            .await
            {
                Ok(content) => Some(content),
                Err(e) => {
                    if peek_chat_prompt(chat_id).is_some() {
                        let err_reply =
                            BotReply::text(format!("[ERR] {}", escape_html(&e.to_string())));
                        Box::pin(deliver_bot_reply(
                            &token,
                            chat_id,
                            None,
                            err_reply,
                            &header,
                            proxy_opt.as_deref(),
                            direct_fallback,
                        ))
                        .await;
                    }
                    return;
                }
            }
        } else {
            None
        };
        let eff_text = owned_doc_text.as_deref().map(str::trim).unwrap_or(text);
        if eff_text.is_empty() {
            return;
        }
        let reply = dispatch_text_message(chat_id, eff_text, &state, &core).await;
        Box::pin(deliver_bot_reply(
            &token,
            chat_id,
            None,
            reply,
            &header,
            proxy_opt.as_deref(),
            direct_fallback,
        ))
        .await;
    } else if let Some(cb) = upd.get("callback_query") {
        let chat_id = cb
            .pointer("/message/chat/id")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let cb_id = cb
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if !admins.contains(&chat_id) {
            if !cb_id.is_empty() {
                transport::answer_callback_query(
                    &token,
                    &cb_id,
                    None,
                    proxy_opt.as_deref(),
                    direct_fallback,
                )
                .await;
            }
            return;
        }
        let message_id = cb.pointer("/message/message_id").and_then(Value::as_i64);
        let raw_data = cb.get("data").and_then(Value::as_str).unwrap_or("");

        if !cb_id.is_empty() {
            let tok_c = token.clone();
            let px_c = proxy_opt.clone();
            tokio::spawn(async move {
                transport::answer_callback_query(
                    &tok_c,
                    &cb_id,
                    None,
                    px_c.as_deref(),
                    direct_fallback,
                )
                .await;
            });
        }

        let reply = dispatch_callback_query(chat_id, raw_data, &state, &core).await;
        Box::pin(deliver_bot_reply(
            &token,
            chat_id,
            message_id,
            reply,
            &header,
            proxy_opt.as_deref(),
            direct_fallback,
        ))
        .await;
    }
}

pub fn spawn_tg_bot_loop(state: Arc<AppState>, core: Arc<CoreManager>) {
    if TG_POLL_ACTIVE.swap(true, Ordering::AcqRel) {
        return;
    }
    tokio::spawn(async move {
        let offset_path = tg_update_offset_file();
        let mut loaded_offset_bot_id = String::new();
        let mut last_update_id: i64 = 0;
        let mut last_commands_key: Option<(String, bool)> = None;
        let mut prev_active_jobs: HashSet<String> = HashSet::new();
        let mut seen_finished_jobs: VecDeque<String> =
            VecDeque::with_capacity(MAX_SEEN_FINISHED_JOBS);
        let mut consecutive_failures: u32 = 0;
        let mut consecutive_idle_recoveries: u32 = 0;
        let mut pending_route_alert: Option<u32> = None;
        let mut observer = BotEventObserver::default();
        let mut outbox_retries = OutboxRetryState::default();
        let mut fleet_monitor = fleet::FleetMonitor::default();
        let mut last_daily_report_day: Option<i64> = None;
        let dispatch_sem = Arc::new(tokio::sync::Semaphore::new(6));

        loop {
            let (
                eff_running,
                token,
                admins,
                poll_secs,
                ru,
                header,
                proxy_opt,
                direct_fallback,
                tg_cfg,
            ) = {
                let d = state.data.read().await;
                let core_running = state.live.read().await.core_running;
                markers::set_marker_style(&d.telegram.marker_style);
                (
                    is_bot_effectively_running(&d),
                    d.telegram.bot_token.trim().to_string(),
                    crate::store::dedup_admin_ids(d.telegram.admin_ids.iter().copied()),
                    u64::from(d.telegram.poll_interval).clamp(1, 300),
                    is_ru(&d),
                    build_message_header(&d),
                    resolve_tg_proxy_url(&d, core_running),
                    effective_direct_fallback(&d),
                    d.telegram.clone(),
                )
            };

            let current_bot_id = bot_id_from_token(&token);
            if current_bot_id != loaded_offset_bot_id {
                last_update_id = load_update_offset_from(&offset_path, &current_bot_id);
                loaded_offset_bot_id = current_bot_id.clone();
            }

            if !eff_running {
                consecutive_failures = 0;
                consecutive_idle_recoveries = 0;
                pending_route_alert = None;
                sleep_or_wakeup(30).await;
                continue;
            }

            write_heartbeat_to(&tg_heartbeat_file(), unix_now_secs());

            if last_commands_key.as_ref() != Some(&(token.clone(), ru))
                && transport::register_bot_commands(
                    &token,
                    ru,
                    proxy_opt.as_deref(),
                    direct_fallback,
                )
                .await
                .is_ok()
            {
                last_commands_key = Some((token.clone(), ru));
            }

            let quiet_now = tg_cfg.quiet_hours_enabled
                && is_in_quiet_hours_at(
                    local_secs_for_quiet_check(),
                    &tg_cfg.quiet_hours_start,
                    &tg_cfg.quiet_hours_end,
                );

            observe_and_notify_events(&mut observer, &state, &core).await;

            if !tg_cfg.notify_fleet || tg_cfg.managed_routers.is_empty() {
                fleet_monitor.clear_if_nonempty();
            } else {
                let fleet_alerts = Box::pin(
                    fleet_monitor.poll_tick_if_due(&tg_cfg.managed_routers, unix_now_secs()),
                )
                .await;
                for alert in fleet_alerts {
                    let is_critical = matches!(alert.kind, fleet::FleetAlertKind::Outage);
                    if should_suppress_for_quiet_hours_at(
                        local_secs_for_quiet_check(),
                        &tg_cfg,
                        is_critical,
                    ) {
                        continue;
                    }
                    let body = fleet::format_fleet_alert_html(&alert, ru);
                    let full_msg = prepend_header_if_missing(&body, &header);
                    let silent = quiet_now && !is_critical;
                    for &cid in &admins {
                        let _ = transport::send_tg_message(
                            &token,
                            cid,
                            &full_msg,
                            None,
                            silent,
                            proxy_opt.as_deref(),
                            direct_fallback,
                        )
                        .await;
                    }
                }
            }

            let local_now = local_secs_for_quiet_check();
            let local_day = local_now.div_euclid(86_400);
            let local_hour = (local_now.rem_euclid(86_400) / 3600) as u8;
            if tg_cfg.daily_report_enabled
                && local_hour == tg_cfg.daily_report_hour.min(23)
                && last_daily_report_day != Some(local_day)
                && !admins.is_empty()
            {
                last_daily_report_day = Some(local_day);
                let report_html = menus::build_daily_report_text(&state, Some(&core)).await;
                let full_msg = prepend_header_if_missing(&report_html, &header);
                for &cid in &admins {
                    let _ = transport::send_tg_message(
                        &token,
                        cid,
                        &full_msg,
                        None,
                        quiet_now,
                        proxy_opt.as_deref(),
                        direct_fallback,
                    )
                    .await;
                }
            }

            let job_ctx = JobNotifyCtx {
                token: &token,
                admins: &admins,
                header: &header,
                ru,
                quiet_now,
                notify_auto_update: tg_cfg.notify_auto_update,
                proxy_url: proxy_opt.as_deref(),
                direct_fallback,
            };
            Box::pin(check_and_notify_finished_jobs(
                &mut prev_active_jobs,
                &mut seen_finished_jobs,
                &job_ctx,
            ))
            .await;

            let outbox_ctx = OutboxDrainCtx {
                token: &token,
                admins: &admins,
                header: &header,
                quiet_now,
                quiet_hours_critical_bypass: tg_cfg.quiet_hours_critical_bypass,
                proxy_url: proxy_opt.as_deref(),
                direct_fallback,
            };
            Box::pin(drain_telegram_outbox(&outbox_ctx, &mut outbox_retries)).await;

            let poll_req = transport::PollTransportRequest {
                token: token.clone(),
                offset: last_update_id + 1,
                timeout_secs: TG_POLL_TIMEOUT_SECS,
                proxy_url: proxy_opt.clone(),
                direct_fallback,
            };

            let poll_res = tokio::select! {
                _ = TG_WAKEUP_NOTIFY.notified() => {
                    continue;
                }
                res = transport::poll_telegram_updates(&poll_req) => res,
            };

            write_heartbeat_to(&tg_heartbeat_file(), unix_now_secs());

            let Ok(val) = poll_res else {
                consecutive_failures = consecutive_failures.saturating_add(1);
                if tg_cfg.notify_route_alert && consecutive_failures >= 5 {
                    pending_route_alert = Some(consecutive_failures);
                }
                let backoff_secs =
                    (poll_secs.max(5) * u64::from(consecutive_failures.min(6))).min(60);
                sleep_with_heartbeat(backoff_secs).await;
                continue;
            };

            if val.get("error_code").and_then(Value::as_i64) == Some(409) {
                consecutive_failures = 0;
                consecutive_idle_recoveries = 0;
                pending_route_alert = None;
                sleep_with_heartbeat(15).await;
                continue;
            }
            if val.get("error_code").and_then(Value::as_i64) == Some(429) {
                consecutive_failures = 0;
                consecutive_idle_recoveries = 0;
                pending_route_alert = None;
                let retry_after = val
                    .pointer("/parameters/retry_after")
                    .and_then(Value::as_u64)
                    .unwrap_or(10)
                    .clamp(1, 300);
                sleep_with_heartbeat(retry_after).await;
                continue;
            }
            if val.get("ok").and_then(Value::as_bool) != Some(true) {
                consecutive_idle_recoveries = 0;
                let api_err = val.get("error_code").and_then(Value::as_i64);
                if !matches!(api_err, Some(400 | 401 | 403 | 404)) {
                    consecutive_failures = consecutive_failures.saturating_add(1);
                    if tg_cfg.notify_route_alert && consecutive_failures >= 5 {
                        pending_route_alert = Some(consecutive_failures);
                    }
                }
                sleep_with_heartbeat(poll_secs.max(5)).await;
                continue;
            }

            if val.get("_idle_probe_recovered").and_then(Value::as_bool) == Some(true) {
                consecutive_idle_recoveries = consecutive_idle_recoveries.saturating_add(1);
                if consecutive_idle_recoveries >= 3 {
                    consecutive_failures = consecutive_failures.saturating_add(1);
                    if tg_cfg.notify_route_alert && consecutive_failures >= 5 {
                        pending_route_alert = Some(consecutive_failures);
                    }
                    let backoff_secs =
                        (poll_secs.max(5) * u64::from(consecutive_failures.min(6))).min(60);
                    sleep_with_heartbeat(backoff_secs).await;
                }
                continue;
            }

            consecutive_idle_recoveries = 0;

            let Some(arr) = val.get("result").and_then(Value::as_array) else {
                sleep_with_heartbeat(poll_secs).await;
                continue;
            };

            if let Some(failed_attempts) = pending_route_alert.take() {
                let now_utc = unix_now_secs();
                let stamp = tg_route_alert_stamp_file();
                if tg_cfg.notify_route_alert
                    && !quiet_now
                    && !route_alert_recent(&stamp, now_utc, TG_ROUTE_ALERT_COOLDOWN_SECS)
                {
                    let alert_msg =
                        format_route_alert_body(&header, ru, failed_attempts, direct_fallback);
                    let mut sent_any = false;
                    for &cid in &admins {
                        if transport::send_tg_message(
                            &token,
                            cid,
                            &alert_msg,
                            None,
                            false,
                            proxy_opt.as_deref(),
                            direct_fallback,
                        )
                        .await
                        .is_ok()
                        {
                            sent_any = true;
                        }
                    }
                    if sent_any {
                        if let Some(parent) = stamp.parent() {
                            let _ = std::fs::create_dir_all(parent);
                            set_private_dir_mode(parent);
                        }
                        let _ = std::fs::write(&stamp, now_utc.to_string());
                    }
                }
            }

            consecutive_failures = 0;

            let prev_update_id = last_update_id;
            let processed_any = !arr.is_empty();
            for upd in arr {
                if let Some(uid) = upd.get("update_id").and_then(Value::as_i64)
                    && uid > last_update_id
                {
                    last_update_id = uid;
                }
                let upd_cloned = upd.clone();
                let state_c = Arc::clone(&state);
                let core_c = Arc::clone(&core);
                if is_priority_tg_update(&upd_cloned) {
                    tokio::spawn(async move {
                        process_tg_update(upd_cloned, state_c, core_c).await;
                    });
                } else {
                    let sem_c = Arc::clone(&dispatch_sem);
                    tokio::spawn(async move {
                        let Ok(_permit) = sem_c.acquire_owned().await else {
                            return;
                        };
                        process_tg_update(upd_cloned, state_c, core_c).await;
                    });
                }
            }

            if last_update_id > prev_update_id {
                save_update_offset_to(&offset_path, &current_bot_id, last_update_id);
            }

            if !processed_any && poll_secs > TG_POLL_TIMEOUT_SECS {
                sleep_with_heartbeat(poll_secs - TG_POLL_TIMEOUT_SECS).await;
            }
        }
    });
}

#[cfg(test)]
mod p5_bug012_tz_tests {
    use super::{parse_posix_fixed_tz_offset_secs, parse_utc_numeric_offset_secs};

    #[test]
    fn test_p5_bug012_posix_tz_fixed_offsets_avoid_date_subprocess() {
        assert_eq!(parse_posix_fixed_tz_offset_secs("MSK-3"), Some(3 * 3600));
        assert_eq!(parse_posix_fixed_tz_offset_secs("UTC0"), Some(0));
        assert_eq!(
            parse_posix_fixed_tz_offset_secs("<+0530>-5:30"),
            Some(5 * 3600 + 30 * 60)
        );
        assert_eq!(parse_posix_fixed_tz_offset_secs("EST5EDT"), None);
        assert_eq!(parse_utc_numeric_offset_secs("+0300"), Some(3 * 3600));
        assert_eq!(parse_utc_numeric_offset_secs("-0500"), Some(-5 * 3600));
    }
}
