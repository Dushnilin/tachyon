//! Built-in Full-only YouTube Lounge + SponsorBlock assistant (`Tachyon TV`) for Smart TVs and consoles.
#![cfg(feature = "tv-skip")]

use std::collections::{HashMap, HashSet};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use rand::Rng;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpStream, UdpSocket};
use tokio::process::Command;
use tokio::sync::{Mutex, RwLock, Semaphore, watch};
use tokio::task::JoinHandle;

use crate::store::{AppState, unix_now_secs, url_encode_component};

const YT_LOUNGE_BASE: &str = "https://www.youtube.com/api/lounge";
const SPONSORBLOCK_API_BASE: &str = "https://sponsor.ajay.app/api/skipSegments";
const SSDP_MULTICAST_V4: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
const SSDP_PORT: u16 = 1900;
const MDNS_MULTICAST_V4: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const MDNS_PORT: u16 = 5353;
const SEGMENT_CACHE_CAP: usize = 64;
const SEGMENT_CACHE_TTL_SECS: u64 = 1800;

pub const DEFAULT_CATEGORIES: &[&str] = &[
    "sponsor",
    "selfpromo",
    "intro",
    "outro",
    "interaction",
    "preview",
    "music_offtopic",
    "filler",
];

fn default_true() -> bool {
    true
}

fn now_u64() -> u64 {
    unix_now_secs().max(0) as u64
}

fn default_categories() -> Vec<String> {
    DEFAULT_CATEGORIES
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

fn default_min_segment_secs() -> f64 {
    2.0
}

fn default_skip_lead_secs() -> f64 {
    0.4
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TvDeviceConfig {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub screen_id: String,
    #[serde(default)]
    pub lounge_token: String,
    #[serde(default)]
    pub lounge_token_updated_at: u64,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TvSkipSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_categories")]
    pub categories: Vec<String>,
    #[serde(default = "default_true")]
    pub skip_ads: bool,
    #[serde(default = "default_true")]
    pub mute_ads: bool,
    #[serde(default = "default_min_segment_secs")]
    pub min_segment_secs: f64,
    #[serde(default = "default_skip_lead_secs")]
    pub skip_lead_secs: f64,
    #[serde(default)]
    pub channel_whitelist: Vec<String>,
    #[serde(default)]
    pub devices: Vec<TvDeviceConfig>,
}

impl Default for TvSkipSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            categories: default_categories(),
            skip_ads: true,
            mute_ads: true,
            min_segment_secs: default_min_segment_secs(),
            skip_lead_secs: default_skip_lead_secs(),
            channel_whitelist: Vec::new(),
            devices: Vec::new(),
        }
    }
}

impl TvSkipSettings {
    pub fn normalized(mut self) -> Self {
        let mut cats: Vec<String> = self
            .categories
            .iter()
            .map(|c| c.trim().to_ascii_lowercase())
            .filter(|c| !c.is_empty())
            .collect();
        cats.sort();
        cats.dedup();
        if cats.is_empty() {
            cats = default_categories();
        }
        self.categories = cats;
        if !self.min_segment_secs.is_finite() || self.min_segment_secs < 0.5 {
            self.min_segment_secs = 0.5;
        } else if self.min_segment_secs > 60.0 {
            self.min_segment_secs = 60.0;
        }
        if !self.skip_lead_secs.is_finite() || self.skip_lead_secs < 0.0 {
            self.skip_lead_secs = 0.0;
        } else if self.skip_lead_secs > 2.0 {
            self.skip_lead_secs = 2.0;
        }
        self.channel_whitelist = self
            .channel_whitelist
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        for dev in &mut self.devices {
            dev.id = dev.id.trim().to_string();
            dev.name = dev.name.trim().to_string();
            dev.screen_id = dev.screen_id.trim().to_string();
            dev.lounge_token = dev.lounge_token.trim().to_string();
        }
        self.devices
            .retain(|d| !d.id.is_empty() && !d.screen_id.is_empty());
        self
    }
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct TvDeviceRuntime {
    pub id: String,
    pub name: String,
    pub screen_id: String,
    pub enabled: bool,
    pub online: bool,
    pub connected: bool,
    pub playback_state: String,
    pub video_id: String,
    pub channel_name: String,
    pub current_time_secs: f64,
    pub ad_playing: bool,
    pub muted_by_us: bool,
    pub skipped_segments: u64,
    pub skipped_ads: u64,
    pub muted_ads: u64,
    pub loaded_segments: usize,
    pub last_error: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct DiscoveredTv {
    pub name: String,
    pub screen_id: String,
    pub location: String,
    pub ip: String,
    pub youtube_state: String,
    pub pairable: bool,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SkipSegment {
    pub uuid: String,
    pub start: f64,
    pub end: f64,
    pub category: String,
    pub action_type: String,
}

#[derive(Debug, Clone)]
struct CachedSegments {
    fetched_at: u64,
    segments: Vec<SkipSegment>,
}

#[derive(Debug, Default)]
struct TvSkipServiceState {
    running: bool,
    settings: TvSkipSettings,
    runtimes: HashMap<String, TvDeviceRuntime>,
    segment_cache: HashMap<String, CachedSegments>,
    device_id_seed: String,
    fallback_proxy_url: Option<String>,
    prefer_proxy: bool,
}

struct RunningSupervisor {
    stop_tx: watch::Sender<bool>,
    task: JoinHandle<()>,
}

static TV_SKIP_STATE: OnceLock<Arc<RwLock<TvSkipServiceState>>> = OnceLock::new();
static TV_SKIP_SUPERVISOR: OnceLock<Mutex<Option<RunningSupervisor>>> = OnceLock::new();

fn service_state() -> &'static Arc<RwLock<TvSkipServiceState>> {
    TV_SKIP_STATE.get_or_init(|| Arc::new(RwLock::new(TvSkipServiceState::default())))
}

fn supervisor_slot() -> &'static Mutex<Option<RunningSupervisor>> {
    TV_SKIP_SUPERVISOR.get_or_init(|| Mutex::new(None))
}

pub fn tv_skip_config_path(state: &AppState) -> PathBuf {
    crate::snapshots::data_dir_for_state(state).join("tv_skip.json")
}

fn write_file_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn load_tv_skip_settings(path: &Path) -> TvSkipSettings {
    if let Ok(raw) = std::fs::read_to_string(path)
        && let Ok(parsed) = crate::store::from_json_str_via_value::<TvSkipSettings>(&raw)
    {
        return parsed.normalized();
    }
    TvSkipSettings::default()
}

pub fn save_tv_skip_settings(path: &Path, settings: &TvSkipSettings) -> Result<(), String> {
    let bytes = crate::store::to_json_vec_pretty_via_compact(settings)
        .map_err(|e| format!("Failed to serialize tv_skip settings: {e}"))?;
    write_file_atomic(path, &bytes).map_err(|e| format!("Failed to save {}: {e}", path.display()))
}

pub fn normalize_tv_code(raw: &str) -> Result<String, String> {
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() < 9 || digits.len() > 15 {
        return Err("Enter a valid YouTube TV pairing code (9-12 digits)".to_string());
    }
    Ok(digits)
}

pub fn video_id_sha256_prefix4(video_id: &str) -> String {
    let digest = Sha256::digest(video_id.trim().as_bytes());
    format!("{:02x}{:02x}", digest[0], digest[1])
}

pub fn parse_sponsorblock_segments(raw_json: &str, video_id: &str) -> Vec<SkipSegment> {
    let Ok(val) = serde_json::from_str::<Value>(raw_json) else {
        return Vec::new();
    };
    let Some(entries) = val.as_array() else {
        return Vec::new();
    };
    let target_vid = video_id.trim();
    let mut out = Vec::new();
    for entry in entries {
        if let Some(vid) = entry.get("videoID").and_then(Value::as_str) {
            if vid.trim() != target_vid {
                continue;
            }
            if let Some(segs) = entry.get("segments").and_then(Value::as_array) {
                for seg in segs {
                    if let Some(parsed) = parse_single_segment(seg) {
                        out.push(parsed);
                    }
                }
            }
        } else if let Some(parsed) = parse_single_segment(entry) {
            out.push(parsed);
        }
    }
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    out
}

fn parse_single_segment(seg: &Value) -> Option<SkipSegment> {
    let pair = seg.get("segment").and_then(Value::as_array)?;
    if pair.len() < 2 {
        return None;
    }
    let start = pair[0].as_f64()?;
    let end = pair[1].as_f64()?;
    if !start.is_finite() || !end.is_finite() || end <= start {
        return None;
    }
    let uuid = seg
        .get("UUID")
        .or_else(|| seg.get("uuid"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let category = seg
        .get("category")
        .and_then(Value::as_str)
        .unwrap_or("sponsor")
        .trim()
        .to_ascii_lowercase();
    let action_type = seg
        .get("actionType")
        .and_then(Value::as_str)
        .unwrap_or("skip")
        .trim()
        .to_ascii_lowercase();
    Some(SkipSegment {
        uuid,
        start,
        end,
        category,
        action_type,
    })
}

fn xml_local_tag_name(raw_name: &str) -> &str {
    let trimmed = raw_name.trim();
    trimmed.rsplit_once(':').map_or(trimmed, |(_, local)| local)
}

pub fn extract_xml_tag_text(xml: &str, tag: &str) -> Option<String> {
    let bytes = xml.as_bytes();
    let mut pos = 0usize;
    while let Some(rel_lt) = xml[pos..].find('<') {
        let lt = pos + rel_lt;
        let rest = &xml[lt + 1..];
        if rest.starts_with('?') || rest.starts_with('!') || rest.starts_with('/') {
            pos = lt + 1;
            continue;
        }
        let Some(rel_gt) = rest.find('>') else {
            break;
        };
        let tag_header = &rest[..rel_gt];
        let self_closing = tag_header.trim_end().ends_with('/');
        let tag_token = tag_header
            .trim_end_matches('/')
            .split(|c: char| c.is_ascii_whitespace())
            .next()
            .unwrap_or("");
        if !self_closing && xml_local_tag_name(tag_token).eq_ignore_ascii_case(tag) {
            let body_start = lt + 1 + rel_gt + 1;
            let mut scan = body_start;
            while let Some(rel_close_lt) = xml[scan..].find("</") {
                let close_lt = scan + rel_close_lt;
                let close_rest = &xml[close_lt + 2..];
                if let Some(rel_close_gt) = close_rest.find('>') {
                    let close_name = &close_rest[..rel_close_gt];
                    if xml_local_tag_name(close_name).eq_ignore_ascii_case(tag) {
                        let inner = xml[body_start..close_lt].trim();
                        if inner.is_empty() {
                            return None;
                        }
                        return Some(
                            inner
                                .replace("&amp;", "&")
                                .replace("&lt;", "<")
                                .replace("&gt;", ">")
                                .replace("&quot;", "\"")
                                .replace("&apos;", "'"),
                        );
                    }
                    scan = close_lt + 2 + rel_close_gt + 1;
                } else {
                    break;
                }
            }
        }
        let _ = bytes;
        pos = lt + 1 + rel_gt + 1;
    }
    None
}

pub fn parse_dial_youtube_screen_id(xml: &str) -> Option<String> {
    extract_xml_tag_text(xml, "screenId")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn parse_dial_youtube_state(xml: &str) -> String {
    extract_xml_tag_text(xml, "state")
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_string())
}

pub fn extract_http_header_ci(raw_headers: &str, name: &str) -> Option<String> {
    for line in raw_headers.lines() {
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case(name)
        {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

#[derive(Debug, Default)]
pub struct BrowserChannelParser {
    expected_chars: Option<usize>,
    buffer: String,
}

impl BrowserChannelParser {
    pub fn push_line(&mut self, line: &str) -> Vec<Vec<Value>> {
        let mut batches = Vec::new();
        let clean = line.trim_end_matches(&['\r', '\n'][..]);
        if self.expected_chars.is_none() {
            let trimmed = clean.trim();
            if trimmed.is_empty() {
                return batches;
            }
            if let Ok(len) = trimmed.parse::<usize>()
                && len > 0
                && len <= 512 * 1024
            {
                self.expected_chars = Some(len);
                self.buffer.clear();
            } else if trimmed.starts_with('[')
                && let Ok(parsed) = serde_json::from_str::<Vec<Value>>(trimmed)
            {
                batches.push(parsed);
            }
            return batches;
        }

        if !self.buffer.is_empty() {
            self.buffer.push('\n');
        }
        self.buffer.push_str(clean);

        let expected = self.expected_chars.unwrap_or(0);
        if self.buffer.len() > 512 * 1024 {
            self.expected_chars = None;
            self.buffer.clear();
            return batches;
        }

        let trimmed_buf = self.buffer.trim();
        let ready_to_try =
            self.buffer.chars().count() + 1 >= expected || trimmed_buf.ends_with(']');
        if ready_to_try && let Ok(parsed) = serde_json::from_str::<Vec<Value>>(trimmed_buf) {
            batches.push(parsed);
            self.expected_chars = None;
            self.buffer.clear();
            return batches;
        }

        if self.buffer.chars().count() > expected.saturating_add(4096) {
            self.expected_chars = None;
            self.buffer.clear();
        }
        batches
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SegmentDecision {
    None,
    SeekTo(f64, String),
    MuteUntil(f64),
    UnmuteAfterMuteSegment,
}

pub fn evaluate_segment_action(
    pos: f64,
    segments: &[SkipSegment],
    skipped_uuids: &HashSet<String>,
    active_mute_end: Option<f64>,
    channel_name: &str,
    settings: &TvSkipSettings,
) -> SegmentDecision {
    let ch_lower = channel_name.trim().to_ascii_lowercase();
    if !ch_lower.is_empty()
        && settings
            .channel_whitelist
            .iter()
            .any(|w| w.trim().eq_ignore_ascii_case(&ch_lower))
    {
        if active_mute_end.is_some() {
            return SegmentDecision::UnmuteAfterMuteSegment;
        }
        return SegmentDecision::None;
    }

    if let Some(mute_end) = active_mute_end
        && pos >= mute_end
    {
        return SegmentDecision::UnmuteAfterMuteSegment;
    }

    for seg in segments {
        if !settings
            .categories
            .iter()
            .any(|c| c.eq_ignore_ascii_case(&seg.category))
        {
            continue;
        }
        if (seg.end - seg.start) < settings.min_segment_secs {
            continue;
        }
        if !seg.uuid.is_empty() && skipped_uuids.contains(&seg.uuid) {
            continue;
        }
        match seg.action_type.as_str() {
            "skip" if (pos + settings.skip_lead_secs) >= seg.start && pos < (seg.end - 0.8) => {
                return SegmentDecision::SeekTo(seg.end, seg.uuid.clone());
            }
            "mute" if pos >= seg.start && pos < (seg.end - 0.5) && active_mute_end.is_none() => {
                return SegmentDecision::MuteUntil(seg.end);
            }
            _ => {}
        }
    }
    SegmentDecision::None
}

async fn refresh_fallback_proxy_url(state: &AppState) {
    let proxy = {
        let d = state.data.read().await;
        crate::core_mgr::CoreManager::resolve_fallback_local_proxy_url(state, &d)
    };
    let mut st = service_state().write().await;
    st.fallback_proxy_url = proxy;
}

async fn current_curl_proxy_routes() -> (Option<String>, bool) {
    let st = service_state().read().await;
    (st.fallback_proxy_url.clone(), st.prefer_proxy)
}

async fn run_curl_post_form_once(
    url: &str,
    encoded: &str,
    timeout_secs: u64,
    proxy: Option<&str>,
) -> Result<(u16, String), String> {
    let mut cmd = Command::new("curl");
    cmd.arg("-sS")
        .arg("--max-time")
        .arg(timeout_secs.to_string());
    if let Some(p) = proxy {
        cmd.arg("--proxy").arg(p);
    }
    cmd.arg("-X")
        .arg("POST")
        .arg("-H")
        .arg("Content-Type: application/x-www-form-urlencoded")
        .arg("-w")
        .arg("\n__HTTP_CODE:%{http_code}")
        .arg("--data")
        .arg(encoded)
        .arg(url)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let out = cmd
        .output()
        .await
        .map_err(|e| format!("Failed to execute curl: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let (body, code) = split_curl_http_code(&stdout);
    if !out.status.success() && code == 0 {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            format!("curl exited with status {}", out.status)
        } else {
            err
        });
    }
    Ok((code, body))
}

async fn run_curl_post_form(
    url: &str,
    form_pairs: &[(&str, &str)],
    timeout_secs: u64,
) -> Result<(u16, String), String> {
    let mut encoded = String::new();
    for (idx, (k, v)) in form_pairs.iter().enumerate() {
        if idx > 0 {
            encoded.push('&');
        }
        encoded.push_str(&url_encode_component(k));
        encoded.push('=');
        encoded.push_str(&url_encode_component(v));
    }

    let (proxy_opt, prefer_proxy) = current_curl_proxy_routes().await;
    let Some(proxy_url) = proxy_opt else {
        return run_curl_post_form_once(url, &encoded, timeout_secs, None).await;
    };

    let first_proxy = if prefer_proxy {
        Some(proxy_url.as_str())
    } else {
        None
    };
    let second_proxy = if prefer_proxy {
        None
    } else {
        Some(proxy_url.as_str())
    };
    let first = run_curl_post_form_once(url, &encoded, timeout_secs, first_proxy).await;
    if matches!(first, Ok((code, _)) if code > 0 && code < 500) {
        return first;
    }
    let second = run_curl_post_form_once(url, &encoded, timeout_secs, second_proxy).await;
    if matches!(second, Ok((code, _)) if code > 0 && code < 500) {
        let mut st = service_state().write().await;
        st.prefer_proxy = second_proxy.is_some();
        return second;
    }
    first.or(second)
}

async fn run_curl_get_once(
    url: &str,
    include_headers: bool,
    timeout_secs: u64,
    proxy: Option<&str>,
) -> Result<(u16, String), String> {
    let mut cmd = Command::new("curl");
    cmd.arg("-sS")
        .arg("--max-time")
        .arg(timeout_secs.to_string());
    if let Some(p) = proxy {
        cmd.arg("--proxy").arg(p);
    }
    if include_headers {
        cmd.arg("-i");
    }
    cmd.arg("-w")
        .arg("\n__HTTP_CODE:%{http_code}")
        .arg(url)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let out = cmd
        .output()
        .await
        .map_err(|e| format!("Failed to execute curl: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let (body, code) = split_curl_http_code(&stdout);
    if !out.status.success() && code == 0 {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            format!("curl exited with status {}", out.status)
        } else {
            err
        });
    }
    Ok((code, body))
}

async fn run_curl_get(
    url: &str,
    include_headers: bool,
    timeout_secs: u64,
) -> Result<(u16, String), String> {
    let (proxy_opt, prefer_proxy) = current_curl_proxy_routes().await;
    let Some(proxy_url) = proxy_opt else {
        return run_curl_get_once(url, include_headers, timeout_secs, None).await;
    };
    let first_proxy = if prefer_proxy {
        Some(proxy_url.as_str())
    } else {
        None
    };
    let second_proxy = if prefer_proxy {
        None
    } else {
        Some(proxy_url.as_str())
    };
    let first = run_curl_get_once(url, include_headers, timeout_secs, first_proxy).await;
    if matches!(first, Ok((code, _)) if code > 0 && code < 500) {
        return first;
    }
    let second = run_curl_get_once(url, include_headers, timeout_secs, second_proxy).await;
    if matches!(second, Ok((code, _)) if code > 0 && code < 500) {
        let mut st = service_state().write().await;
        st.prefer_proxy = second_proxy.is_some();
        return second;
    }
    first.or(second)
}

fn split_curl_http_code(raw: &str) -> (String, u16) {
    if let Some((body, tail)) = raw.rsplit_once("\n__HTTP_CODE:") {
        let code = tail.trim().parse::<u16>().unwrap_or(0);
        return (body.to_string(), code);
    }
    (raw.to_string(), 0)
}

async fn pair_with_tv_code(tv_code: &str) -> Result<TvDeviceConfig, String> {
    let code = normalize_tv_code(tv_code)?;
    let url = format!("{YT_LOUNGE_BASE}/pairing/get_screen");
    let (http_code, body) = run_curl_post_form(&url, &[("pairing_code", &code)], 10).await?;
    if http_code != 200 {
        return Err(format!("YouTube pairing failed (HTTP {http_code})"));
    }
    let val: Value = serde_json::from_str(&body)
        .map_err(|e| format!("Invalid YouTube pairing response: {e}"))?;
    let screen = val.get("screen").unwrap_or(&val);
    let screen_id = screen
        .get("screenId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let lounge_token = screen
        .get("loungeToken")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let name = screen
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("Smart TV")
        .trim()
        .to_string();
    if screen_id.is_empty() || lounge_token.is_empty() {
        return Err("YouTube pairing code expired or invalid".to_string());
    }
    Ok(TvDeviceConfig {
        id: format!("tv_{}", screen_id.chars().take(12).collect::<String>()),
        name: if name.is_empty() {
            "Smart TV".to_string()
        } else {
            name
        },
        screen_id,
        lounge_token,
        lounge_token_updated_at: now_u64(),
        enabled: true,
    })
}

async fn refresh_lounge_token(screen_id: &str) -> Result<String, String> {
    let url = format!("{YT_LOUNGE_BASE}/pairing/get_lounge_token_batch");
    let (http_code, body) = run_curl_post_form(&url, &[("screen_ids", screen_id)], 10).await?;
    if http_code != 200 {
        return Err(format!("Failed to refresh lounge token (HTTP {http_code})"));
    }
    let val: Value =
        serde_json::from_str(&body).map_err(|e| format!("Invalid lounge token response: {e}"))?;
    let token = val
        .get("screens")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|s| s.get("loungeToken"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if token.is_empty() {
        return Err("No lounge token returned for screen_id".to_string());
    }
    Ok(token)
}

async fn check_screen_online(lounge_token: &str) -> bool {
    let url = format!("{YT_LOUNGE_BASE}/pairing/get_screen_availability");
    let Ok((200, body)) = run_curl_post_form(&url, &[("lounge_token", lounge_token)], 6).await
    else {
        return false;
    };
    let Ok(val) = serde_json::from_str::<Value>(&body) else {
        return false;
    };
    val.get("screens")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|s| s.get("status"))
        .and_then(Value::as_str)
        .is_some_and(|st| st.eq_ignore_ascii_case("online"))
}

#[derive(Debug, Clone)]
struct LoungeSession {
    lounge_token: String,
    device_id: String,
    sid: String,
    gsessionid: String,
    last_event_id: i64,
    command_offset: u64,
}

const INITIAL_LOUNGE_COMMAND_RID: u64 = 2;

async fn connect_lounge_session(
    lounge_token: &str,
    device_id: &str,
) -> Result<LoungeSession, (u16, String)> {
    let url = format!("{YT_LOUNGE_BASE}/bc/bind?RID=1&VER=8&CVER=1&auth_failure_option=send_error");
    let (code, body) = run_curl_post_form(
        &url,
        &[
            ("app", "youtube-desktop"),
            ("mdx-version", "3"),
            ("name", "Tachyon TV"),
            ("id", device_id),
            ("device", "REMOTE_CONTROL"),
            ("capabilities", "que,dsdtr,atp,vsp"),
            ("magnaKey", "cloudPairedDevice"),
            ("ui", "false"),
            ("theme", "cl"),
            ("loungeIdToken", lounge_token),
        ],
        12,
    )
    .await
    .map_err(|e| (0, e))?;

    if code != 200 {
        return Err((code, format!("Lounge connect returned HTTP {code}")));
    }

    let mut session = LoungeSession {
        lounge_token: lounge_token.to_string(),
        device_id: device_id.to_string(),
        sid: String::new(),
        gsessionid: String::new(),
        last_event_id: 0,
        command_offset: INITIAL_LOUNGE_COMMAND_RID,
    };

    let mut parser = BrowserChannelParser::default();
    for line in body.lines() {
        for batch in parser.push_line(line) {
            for ev in batch {
                let Some(arr) = ev.as_array() else {
                    continue;
                };
                if let Some(id) = arr.first().and_then(Value::as_i64) {
                    session.last_event_id = id;
                }
                let Some(payload) = arr.get(1).and_then(Value::as_array) else {
                    continue;
                };
                let ev_type = payload.first().and_then(Value::as_str).unwrap_or("");
                match ev_type {
                    "c" => {
                        if let Some(s) = payload.get(1).and_then(Value::as_str) {
                            session.sid = s.to_string();
                        }
                    }
                    "S" => {
                        if let Some(s) = payload.get(1).and_then(Value::as_str) {
                            session.gsessionid = s.to_string();
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    if session.sid.is_empty() || session.gsessionid.is_empty() {
        return Err((
            code,
            "Lounge connect did not return SID/gsessionid".to_string(),
        ));
    }
    Ok(session)
}

async fn send_lounge_command(
    session: &mut LoungeSession,
    sc: &str,
    extra: &[(&str, &str)],
) -> Result<(), String> {
    let rid = session.command_offset;
    session.command_offset = session.command_offset.saturating_add(1);
    let aid_str = session.last_event_id.to_string();
    let rid_str = rid.to_string();
    // The bind request used RID 1; the first queued command has offset 1.
    let offset = rid - 1;

    let url = format!(
        "{YT_LOUNGE_BASE}/bc/bind?device=REMOTE_CONTROL&id={}&name={}&app=youtube-desktop&mdx-version=3&loungeIdToken={}&VER=8&v=2&SID={}&AID={}&gsessionid={}&CVER=1&RID={}&auth_failure_option=send_error",
        url_encode_component(&session.device_id),
        url_encode_component("Tachyon TV"),
        url_encode_component(&session.lounge_token),
        url_encode_component(&session.sid),
        url_encode_component(&aid_str),
        url_encode_component(&session.gsessionid),
        url_encode_component(&rid_str),
    );

    let mut form: Vec<(String, String)> = vec![
        ("count".to_string(), "1".to_string()),
        ("ofs".to_string(), offset.to_string()),
        ("req0__sc".to_string(), sc.to_string()),
    ];
    for (k, v) in extra {
        form.push((format!("req0_{k}"), (*v).to_string()));
    }
    let refs: Vec<(&str, &str)> = form.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, _) = run_curl_post_form(&url, &refs, 8).await?;
    if code == 200 {
        Ok(())
    } else {
        Err(format!("Command {sc} failed with HTTP {code}"))
    }
}

async fn fetch_segments_cached(
    video_id: &str,
    categories: &[String],
) -> Result<Vec<SkipSegment>, String> {
    let vid = video_id.trim();
    if vid.is_empty() {
        return Ok(Vec::new());
    }
    let cache_key = format!("{}:{}", vid, categories.join(","));
    let now = now_u64();
    {
        let st = service_state().read().await;
        if let Some(hit) = st.segment_cache.get(&cache_key)
            && now.saturating_sub(hit.fetched_at) < SEGMENT_CACHE_TTL_SECS
        {
            return Ok(hit.segments.clone());
        }
    }

    let prefix = video_id_sha256_prefix4(vid);
    let cats_json =
        serde_json::to_string(categories).unwrap_or_else(|_| "[\"sponsor\"]".to_string());
    let actions_json = "[\"skip\",\"mute\"]";
    let url = format!(
        "{SPONSORBLOCK_API_BASE}/{prefix}?categories={}&actionTypes={}",
        url_encode_component(&cats_json),
        url_encode_component(actions_json),
    );
    let segments = match run_curl_get(&url, false, 8).await {
        Ok((200, body)) => parse_sponsorblock_segments(&body, vid),
        Ok((404, _)) => Vec::new(),
        Ok((code, _)) => {
            return Err(format!("SponsorBlock API returned HTTP {code}"));
        }
        Err(err) => {
            return Err(format!("SponsorBlock request failed: {err}"));
        }
    };

    let mut st = service_state().write().await;
    if st.segment_cache.len() >= SEGMENT_CACHE_CAP {
        st.segment_cache.clear();
    }
    st.segment_cache.insert(
        cache_key,
        CachedSegments {
            fetched_at: now,
            segments: segments.clone(),
        },
    );
    Ok(segments)
}

#[derive(Debug)]
struct PendingSeek {
    target: f64,
    from: f64,
    uuid: String,
    started: Instant,
    requested_position: bool,
}

#[derive(Debug, Default)]
struct PlaybackTracker {
    video_id: String,
    channel_name: String,
    base_time: f64,
    last_sync: Option<Instant>,
    is_playing: bool,
    ad_playing: bool,
    ad_skippable: bool,
    saved_volume: u8,
    muted_by_us: bool,
    mute_segment_end: Option<f64>,
    segments: Vec<SkipSegment>,
    skipped_uuids: HashSet<String>,
    pending_seek: Option<PendingSeek>,
    seek_attempts: HashMap<u64, u8>,
    last_skip_ad_at: Option<Instant>,
    ad_skip_attempts: u8,
    pending_segment_fetch: bool,
    segment_fetch_retry_at: Option<Instant>,
}

fn lounge_state_is_playing(st_code: &str, video_id: &str, prev_playing: bool) -> bool {
    match st_code.trim() {
        "1" => true,
        "2" | "0" | "-1" | "5" => false,
        "3" => prev_playing || !video_id.trim().is_empty(),
        "" => !video_id.trim().is_empty(),
        _ => prev_playing,
    }
}

impl PlaybackTracker {
    fn confirm_seek(&mut self, position: f64) -> bool {
        let Some(seek) = &self.pending_seek else {
            return false;
        };
        let elapsed = seek.started.elapsed().as_secs_f64();
        // A position the player could have reached without seeking is not an acknowledgement.
        if self.ad_playing
            || !position.is_finite()
            || position < seek.target - 0.75
            || position > seek.target + elapsed + 2.0
            || position <= seek.from + elapsed + 0.5
        {
            return false;
        }
        if !seek.uuid.is_empty() {
            self.skipped_uuids.insert(seek.uuid.clone());
        }
        self.pending_seek = None;
        true
    }

    fn current_pos(&self) -> f64 {
        if self.is_playing
            && let Some(sync) = self.last_sync
        {
            return self.base_time + sync.elapsed().as_secs_f64();
        }
        self.base_time
    }
}

async fn run_single_device_loop(
    device_cfg: TvDeviceConfig,
    device_id_seed: String,
    state_path: PathBuf,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let mut cfg = device_cfg;
    let mut backoff_secs = 5u64;

    {
        let mut st = service_state().write().await;
        st.runtimes.insert(
            cfg.id.clone(),
            TvDeviceRuntime {
                id: cfg.id.clone(),
                name: cfg.name.clone(),
                screen_id: cfg.screen_id.clone(),
                enabled: cfg.enabled,
                playback_state: "connecting".to_string(),
                ..Default::default()
            },
        );
    }

    loop {
        if *shutdown_rx.borrow() {
            break;
        }

        if cfg.lounge_token.trim().is_empty()
            || now_u64().saturating_sub(cfg.lounge_token_updated_at) > 7 * 86400
        {
            match refresh_lounge_token(&cfg.screen_id).await {
                Ok(tok) => {
                    cfg.lounge_token = tok.clone();
                    cfg.lounge_token_updated_at = now_u64();
                    let mut st = service_state().write().await;
                    if let Some(d) = st.settings.devices.iter_mut().find(|d| d.id == cfg.id) {
                        d.lounge_token = tok;
                        d.lounge_token_updated_at = cfg.lounge_token_updated_at;
                    }
                    let _ = save_tv_skip_settings(&state_path, &st.settings);
                }
                Err(e) => {
                    update_runtime_error(&cfg.id, false, false, "offline", &e).await;
                    tokio::select! {
                        _ = shutdown_rx.changed() => break,
                        _ = tokio::time::sleep(Duration::from_secs(backoff_secs)) => {}
                    }
                    backoff_secs = (backoff_secs * 2).min(60);
                    continue;
                }
            }
        }

        if !check_screen_online(&cfg.lounge_token).await {
            update_runtime_error(&cfg.id, false, false, "offline", "").await;
            tokio::select! {
                _ = shutdown_rx.changed() => break,
                _ = tokio::time::sleep(Duration::from_secs(15)) => {}
            }
            continue;
        }

        let mut session = match connect_lounge_session(&cfg.lounge_token, &device_id_seed).await {
            Ok(s) => s,
            Err((code, msg)) => {
                if code == 401
                    && let Ok(fresh) = refresh_lounge_token(&cfg.screen_id).await
                {
                    cfg.lounge_token = fresh;
                    cfg.lounge_token_updated_at = now_u64();
                }
                update_runtime_error(&cfg.id, false, false, "offline", &msg).await;
                tokio::select! {
                    _ = shutdown_rx.changed() => break,
                    _ = tokio::time::sleep(Duration::from_secs(backoff_secs)) => {}
                }
                backoff_secs = (backoff_secs * 2).min(60);
                continue;
            }
        };

        backoff_secs = 5;

        {
            let mut st = service_state().write().await;
            if let Some(rt) = st.runtimes.get_mut(&cfg.id) {
                rt.online = true;
                rt.connected = true;
                rt.playback_state = "idle".to_string();
                rt.last_error.clear();
            }
        }

        let aid_str = session.last_event_id.to_string();
        let sub_url = format!(
            "{YT_LOUNGE_BASE}/bc/bind?device=REMOTE_CONTROL&id={}&name={}&app=youtube-desktop&mdx-version=3&loungeIdToken={}&VER=8&v=2&SID={}&AID={}&gsessionid={}&CVER=1&RID=rpc&CI=0&TYPE=xmlhttp",
            url_encode_component(&session.device_id),
            url_encode_component("Tachyon TV"),
            url_encode_component(&session.lounge_token),
            url_encode_component(&session.sid),
            url_encode_component(&aid_str),
            url_encode_component(&session.gsessionid),
        );

        let (proxy_opt, prefer_proxy) = current_curl_proxy_routes().await;
        let mut sub_cmd = Command::new("curl");
        sub_cmd.args([
            "-sS",
            "-N",
            "--http1.1",
            "--connect-timeout",
            "15",
            "--max-time",
            "600",
        ]);
        if prefer_proxy && let Some(ref proxy_url) = proxy_opt {
            sub_cmd.arg("--proxy").arg(proxy_url);
        }
        let Ok(mut child) = sub_cmd
            .arg(&sub_url)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
        else {
            update_runtime_error(
                &cfg.id,
                true,
                false,
                "offline",
                "Failed to start curl stream",
            )
            .await;
            tokio::select! {
                _ = shutdown_rx.changed() => break,
                _ = tokio::time::sleep(Duration::from_secs(10)) => {}
            }
            continue;
        };

        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill().await;
            continue;
        };
        let mut reader = BufReader::new(stdout).lines();
        let mut parser = BrowserChannelParser::default();
        let mut tracker = PlaybackTracker {
            saved_volume: 50,
            ..Default::default()
        };
        let mut tick = tokio::time::interval(Duration::from_millis(450));
        tick.tick().await;
        let mut initial_now_playing_sent = false;
        let mut last_now_playing_poll = Instant::now();

        let mut disconnected_cleanly = false;
        loop {
            tokio::select! {
                _ = shutdown_rx.changed() => {
                    let _ = child.kill().await;
                    break;
                }
                line_res = reader.next_line() => {
                    let Ok(Some(line)) = line_res else {
                        break;
                    };
                    for batch in parser.push_line(&line) {
                        for ev in batch {
                            let Some(arr) = ev.as_array() else { continue; };
                            if let Some(id) = arr.first().and_then(Value::as_i64) {
                                session.last_event_id = id;
                            }
                            let Some(payload) = arr.get(1).and_then(Value::as_array) else { continue; };
                            let ev_type = payload.first().and_then(Value::as_str).unwrap_or("");
                            let data = payload.get(1);
                            if ev_type == "loungeScreenDisconnected" {
                                disconnected_cleanly = true;
                                break;
                            }
                            handle_lounge_event(&cfg.id, ev_type, data, &mut tracker).await;
                        }
                        if disconnected_cleanly {
                            break;
                        }
                    }
                    if disconnected_cleanly {
                        let _ = child.kill().await;
                        break;
                    }
                    if tracker.pending_segment_fetch {
                        tracker.pending_segment_fetch = false;
                        load_segments_for_tracker(&cfg.id, &mut tracker).await;
                    }
                }
                _ = tick.tick() => {
                    if *shutdown_rx.borrow() {
                        let _ = child.kill().await;
                        break;
                    }
                    if !initial_now_playing_sent {
                        initial_now_playing_sent = true;
                        last_now_playing_poll = Instant::now();
                        let _ = send_lounge_command(&mut session, "getNowPlaying", &[]).await;
                    } else if tracker.video_id.is_empty()
                        && last_now_playing_poll.elapsed() >= Duration::from_secs(15)
                    {
                        last_now_playing_poll = Instant::now();
                        let _ = send_lounge_command(&mut session, "getNowPlaying", &[]).await;
                    }
                    if let Some(retry_at) = tracker.segment_fetch_retry_at
                        && Instant::now() >= retry_at
                        && !tracker.video_id.is_empty()
                        && tracker.segments.is_empty()
                    {
                        load_segments_for_tracker(&cfg.id, &mut tracker).await;
                    }
                    process_playback_tick(&cfg.id, &mut session, &mut tracker).await;
                }
            }
        }
    }

    let mut st = service_state().write().await;
    if let Some(rt) = st.runtimes.get_mut(&cfg.id) {
        rt.connected = false;
        rt.online = false;
        rt.playback_state = "stopped".to_string();
    }
}

async fn load_segments_for_tracker(dev_id: &str, tracker: &mut PlaybackTracker) {
    let cats = { service_state().read().await.settings.categories.clone() };
    match fetch_segments_cached(&tracker.video_id, &cats).await {
        Ok(segs) => {
            tracker.segments = segs;
            tracker.segment_fetch_retry_at = None;
            let seg_len = tracker.segments.len();
            let mut st = service_state().write().await;
            if let Some(rt) = st.runtimes.get_mut(dev_id) {
                rt.loaded_segments = seg_len;
                rt.last_error.clear();
            }
        }
        Err(err) => {
            tracker.segments.clear();
            tracker.segment_fetch_retry_at = Some(Instant::now() + Duration::from_secs(15));
            let mut st = service_state().write().await;
            if let Some(rt) = st.runtimes.get_mut(dev_id) {
                rt.loaded_segments = 0;
                rt.last_error = err;
            }
        }
    }
}

async fn update_runtime_error(id: &str, online: bool, connected: bool, state_str: &str, err: &str) {
    let mut st = service_state().write().await;
    if let Some(rt) = st.runtimes.get_mut(id) {
        rt.online = online;
        rt.connected = connected;
        rt.playback_state = state_str.to_string();
        rt.last_error = err.to_string();
    }
}

async fn handle_lounge_event(
    dev_id: &str,
    ev_type: &str,
    data: Option<&Value>,
    tracker: &mut PlaybackTracker,
) {
    let Some(obj) = data else {
        return;
    };
    match ev_type {
        "nowPlaying" => {
            let vid = obj
                .get("videoId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let cur_time = obj
                .get("currentTime")
                .and_then(|v| {
                    v.as_f64()
                        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                })
                .filter(|t| t.is_finite());
            let st_code = obj
                .get("state")
                .and_then(|v| {
                    v.as_str()
                        .map(str::to_string)
                        .or_else(|| v.as_i64().map(|n| n.to_string()))
                })
                .unwrap_or_default();
            let channel = obj
                .get("author")
                .or_else(|| obj.get("channelName"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();

            if vid != tracker.video_id {
                tracker.video_id = vid.clone();
                tracker.channel_name = channel.clone();
                tracker.skipped_uuids.clear();
                tracker.pending_seek = None;
                tracker.seek_attempts.clear();
                tracker.segments.clear();
                tracker.mute_segment_end = None;
                tracker.segment_fetch_retry_at = None;
                tracker.pending_segment_fetch = !vid.is_empty();
                tracker.base_time = 0.0;
                tracker.last_sync = Some(Instant::now());
            } else if !channel.is_empty() {
                tracker.channel_name = channel;
            }
            if let Some(t) = cur_time {
                tracker.base_time = t;
                tracker.last_sync = Some(Instant::now());
            }
            tracker.is_playing = lounge_state_is_playing(&st_code, &vid, tracker.is_playing);
            tracker.ad_playing = false;
            tracker.ad_skippable = false;
            let seek_confirmed = cur_time.is_some_and(|t| tracker.confirm_seek(t));

            let mut st = service_state().write().await;
            if let Some(rt) = st.runtimes.get_mut(dev_id) {
                rt.video_id = tracker.video_id.clone();
                rt.channel_name = tracker.channel_name.clone();
                rt.current_time_secs = tracker.base_time;
                rt.ad_playing = false;
                if tracker.pending_segment_fetch || tracker.video_id.is_empty() {
                    rt.loaded_segments = 0;
                }
                if seek_confirmed {
                    rt.skipped_segments = rt.skipped_segments.saturating_add(1);
                    rt.last_error.clear();
                }
                rt.playback_state = match st_code.as_str() {
                    "1" => "playing".to_string(),
                    "2" => "paused".to_string(),
                    "3" => "buffering".to_string(),
                    "" if tracker.is_playing => "playing".to_string(),
                    _ => "idle".to_string(),
                };
            }
        }
        "onStateChange" => {
            let cur_time = obj.get("currentTime").and_then(|v| {
                v.as_f64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            });
            let st_code = obj
                .get("state")
                .and_then(|v| {
                    v.as_str()
                        .map(str::to_string)
                        .or_else(|| v.as_i64().map(|n| n.to_string()))
                })
                .unwrap_or_default();
            tracker.base_time = cur_time
                .filter(|t| t.is_finite())
                .unwrap_or_else(|| tracker.current_pos());
            tracker.last_sync = Some(Instant::now());
            tracker.is_playing =
                lounge_state_is_playing(&st_code, &tracker.video_id, tracker.is_playing);
            let seek_confirmed = cur_time.is_some_and(|t| tracker.confirm_seek(t));

            let mut st = service_state().write().await;
            if let Some(rt) = st.runtimes.get_mut(dev_id) {
                rt.current_time_secs = tracker.base_time;
                if seek_confirmed {
                    rt.skipped_segments = rt.skipped_segments.saturating_add(1);
                    rt.last_error.clear();
                }
                if !tracker.ad_playing {
                    rt.playback_state = match st_code.as_str() {
                        "1" => "playing".to_string(),
                        "2" => "paused".to_string(),
                        "3" => "buffering".to_string(),
                        _ => rt.playback_state.clone(),
                    };
                }
            }
        }
        "adPlaying" | "onAdStateChange" => {
            let ad_state = obj
                .get("adState")
                .and_then(|v| {
                    v.as_str()
                        .map(str::to_string)
                        .or_else(|| v.as_i64().map(|n| n.to_string()))
                })
                .unwrap_or_default();
            let has_ad_vid = obj
                .get("adVideoId")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty());
            let active =
                ad_state == "1" || ad_state == "3" || (ev_type == "adPlaying" && has_ad_vid);
            let skippable = obj
                .get("isSkipEnabled")
                .and_then(|v| v.as_bool().or_else(|| v.as_str().map(|s| s == "true")))
                .unwrap_or(false)
                || obj.get("adNextParams").is_some()
                || obj
                    .get("hasNext")
                    .and_then(|v| v.as_bool().or_else(|| v.as_str().map(|s| s == "true")))
                    .unwrap_or(false);
            if !tracker.ad_playing && active {
                tracker.ad_skip_attempts = 0;
                tracker.last_skip_ad_at = None;
            }
            tracker.ad_playing = active;
            tracker.ad_skippable = skippable || active;

            let mut st = service_state().write().await;
            if let Some(rt) = st.runtimes.get_mut(dev_id) {
                rt.ad_playing = active;
                if active {
                    rt.playback_state = "ad".to_string();
                }
            }
        }
        "onVolumeChanged" => {
            let muted = obj
                .get("muted")
                .and_then(|v| v.as_bool().or_else(|| v.as_str().map(|s| s == "true")))
                .unwrap_or(false);
            if let Some(vol) = obj.get("volume").and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            }) && !tracker.muted_by_us
                && !muted
                && vol > 0
            {
                tracker.saved_volume = vol.min(100) as u8;
            }
        }
        _ => {}
    }
}

async fn process_playback_tick(
    dev_id: &str,
    session: &mut LoungeSession,
    tracker: &mut PlaybackTracker,
) {
    let settings = { service_state().read().await.settings.clone() };
    let pos = tracker.current_pos();

    if tracker.ad_playing {
        if settings.mute_ads && !tracker.muted_by_us {
            let _ = send_lounge_command(session, "setVolume", &[("volume", "0")]).await;
            tracker.muted_by_us = true;
            let mut st = service_state().write().await;
            if let Some(rt) = st.runtimes.get_mut(dev_id) {
                rt.muted_by_us = true;
                rt.muted_ads = rt.muted_ads.saturating_add(1);
            }
        }
        if settings.skip_ads
            && tracker.ad_skippable
            && tracker.ad_skip_attempts < 5
            && tracker
                .last_skip_ad_at
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(1500))
        {
            tracker.last_skip_ad_at = Some(Instant::now());
            tracker.ad_skip_attempts = tracker.ad_skip_attempts.saturating_add(1);
            if send_lounge_command(session, "skipAd", &[]).await.is_ok()
                && tracker.ad_skip_attempts == 1
            {
                let mut st = service_state().write().await;
                if let Some(rt) = st.runtimes.get_mut(dev_id) {
                    rt.skipped_ads = rt.skipped_ads.saturating_add(1);
                }
            }
        }
        return;
    }

    if tracker.muted_by_us && tracker.mute_segment_end.is_none() {
        let vol_str = tracker.saved_volume.max(10).to_string();
        let _ = send_lounge_command(session, "setVolume", &[("volume", &vol_str)]).await;
        tracker.muted_by_us = false;
        let mut st = service_state().write().await;
        if let Some(rt) = st.runtimes.get_mut(dev_id) {
            rt.muted_by_us = false;
        }
    }

    {
        let mut st = service_state().write().await;
        if let Some(rt) = st.runtimes.get_mut(dev_id) {
            rt.current_time_secs = pos;
        }
    }

    if let Some(seek) = &mut tracker.pending_seek {
        if seek.started.elapsed() >= Duration::from_secs(8) {
            tracker.pending_seek = None;
            if let Some(rt) = service_state().write().await.runtimes.get_mut(dev_id) {
                rt.last_error = "YouTube did not confirm the requested seek".to_string();
            }
        } else {
            if !seek.requested_position && seek.started.elapsed() >= Duration::from_secs(2) {
                seek.requested_position = true;
                let _ = send_lounge_command(session, "getNowPlaying", &[]).await;
            }
            return;
        }
    }

    if !tracker.is_playing || tracker.video_id.is_empty() || tracker.segments.is_empty() {
        return;
    }

    match evaluate_segment_action(
        pos,
        &tracker.segments,
        &tracker.skipped_uuids,
        tracker.mute_segment_end,
        &tracker.channel_name,
        &settings,
    ) {
        SegmentDecision::None => {}
        SegmentDecision::SeekTo(end_secs, uuid) => {
            let attempts = tracker.seek_attempts.entry(end_secs.to_bits()).or_default();
            if *attempts >= 2 {
                return;
            }
            *attempts += 1;
            let new_time = format!("{end_secs:.2}");
            let started = Instant::now();
            match send_lounge_command(session, "seekTo", &[("newTime", &new_time)]).await {
                Ok(()) => {
                    tracker.pending_seek = Some(PendingSeek {
                        target: end_secs,
                        from: pos,
                        uuid,
                        started,
                        requested_position: false,
                    });
                }
                Err(err) => {
                    if let Some(rt) = service_state().write().await.runtimes.get_mut(dev_id) {
                        rt.last_error = err;
                    }
                }
            }
        }
        SegmentDecision::MuteUntil(end_secs) => {
            if send_lounge_command(session, "setVolume", &[("volume", "0")])
                .await
                .is_ok()
            {
                tracker.muted_by_us = true;
                tracker.mute_segment_end = Some(end_secs);
                let mut st = service_state().write().await;
                if let Some(rt) = st.runtimes.get_mut(dev_id) {
                    rt.muted_by_us = true;
                }
            }
        }
        SegmentDecision::UnmuteAfterMuteSegment => {
            let vol_str = tracker.saved_volume.max(10).to_string();
            let _ = send_lounge_command(session, "setVolume", &[("volume", &vol_str)]).await;
            tracker.muted_by_us = false;
            tracker.mute_segment_end = None;
            let mut st = service_state().write().await;
            if let Some(rt) = st.runtimes.get_mut(dev_id) {
                rt.muted_by_us = false;
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn set_udp_multicast_if_v4(sock: &UdpSocket, iface_ip: Ipv4Addr) {
    use std::os::fd::AsRawFd;

    const IPPROTO_IP: i32 = 0;
    const IP_MULTICAST_IF: i32 = 32;

    #[repr(C)]
    struct InAddr {
        s_addr: u32,
    }

    unsafe extern "C" {
        fn setsockopt(
            sockfd: i32,
            level: i32,
            optname: i32,
            optval: *const core::ffi::c_void,
            optlen: u32,
        ) -> i32;
    }

    if iface_ip.is_unspecified() {
        return;
    }
    let addr = InAddr {
        s_addr: u32::from_ne_bytes(iface_ip.octets()),
    };
    unsafe {
        let _ = setsockopt(
            sock.as_raw_fd(),
            IPPROTO_IP,
            IP_MULTICAST_IF,
            (&raw const addr).cast::<core::ffi::c_void>(),
            core::mem::size_of::<InAddr>() as u32,
        );
    }
}

#[cfg(not(target_os = "linux"))]
fn set_udp_multicast_if_v4(_sock: &UdpSocket, _iface_ip: Ipv4Addr) {}

fn extract_url_host_port_path(url: &str) -> Option<(String, u16, String)> {
    let rest = url.strip_prefix("http://")?;
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let authority = authority.trim();
    if authority.is_empty() {
        return None;
    }
    let (host, port) = if let Some(after_open) = authority.strip_prefix('[') {
        let close = after_open.find(']')?;
        let h = &after_open[..close];
        let rem = &after_open[close + 1..];
        let p = rem
            .strip_prefix(':')
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(80);
        (h.to_string(), p)
    } else if let Some((h, p_str)) = authority.rsplit_once(':') {
        let p = p_str.parse::<u16>().ok()?;
        (h.to_string(), p)
    } else {
        (authority.to_string(), 80)
    };
    if host.is_empty() {
        return None;
    }
    Some((host, port, path.to_string()))
}

fn extract_ip_from_http_url(url: &str) -> String {
    extract_url_host_port_path(url)
        .map(|(h, _, _)| h)
        .unwrap_or_default()
}

pub fn resolve_dial_app_url(base_url: &str, app_url_header: &str) -> Option<String> {
    let hdr = app_url_header.trim();
    if hdr.is_empty() {
        return None;
    }
    if hdr.starts_with("http://") || hdr.starts_with("https://") {
        return Some(hdr.trim_end_matches('/').to_string());
    }
    let (host, port, _) = extract_url_host_port_path(base_url)?;
    let origin = if port == 80 {
        format!("http://{host}")
    } else {
        format!("http://{host}:{port}")
    };
    if hdr.starts_with('/') {
        Some(format!("{origin}{}", hdr.trim_end_matches('/')))
    } else {
        Some(format!("{origin}/{}", hdr.trim_end_matches('/')))
    }
}

fn dechunk_http_body(raw: &str) -> String {
    let mut out = String::new();
    let mut rem = raw;
    while let Some((size_line, after_size)) =
        rem.split_once("\r\n").or_else(|| rem.split_once('\n'))
    {
        let hex_part = size_line.split(';').next().unwrap_or("").trim();
        let Ok(size) = usize::from_str_radix(hex_part, 16) else {
            return raw.to_string();
        };
        if size == 0 {
            break;
        }
        if after_size.len() < size {
            out.push_str(after_size);
            break;
        }
        out.push_str(&after_size[..size]);
        rem = after_size[size..]
            .strip_prefix("\r\n")
            .or_else(|| after_size[size..].strip_prefix('\n'))
            .unwrap_or(&after_size[size..]);
    }
    out
}

async fn lan_http_get(url: &str, connect_ms: u64, total_ms: u64) -> Option<(u16, String, String)> {
    let (host, port, path) = extract_url_host_port_path(url)?;
    let host_hdr = if port == 80 {
        host.clone()
    } else {
        format!("{host}:{port}")
    };
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {host_hdr}\r\nUser-Agent: TachyonTV/1.0\r\nAccept: application/xml, text/xml, */*\r\nConnection: close\r\n\r\n"
    );

    let io_res = tokio::time::timeout(Duration::from_millis(total_ms), async {
        let mut stream = tokio::time::timeout(
            Duration::from_millis(connect_ms),
            TcpStream::connect((host.as_str(), port)),
        )
        .await
        .ok()?
        .ok()?;
        stream.write_all(req.as_bytes()).await.ok()?;
        stream.shutdown().await.ok();

        let mut buf = Vec::with_capacity(4096);
        let mut chunk = [0u8; 2048];
        while buf.len() < 262_144 {
            match stream.read(&mut chunk).await {
                Ok(0) => break,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
                Err(_) => break,
            }
        }
        Some(buf)
    })
    .await
    .ok()??;

    let raw = String::from_utf8_lossy(&io_res);
    let (headers_part, body_raw) = raw
        .split_once("\r\n\r\n")
        .or_else(|| raw.split_once("\n\n"))?;
    let status_line = headers_part.lines().next().unwrap_or("");
    let status_code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    if status_code == 0 {
        return None;
    }
    let body = if extract_http_header_ci(headers_part, "transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"))
    {
        dechunk_http_body(body_raw)
    } else {
        body_raw.to_string()
    };
    Some((status_code, headers_part.to_string(), body))
}

pub fn build_mdns_ptr_query(service: &str, unicast_response: bool) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(64);
    // Header: ID=0, Flags=0, QDCOUNT=1, ANCOUNT=0, NSCOUNT=0, ARCOUNT=0
    pkt.extend_from_slice(&[0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    for label in service.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 {
            continue;
        }
        pkt.push(label.len() as u8);
        pkt.extend_from_slice(label.as_bytes());
    }
    pkt.push(0);
    // QTYPE = PTR (12)
    pkt.extend_from_slice(&12u16.to_be_bytes());
    // QCLASS = IN (1) with optional QU bit (0x8000)
    let qclass: u16 = if unicast_response { 0x8001 } else { 0x0001 };
    pkt.extend_from_slice(&qclass.to_be_bytes());
    pkt
}

fn read_dns_name(pkt: &[u8], offset: &mut usize) -> Option<String> {
    let mut labels: Vec<String> = Vec::new();
    let mut cur = *offset;
    let mut jumped = false;
    let mut jumps = 0usize;

    loop {
        if cur >= pkt.len() || jumps > 16 {
            return None;
        }
        let len = pkt[cur];
        if len == 0 {
            if !jumped {
                *offset = cur + 1;
            }
            break;
        }
        if (len & 0xC0) == 0xC0 {
            if cur + 1 >= pkt.len() {
                return None;
            }
            let ptr = (usize::from(len & 0x3F) << 8) | usize::from(pkt[cur + 1]);
            if !jumped {
                *offset = cur + 2;
                jumped = true;
            }
            cur = ptr;
            jumps += 1;
            continue;
        }
        if (len & 0xC0) != 0 {
            return None;
        }
        let start = cur + 1;
        let end = start + usize::from(len);
        if end > pkt.len() {
            return None;
        }
        labels.push(String::from_utf8_lossy(&pkt[start..end]).to_string());
        cur = end;
        if !jumped {
            *offset = end;
        }
    }

    Some(labels.join("."))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MdnsDeviceHint {
    pub ip: Ipv4Addr,
    pub name: Option<String>,
    pub port: u16,
}

pub fn parse_mdns_response(pkt: &[u8]) -> Vec<MdnsDeviceHint> {
    if pkt.len() < 12 {
        return Vec::new();
    }
    let flags = u16::from_be_bytes([pkt[2], pkt[3]]);
    if (flags & 0x8000) == 0 {
        return Vec::new();
    }
    let qdcount = usize::from(u16::from_be_bytes([pkt[4], pkt[5]]));
    let ancount = usize::from(u16::from_be_bytes([pkt[6], pkt[7]]));
    let nscount = usize::from(u16::from_be_bytes([pkt[8], pkt[9]]));
    let arcount = usize::from(u16::from_be_bytes([pkt[10], pkt[11]]));

    let mut off = 12usize;
    for _ in 0..qdcount {
        if read_dns_name(pkt, &mut off).is_none() || off + 4 > pkt.len() {
            return Vec::new();
        }
        off += 4;
    }

    let mut host_ips: HashMap<String, Ipv4Addr> = HashMap::new();
    let mut srvs: Vec<(String, String, u16)> = Vec::new();
    let mut txt_names: HashMap<String, String> = HashMap::new();

    for _ in 0..(ancount + nscount + arcount) {
        let Some(rr_name) = read_dns_name(pkt, &mut off) else {
            break;
        };
        if off + 10 > pkt.len() {
            break;
        }
        let rr_type = u16::from_be_bytes([pkt[off], pkt[off + 1]]);
        let rdlen = usize::from(u16::from_be_bytes([pkt[off + 8], pkt[off + 9]]));
        off += 10;
        if off + rdlen > pkt.len() {
            break;
        }
        let rdata_start = off;
        let rdata_end = off + rdlen;
        let name_key = rr_name.to_ascii_lowercase();

        match rr_type {
            // A record
            1 if rdlen == 4 => {
                let ip = Ipv4Addr::new(
                    pkt[rdata_start],
                    pkt[rdata_start + 1],
                    pkt[rdata_start + 2],
                    pkt[rdata_start + 3],
                );
                if !ip.is_loopback() && !ip.is_unspecified() && !ip.is_link_local() {
                    host_ips.entry(name_key).or_insert(ip);
                }
            }
            // SRV record
            33 if rdlen >= 6 => {
                let port = u16::from_be_bytes([pkt[rdata_start + 4], pkt[rdata_start + 5]]);
                let mut tgt_off = rdata_start + 6;
                if let Some(target) = read_dns_name(pkt, &mut tgt_off) {
                    srvs.push((name_key, target.to_ascii_lowercase(), port));
                }
            }
            // TXT record
            16 => {
                let mut pos = rdata_start;
                let mut fn_val: Option<String> = None;
                let mut md_val: Option<String> = None;
                while pos < rdata_end {
                    let slen = usize::from(pkt[pos]);
                    pos += 1;
                    if pos + slen > rdata_end {
                        break;
                    }
                    let kv = String::from_utf8_lossy(&pkt[pos..pos + slen]);
                    if let Some(v) = kv.strip_prefix("fn=") {
                        let t = v.trim();
                        if !t.is_empty() {
                            fn_val = Some(t.to_string());
                        }
                    } else if let Some(v) = kv.strip_prefix("md=") {
                        let t = v.trim();
                        if !t.is_empty() {
                            md_val = Some(t.to_string());
                        }
                    }
                    pos += slen;
                }
                if let Some(friendly) = fn_val.or(md_val) {
                    txt_names.insert(name_key, friendly);
                }
            }
            _ => {}
        }
        off = rdata_end;
    }

    let mut out = Vec::new();
    let mut seen_ips = HashSet::new();
    for (inst, target, srv_port) in srvs {
        if let Some(&ip) = host_ips.get(&target) {
            seen_ips.insert(ip);
            let dial_port = if inst.contains("_dial.") {
                srv_port
            } else {
                8008
            };
            let name = txt_names.get(&inst).cloned().or_else(|| {
                inst.split('.')
                    .next()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
            });
            out.push(MdnsDeviceHint {
                ip,
                name,
                port: dial_port,
            });
        }
    }
    for (_, ip) in host_ips {
        if seen_ips.insert(ip) && !txt_names.is_empty() {
            out.push(MdnsDeviceHint {
                ip,
                name: None,
                port: 8008,
            });
        }
    }
    out
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn is_lan_iface_name(iface: &str) -> bool {
    let lower = iface.trim().trim_end_matches(':').to_ascii_lowercase();
    !(lower.is_empty()
        || lower == "lo"
        || lower.starts_with("tun")
        || lower.starts_with("wg")
        || lower.starts_with("awg")
        || lower.starts_with("wan")
        || lower.starts_with("pppoe")
        || lower.starts_with("docker")
        || lower.starts_with("veth"))
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn parse_proc_net_arp_lan_ips(raw: &str, own_ips: &[Ipv4Addr]) -> Vec<Ipv4Addr> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for line in raw.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 6 {
            continue;
        }
        let Ok(ip) = cols[0].parse::<Ipv4Addr>() else {
            continue;
        };
        let flags = cols[2];
        let dev = cols[5];
        if flags == "0x0"
            || ip.is_loopback()
            || ip.is_unspecified()
            || ip.is_link_local()
            || ip.is_multicast()
            || own_ips.contains(&ip)
            || !is_lan_iface_name(dev)
        {
            continue;
        }
        if seen.insert(ip) {
            out.push(ip);
            if out.len() >= 64 {
                break;
            }
        }
    }
    out
}

#[cfg(target_os = "linux")]
fn discover_lan_neighbor_ips(own_ips: &[Ipv4Addr]) -> Vec<Ipv4Addr> {
    if let Ok(raw) = std::fs::read_to_string("/proc/net/arp") {
        let ips = parse_proc_net_arp_lan_ips(&raw, own_ips);
        if !ips.is_empty() {
            return ips;
        }
    }
    let Ok(out) = crate::net_stack::std_ip_command()
        .args(["-4", "neigh", "show"])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut res = Vec::new();
    let mut seen = HashSet::new();
    for line in text.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        let Some(Ok(ip)) = cols.first().map(|s| s.parse::<Ipv4Addr>()) else {
            continue;
        };
        if line.contains("FAILED")
            || line.contains("INCOMPLETE")
            || ip.is_loopback()
            || ip.is_unspecified()
            || ip.is_link_local()
            || own_ips.contains(&ip)
        {
            continue;
        }
        if let Some(dev_pos) = cols.iter().position(|&t| t == "dev")
            && let Some(dev) = cols.get(dev_pos + 1)
            && !is_lan_iface_name(dev)
        {
            continue;
        }
        if seen.insert(ip) {
            res.push(ip);
            if res.len() >= 64 {
                break;
            }
        }
    }
    res
}

#[cfg(not(target_os = "linux"))]
fn discover_lan_neighbor_ips(_own_ips: &[Ipv4Addr]) -> Vec<Ipv4Addr> {
    Vec::new()
}

#[derive(Debug, Clone)]
struct DialCandidate {
    desc_url: Option<String>,
    direct_yt_url: Option<String>,
    ip: String,
    fallback_name: Option<String>,
    source: &'static str,
}

async fn scan_ssdp_locations(bind_addrs: &[Ipv4Addr]) -> HashSet<String> {
    const SSDP_TARGETS: &[&str] = &[
        "urn:dial-multiscreen-org:service:dial:1",
        "urn:dial-multiscreen-org:device:dial:1",
        "upnp:rootdevice",
        "ssdp:all",
    ];
    let dest = SocketAddr::V4(SocketAddrV4::new(SSDP_MULTICAST_V4, SSDP_PORT));
    let mut locations = HashSet::new();

    for &bind_ip in bind_addrs {
        let Ok(sock) = UdpSocket::bind((bind_ip, 0)).await else {
            continue;
        };
        set_udp_multicast_if_v4(&sock, bind_ip);
        let _ = sock.set_multicast_ttl_v4(2);
        for st in SSDP_TARGETS {
            let pkt = format!(
                "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {st}\r\n\r\n"
            );
            let _ = sock.send_to(pkt.as_bytes(), dest).await;
        }

        let deadline = Instant::now() + Duration::from_millis(1200);
        let mut buf = [0u8; 2048];
        while Instant::now() < deadline {
            let rem = deadline.saturating_duration_since(Instant::now());
            let Ok(Ok((n, _))) = tokio::time::timeout(rem, sock.recv_from(&mut buf)).await else {
                break;
            };
            let txt = String::from_utf8_lossy(&buf[..n]);
            if let Some(loc) = extract_http_header_ci(&txt, "LOCATION") {
                locations.insert(loc);
            }
        }
    }
    locations
}

async fn scan_mdns_dial_hints(bind_addrs: &[Ipv4Addr]) -> Vec<MdnsDeviceHint> {
    let dest = SocketAddr::V4(SocketAddrV4::new(MDNS_MULTICAST_V4, MDNS_PORT));
    let mut hints = Vec::new();
    let mut seen_ips = HashSet::new();

    for &bind_ip in bind_addrs {
        let Ok(sock) = UdpSocket::bind((bind_ip, 0)).await else {
            continue;
        };
        set_udp_multicast_if_v4(&sock, bind_ip);
        let _ = sock.set_multicast_ttl_v4(255);
        for svc in ["_googlecast._tcp.local", "_dial._tcp.local"] {
            let q_unicast = build_mdns_ptr_query(svc, true);
            let q_multi = build_mdns_ptr_query(svc, false);
            let _ = sock.send_to(&q_unicast, dest).await;
            let _ = sock.send_to(&q_multi, dest).await;
        }

        let deadline = Instant::now() + Duration::from_millis(1200);
        let mut buf = [0u8; 4096];
        while Instant::now() < deadline {
            let rem = deadline.saturating_duration_since(Instant::now());
            let Ok(Ok((n, _))) = tokio::time::timeout(rem, sock.recv_from(&mut buf)).await else {
                break;
            };
            for h in parse_mdns_response(&buf[..n]) {
                if seen_ips.insert(h.ip) {
                    hints.push(h);
                }
            }
        }
    }
    hints
}

#[cfg(target_os = "linux")]
fn discover_bind_lan_ipv4s() -> Vec<Ipv4Addr> {
    let Ok(out) = crate::net_stack::std_ip_command()
        .args(["-4", "-o", "addr", "show"])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut ranked: Vec<(u8, Ipv4Addr)> = Vec::new();
    for line in text.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let Some(iface) = tokens.get(1).map(|s| s.trim_end_matches(':')) else {
            continue;
        };
        let lower = iface.to_ascii_lowercase();
        if !is_lan_iface_name(&lower) {
            continue;
        }
        if let Some(pos) = tokens.iter().position(|&t| t == "inet")
            && let Some(ip) = tokens
                .get(pos + 1)
                .and_then(|c| c.split('/').next())
                .and_then(|s| s.parse::<Ipv4Addr>().ok())
            && !ip.is_loopback()
            && !ip.is_unspecified()
            && !ip.is_link_local()
        {
            let prio = if lower == "br-lan" {
                0
            } else if lower.starts_with("br-") || lower.starts_with("lan") {
                1
            } else {
                2
            };
            ranked.push((prio, ip));
        }
    }
    ranked.sort_by_key(|(p, _)| *p);
    ranked.into_iter().map(|(_, ip)| ip).collect()
}

#[cfg(not(target_os = "linux"))]
fn discover_bind_lan_ipv4s() -> Vec<Ipv4Addr> {
    Vec::new()
}

async fn probe_dial_candidate(cand: DialCandidate) -> Option<DiscoveredTv> {
    let mut app_url: Option<String> = None;
    let mut friendly_name = cand.fallback_name.clone();
    let mut loc = cand
        .desc_url
        .clone()
        .or_else(|| cand.direct_yt_url.clone())
        .unwrap_or_default();

    if let Some(ref desc_url) = cand.desc_url
        && let Some((code, headers_part, body_part)) = lan_http_get(desc_url, 350, 1200).await
        && (200..300).contains(&code)
    {
        if let Some(hdr) = extract_http_header_ci(&headers_part, "Application-URL") {
            app_url = resolve_dial_app_url(desc_url, &hdr);
        }
        if let Some(xml_name) = extract_xml_tag_text(&body_part, "friendlyName") {
            friendly_name = Some(xml_name);
        }
    }

    let yt_urls: Vec<String> = match (app_url.as_ref(), cand.direct_yt_url.as_ref()) {
        (Some(app), _) => vec![format!("{}/YouTube", app.trim_end_matches('/'))],
        (None, Some(direct)) => vec![direct.clone()],
        (None, None) if !cand.ip.is_empty() => {
            vec![format!("http://{}:8008/apps/YouTube", cand.ip)]
        }
        _ => Vec::new(),
    };

    let mut screen_id = String::new();
    let mut youtube_state = String::new();
    let mut yt_responded = false;

    for yt_url in yt_urls {
        let Some((code, _, yt_xml)) = lan_http_get(&yt_url, 350, 1100).await else {
            continue;
        };
        if (200..300).contains(&code) {
            yt_responded = true;
            if let Some(sid) = parse_dial_youtube_screen_id(&yt_xml) {
                screen_id = sid;
            }
            youtube_state = parse_dial_youtube_state(&yt_xml);
            if loc.is_empty() {
                loc = yt_url;
            }
            break;
        }
    }

    let has_cast_mdns = cand.source == "mdns" && cand.fallback_name.is_some();
    if screen_id.is_empty() && app_url.is_none() && !yt_responded && !has_cast_mdns {
        return None;
    }

    let pairable = !screen_id.is_empty();
    let state_final = if youtube_state.is_empty() || youtube_state == "unknown" {
        if pairable {
            "running".to_string()
        } else {
            "stopped".to_string()
        }
    } else {
        youtube_state
    };
    let display_name = friendly_name.unwrap_or_else(|| {
        if cand.ip.is_empty() {
            "Smart TV".to_string()
        } else {
            format!("Smart TV ({})", cand.ip)
        }
    });

    Some(DiscoveredTv {
        name: display_name,
        screen_id,
        location: loc,
        ip: cand.ip,
        youtube_state: state_final,
        pairable,
        source: cand.source.to_string(),
    })
}

pub async fn discover_dial_tvs() -> Vec<DiscoveredTv> {
    let lan_ips = tokio::task::spawn_blocking(discover_bind_lan_ipv4s)
        .await
        .unwrap_or_default();
    let mut bind_addrs: Vec<Ipv4Addr> = lan_ips.clone();
    if bind_addrs.is_empty() {
        bind_addrs.push(Ipv4Addr::UNSPECIFIED);
    }

    let neighbor_fut = tokio::task::spawn_blocking(move || discover_lan_neighbor_ips(&lan_ips));
    let ssdp_fut = scan_ssdp_locations(&bind_addrs);
    let mdns_fut = scan_mdns_dial_hints(&bind_addrs);
    let (locations, mdns_hints, neighbor_res) = tokio::join!(ssdp_fut, mdns_fut, neighbor_fut);
    let neighbor_ips = neighbor_res.unwrap_or_default();

    let mut candidates: Vec<DialCandidate> = Vec::new();
    let mut seen_ips: HashSet<String> = HashSet::new();
    let mut seen_desc: HashSet<String> = HashSet::new();

    for loc in locations {
        if !seen_desc.insert(loc.clone()) {
            continue;
        }
        let ip = extract_ip_from_http_url(&loc);
        if !ip.is_empty() {
            seen_ips.insert(ip.clone());
        }
        candidates.push(DialCandidate {
            desc_url: Some(loc),
            direct_yt_url: if ip.is_empty() {
                None
            } else {
                Some(format!("http://{ip}:8008/apps/YouTube"))
            },
            ip,
            fallback_name: None,
            source: "ssdp",
        });
    }

    for hint in mdns_hints {
        let ip_str = hint.ip.to_string();
        let desc_url = format!("http://{ip_str}:{}/ssdp/device-desc.xml", hint.port);
        if seen_desc.contains(&desc_url) {
            continue;
        }
        seen_desc.insert(desc_url.clone());
        seen_ips.insert(ip_str.clone());
        candidates.push(DialCandidate {
            desc_url: Some(desc_url),
            direct_yt_url: Some(format!("http://{ip_str}:{}/apps/YouTube", hint.port)),
            ip: ip_str,
            fallback_name: hint.name,
            source: "mdns",
        });
    }

    for ip in neighbor_ips {
        let ip_str = ip.to_string();
        if !seen_ips.insert(ip_str.clone()) {
            continue;
        }
        candidates.push(DialCandidate {
            desc_url: Some(format!("http://{ip_str}:8008/ssdp/device-desc.xml")),
            direct_yt_url: Some(format!("http://{ip_str}:8008/apps/YouTube")),
            ip: ip_str,
            fallback_name: None,
            source: "lan",
        });
    }

    let sem = Arc::new(Semaphore::new(16));
    let mut handles = Vec::with_capacity(candidates.len());
    for cand in candidates {
        let permit_sem = sem.clone();
        handles.push(tokio::spawn(async move {
            let Ok(_permit) = permit_sem.acquire().await else {
                return None;
            };
            probe_dial_candidate(cand).await
        }));
    }

    let mut raw_results = Vec::new();
    for h in handles {
        if let Ok(Some(dev)) = h.await {
            raw_results.push(dev);
        }
    }

    let mut by_screen: HashMap<String, DiscoveredTv> = HashMap::new();
    let mut no_screen: HashMap<String, DiscoveredTv> = HashMap::new();
    let mut ips_with_screen: HashSet<String> = HashSet::new();

    for dev in raw_results {
        if !dev.screen_id.is_empty() {
            if !dev.ip.is_empty() {
                ips_with_screen.insert(dev.ip.clone());
            }
            by_screen.entry(dev.screen_id.clone()).or_insert(dev);
        } else if !dev.ip.is_empty() {
            no_screen.entry(dev.ip.clone()).or_insert(dev);
        } else {
            no_screen.entry(dev.location.clone()).or_insert(dev);
        }
    }

    let mut discovered: Vec<DiscoveredTv> = by_screen.into_values().collect();
    for (ip, dev) in no_screen {
        if !ips_with_screen.contains(&ip) {
            discovered.push(dev);
        }
    }
    discovered.sort_by(|a, b| {
        b.pairable
            .cmp(&a.pairable)
            .then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
            .then_with(|| a.ip.cmp(&b.ip))
    });
    discovered
}

async fn stop_supervisor() {
    let running = { supervisor_slot().lock().await.take() };
    if let Some(mut sup) = running {
        let _ = sup.stop_tx.send(true);
        if tokio::time::timeout(Duration::from_secs(2), &mut sup.task)
            .await
            .is_err()
        {
            sup.task.abort();
        }
    }
    let mut st = service_state().write().await;
    st.running = false;
    for rt in st.runtimes.values_mut() {
        rt.connected = false;
        rt.online = false;
        rt.playback_state = "stopped".to_string();
    }
}

async fn start_supervisor(state: &AppState) -> Result<(), String> {
    refresh_fallback_proxy_url(state).await;
    let mut slot = supervisor_slot().lock().await;
    if slot.is_some() {
        return Ok(());
    }

    let cfg_path = tv_skip_config_path(state);
    let settings = load_tv_skip_settings(&cfg_path);
    let device_seed = {
        let mut st = service_state().write().await;
        if st.device_id_seed.is_empty() {
            let mut rng = rand::thread_rng();
            st.device_id_seed = format!(
                "tachyon-tv-{:08x}{:08x}",
                rng.r#gen::<u32>(),
                rng.r#gen::<u32>()
            );
        }
        st.settings = settings.clone();
        st.running = true;
        st.runtimes.clear();
        for d in &settings.devices {
            st.runtimes.insert(
                d.id.clone(),
                TvDeviceRuntime {
                    id: d.id.clone(),
                    name: d.name.clone(),
                    screen_id: d.screen_id.clone(),
                    enabled: d.enabled,
                    playback_state: if d.enabled {
                        "connecting".to_string()
                    } else {
                        "disabled".to_string()
                    },
                    ..Default::default()
                },
            );
        }
        st.device_id_seed.clone()
    };

    let (stop_tx, stop_rx) = watch::channel(false);
    let task = tokio::spawn(async move {
        let mut handles: Vec<JoinHandle<()>> = Vec::new();
        for dev in settings.devices.into_iter().filter(|d| d.enabled) {
            let rx = stop_rx.clone();
            let seed = device_seed.clone();
            let p = cfg_path.clone();
            handles.push(tokio::spawn(async move {
                run_single_device_loop(dev, seed, p, rx).await;
            }));
        }
        let mut rx_wait = stop_rx.clone();
        let _ = rx_wait.changed().await;
        for h in handles {
            let _ = tokio::time::timeout(Duration::from_millis(1500), h).await;
        }
    });

    *slot = Some(RunningSupervisor { stop_tx, task });
    Ok(())
}

pub fn spawn_autostart_if_enabled(state: Arc<AppState>) {
    let path = tv_skip_config_path(&state);
    let settings = load_tv_skip_settings(&path);
    if settings.enabled && !settings.devices.is_empty() {
        tokio::spawn(async move {
            let _ = start_supervisor(&state).await;
        });
    } else {
        tokio::spawn(async move {
            let mut st = service_state().write().await;
            st.settings = settings;
        });
    }
}

pub async fn get_status(state: &AppState) -> Value {
    refresh_fallback_proxy_url(state).await;
    let path = tv_skip_config_path(state);
    let disk_settings = load_tv_skip_settings(&path);
    let mut st = service_state().write().await;
    if !st.running {
        st.settings = disk_settings.clone();
    }
    let devices: Vec<Value> = st
        .settings
        .devices
        .iter()
        .map(|d| {
            let rt = st.runtimes.get(&d.id);
            json!({
                "id": d.id,
                "name": d.name,
                "screen_id": d.screen_id,
                "enabled": d.enabled,
                "online": rt.is_some_and(|r| r.online),
                "connected": rt.is_some_and(|r| r.connected),
                "playback_state": rt.map(|r| r.playback_state.as_str()).unwrap_or(if d.enabled { "stopped" } else { "disabled" }),
                "video_id": rt.map(|r| r.video_id.as_str()).unwrap_or(""),
                "channel_name": rt.map(|r| r.channel_name.as_str()).unwrap_or(""),
                "current_time_secs": rt.map(|r| r.current_time_secs).unwrap_or(0.0),
                "ad_playing": rt.is_some_and(|r| r.ad_playing),
                "muted_by_us": rt.is_some_and(|r| r.muted_by_us),
                "skipped_segments": rt.map(|r| r.skipped_segments).unwrap_or(0),
                "skipped_ads": rt.map(|r| r.skipped_ads).unwrap_or(0),
                "muted_ads": rt.map(|r| r.muted_ads).unwrap_or(0),
                "loaded_segments": rt.map(|r| r.loaded_segments).unwrap_or(0),
                "last_error": rt.map(|r| r.last_error.as_str()).unwrap_or(""),
            })
        })
        .collect();
    let total_skipped_segments: u64 = st.runtimes.values().map(|r| r.skipped_segments).sum();
    let total_skipped_ads: u64 = st.runtimes.values().map(|r| r.skipped_ads).sum();
    json!({
        "ok": true,
        "available": true,
        "running": st.running,
        "enabled": st.settings.enabled,
        "total_skipped_segments": total_skipped_segments,
        "total_skipped_ads": total_skipped_ads,
        "settings": st.settings,
        "devices": devices,
    })
}

pub async fn run_action(state: &AppState, action: &str) -> Result<Value, String> {
    let path = tv_skip_config_path(state);
    match action.trim() {
        "start" => {
            let mut settings = load_tv_skip_settings(&path);
            settings.enabled = true;
            save_tv_skip_settings(&path, &settings)?;
            start_supervisor(state).await?;
            Ok(get_status(state).await)
        }
        "stop" => {
            stop_supervisor().await;
            let mut settings = load_tv_skip_settings(&path);
            settings.enabled = false;
            save_tv_skip_settings(&path, &settings)?;
            Ok(get_status(state).await)
        }
        "restart" => {
            stop_supervisor().await;
            let mut settings = load_tv_skip_settings(&path);
            settings.enabled = true;
            save_tv_skip_settings(&path, &settings)?;
            start_supervisor(state).await?;
            Ok(get_status(state).await)
        }
        other => Err(format!("Unknown tachyon-tv action: {other}")),
    }
}

pub async fn save_settings(state: &AppState, body: &Value) -> Result<Value, String> {
    let path = tv_skip_config_path(state);
    let mut settings = load_tv_skip_settings(&path);

    if let Some(en) = body.get("enabled").and_then(Value::as_bool) {
        settings.enabled = en;
    }
    if let Some(cats) = body.get("categories").and_then(Value::as_array) {
        settings.categories = cats
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
    }
    if let Some(v) = body.get("skip_ads").and_then(Value::as_bool) {
        settings.skip_ads = v;
    }
    if let Some(v) = body.get("mute_ads").and_then(Value::as_bool) {
        settings.mute_ads = v;
    }
    if let Some(v) = body.get("min_segment_secs").and_then(Value::as_f64) {
        settings.min_segment_secs = v;
    }
    if let Some(v) = body.get("skip_lead_secs").and_then(Value::as_f64) {
        settings.skip_lead_secs = v;
    }
    if let Some(wl) = body.get("channel_whitelist").and_then(Value::as_array) {
        settings.channel_whitelist = wl
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
    }
    settings = settings.normalized();
    save_tv_skip_settings(&path, &settings)?;

    {
        let mut st = service_state().write().await;
        st.settings = settings.clone();
    }
    if settings.enabled && !settings.devices.is_empty() {
        stop_supervisor().await;
        start_supervisor(state).await?;
    } else if !settings.enabled {
        stop_supervisor().await;
    }
    Ok(get_status(state).await)
}

pub async fn discover_devices() -> Value {
    let list = discover_dial_tvs().await;
    json!({
        "ok": true,
        "devices": list,
    })
}

pub async fn pair_device(state: &AppState, body: &Value) -> Result<Value, String> {
    refresh_fallback_proxy_url(state).await;
    let path = tv_skip_config_path(state);
    let tv_code = body
        .get("tv_code")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let custom_name = body
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let screen_id_in = body
        .get("screen_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();

    let mut device = if !tv_code.is_empty() {
        pair_with_tv_code(tv_code).await?
    } else if !screen_id_in.is_empty() {
        let token = refresh_lounge_token(screen_id_in).await?;
        TvDeviceConfig {
            id: format!("tv_{}", screen_id_in.chars().take(12).collect::<String>()),
            name: if custom_name.is_empty() {
                "Smart TV".to_string()
            } else {
                custom_name.to_string()
            },
            screen_id: screen_id_in.to_string(),
            lounge_token: token,
            lounge_token_updated_at: now_u64(),
            enabled: true,
        }
    } else {
        return Err("Provide either tv_code or screen_id".to_string());
    };

    if !custom_name.is_empty() {
        device.name = custom_name.to_string();
    }

    let mut settings = load_tv_skip_settings(&path);
    if let Some(existing) = settings
        .devices
        .iter_mut()
        .find(|d| d.screen_id == device.screen_id)
    {
        existing.name = device.name.clone();
        existing.lounge_token = device.lounge_token.clone();
        existing.lounge_token_updated_at = device.lounge_token_updated_at;
        existing.enabled = true;
    } else {
        settings.devices.push(device.clone());
    }
    settings.enabled = true;
    settings = settings.normalized();
    save_tv_skip_settings(&path, &settings)?;

    stop_supervisor().await;
    start_supervisor(state).await?;
    Ok(get_status(state).await)
}

pub async fn toggle_device(state: &AppState, id: &str, enabled: bool) -> Result<Value, String> {
    let path = tv_skip_config_path(state);
    let mut settings = load_tv_skip_settings(&path);
    let Some(dev) = settings.devices.iter_mut().find(|d| d.id == id) else {
        return Err("Device not found".to_string());
    };
    dev.enabled = enabled;
    save_tv_skip_settings(&path, &settings)?;
    if settings.enabled {
        stop_supervisor().await;
        if !settings.devices.is_empty() {
            start_supervisor(state).await?;
        }
    }
    Ok(get_status(state).await)
}

pub async fn delete_device(state: &AppState, id: &str) -> Result<Value, String> {
    let path = tv_skip_config_path(state);
    let mut settings = load_tv_skip_settings(&path);
    let prev = settings.devices.len();
    settings.devices.retain(|d| d.id != id);
    if settings.devices.len() == prev {
        return Err("Device not found".to_string());
    }
    save_tv_skip_settings(&path, &settings)?;
    if settings.enabled {
        stop_supervisor().await;
        if !settings.devices.is_empty() {
            start_supervisor(state).await?;
        }
    }
    Ok(get_status(state).await)
}

#[cfg(test)]
mod tests {
    #[test]
    fn seek_requires_position_from_player() {
        let mut tracker = PlaybackTracker {
            pending_seek: Some(PendingSeek {
                target: 133.58,
                from: 79.1,
                uuid: "seg-1".into(),
                started: Instant::now(),
                requested_position: false,
            }),
            ..Default::default()
        };

        assert!(!tracker.confirm_seek(80.0));
        assert!(!tracker.confirm_seek(210.0));
        assert!(tracker.skipped_uuids.is_empty());
        assert!(tracker.confirm_seek(133.58));
        assert!(tracker.skipped_uuids.contains("seg-1"));
        assert!(!tracker.confirm_seek(133.58));
    }
    use super::*;

    #[test]
    fn test_video_id_sha256_prefix4_and_tv_code_normalization() {
        assert_eq!(video_id_sha256_prefix4("dQw4w9WgXcQ").len(), 4);
        assert_eq!(
            video_id_sha256_prefix4("dQw4w9WgXcQ"),
            video_id_sha256_prefix4(" dQw4w9WgXcQ ")
        );
        assert_eq!(
            normalize_tv_code("123-456-789-012").unwrap(),
            "123456789012"
        );
        assert!(normalize_tv_code("12345").is_err());
    }

    #[test]
    fn test_parse_dial_xml_and_headers() {
        let headers = "HTTP/1.1 200 OK\r\napplication-url: http://192.168.1.50:8080/ws/app/\r\nLOCATION: http://192.168.1.50:8080/dd.xml\r\n";
        assert_eq!(
            extract_http_header_ci(headers, "Application-URL").as_deref(),
            Some("http://192.168.1.50:8080/ws/app/")
        );

        let desc_xml =
            "<root><device><friendlyName>LG Smart TV &amp; OLED</friendlyName></device></root>";
        assert_eq!(
            extract_xml_tag_text(desc_xml, "friendlyName").as_deref(),
            Some("LG Smart TV & OLED")
        );

        let dial_yt = "<service xmlns=\"urn:dial-multiscreen-org:schemas:dial\"><additionalData><screenId>screen_abc_123</screenId></additionalData></service>";
        assert_eq!(
            parse_dial_youtube_screen_id(dial_yt).as_deref(),
            Some("screen_abc_123")
        );
    }

    #[test]
    fn test_browser_channel_incremental_parser() {
        let mut parser = BrowserChannelParser::default();
        let line1 = "[[1,[\"c\",\"sid_123\",\"\",8]]]";
        let hdr1 = (line1.chars().count() + 1).to_string();
        assert!(parser.push_line(&hdr1).is_empty());
        let batch = parser.push_line(line1);
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0][0][0], 1);
        assert_eq!(batch[0][0][1][0], "c");
        assert_eq!(batch[0][0][1][1], "sid_123");

        // Multi-line chunked frame must also reassemble cleanly.
        let part_a = "[[2,[\"nowPlaying\",";
        let part_b = "{\"videoId\":\"dQw4w9WgXcQ\"}]]]";
        let hdr2 = (part_a.chars().count() + 1 + part_b.chars().count() + 1).to_string();
        assert!(parser.push_line(&hdr2).is_empty());
        assert!(parser.push_line(part_a).is_empty());
        let batch2 = parser.push_line(part_b);
        assert_eq!(batch2.len(), 1);
        assert_eq!(batch2[0][0][1][1]["videoId"], "dQw4w9WgXcQ");
    }

    #[test]
    fn test_sponsorblock_parsing_and_segment_decisions() {
        let raw = r#"[
            {
                "videoID": "otherVid",
                "segments": [{"segment": [0.0, 20.0], "UUID": "u0", "category": "sponsor", "actionType": "skip"}]
            },
            {
                "videoID": "vid1",
                "segments": [
                    {"segment": [10.0, 25.0], "UUID": "u1", "category": "sponsor", "actionType": "skip"},
                    {"segment": [30.0, 31.0], "UUID": "u2", "category": "intro", "actionType": "skip"},
                    {"segment": [40.0, 50.0], "UUID": "u3", "category": "selfpromo", "actionType": "mute"}
                ]
            }
        ]"#;
        let segs = parse_sponsorblock_segments(raw, "vid1");
        assert_eq!(segs.len(), 3);
        let settings = TvSkipSettings::default();
        let skipped = HashSet::new();

        // Trigger skip slightly ahead using skip_lead_secs
        assert_eq!(
            evaluate_segment_action(9.7, &segs, &skipped, None, "TechChannel", &settings),
            SegmentDecision::SeekTo(25.0, "u1".to_string())
        );

        // Segment shorter than min_segment_secs (1.0 < 2.0) is ignored
        assert_eq!(
            evaluate_segment_action(30.2, &segs, &skipped, None, "TechChannel", &settings),
            SegmentDecision::None
        );

        // Mute segment triggers MuteUntil and unmutes after end
        assert_eq!(
            evaluate_segment_action(41.0, &segs, &skipped, None, "TechChannel", &settings),
            SegmentDecision::MuteUntil(50.0)
        );
        assert_eq!(
            evaluate_segment_action(50.1, &segs, &skipped, Some(50.0), "TechChannel", &settings),
            SegmentDecision::UnmuteAfterMuteSegment
        );

        // Whitelisted channel bypasses skips
        let mut wl_settings = settings;
        wl_settings.channel_whitelist = vec!["techchannel".to_string()];
        assert_eq!(
            evaluate_segment_action(12.0, &segs, &skipped, None, "TechChannel", &wl_settings),
            SegmentDecision::None
        );
    }

    #[test]
    fn test_settings_persistence_roundtrip() {
        let dir = std::env::temp_dir().join(format!("tachyon-tv-skip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("tv_skip.json");
        let mut settings = TvSkipSettings {
            enabled: true,
            categories: vec!["sponsor".to_string(), "intro".to_string()],
            devices: vec![TvDeviceConfig {
                id: "tv_1".to_string(),
                name: "Living Room".to_string(),
                screen_id: "scr1".to_string(),
                lounge_token: "tok1".to_string(),
                lounge_token_updated_at: 1000,
                enabled: true,
            }],
            ..Default::default()
        };
        settings = settings.normalized();
        save_tv_skip_settings(&path, &settings).unwrap();
        let loaded = load_tv_skip_settings(&path);
        assert!(loaded.enabled);
        assert_eq!(loaded.devices.len(), 1);
        assert_eq!(loaded.devices[0].screen_id, "scr1");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_xml_namespaces_and_dial_app_url() {
        let namespaced = r#"<?xml version="1.0" encoding="UTF-8"?>
<service xmlns="urn:dial-multiscreen-org:schemas:dial">
  <name>YouTube</name>
  <options allowStop="true"/>
  <state>running</state>
  <additionalData xmlns:yt="urn:youtube">
    <yt:screenId>  abc-123-xyz </yt:screenId>
  </additionalData>
</service>"#;
        assert_eq!(
            parse_dial_youtube_screen_id(namespaced).as_deref(),
            Some("abc-123-xyz")
        );
        assert_eq!(parse_dial_youtube_state(namespaced), "running");

        let desc = r#"<root xmlns:upnp="urn:schemas-upnp-org:device-1-0"><device><upnp:friendlyName>Mi Box &amp; TV</upnp:friendlyName></device></root>"#;
        assert_eq!(
            extract_xml_tag_text(desc, "friendlyName").as_deref(),
            Some("Mi Box & TV")
        );

        assert_eq!(
            resolve_dial_app_url("http://192.168.1.40:8008/ssdp/device-desc.xml", "/apps/"),
            Some("http://192.168.1.40:8008/apps".to_string())
        );
        assert_eq!(
            resolve_dial_app_url(
                "http://192.168.1.40:8008/ssdp/device-desc.xml",
                "http://192.168.1.40:8008/apps/"
            ),
            Some("http://192.168.1.40:8008/apps".to_string())
        );
    }

    #[test]
    fn test_mdns_query_and_compressed_response_parser() {
        let q = build_mdns_ptr_query("_googlecast._tcp.local", true);
        assert_eq!(u16::from_be_bytes([q[4], q[5]]), 1);
        assert_eq!(u16::from_be_bytes([q[q.len() - 4], q[q.len() - 3]]), 12);
        assert_eq!(u16::from_be_bytes([q[q.len() - 2], q[q.len() - 1]]), 0x8001);

        // Minimal mDNS response with PTR -> SRV (with compressed target) -> TXT(fn=Mi Box S) -> A(192.168.1.55)
        let mut pkt = vec![0, 0, 0x84, 0x00, 0, 0, 0, 1, 0, 0, 0, 3];
        // AN1: _googlecast._tcp.local PTR -> ignored by SRV/A/TXT matcher, just valid wire
        let inst_offset: u16 = 12;
        pkt.extend_from_slice(&[6, b'M', b'i', b'B', b'o', b'x', b'1']);
        pkt.extend_from_slice(&[
            11, b'_', b'g', b'o', b'o', b'g', b'l', b'e', b'c', b'a', b's', b't',
        ]);
        pkt.extend_from_slice(&[4, b'_', b't', b'c', b'p']);
        pkt.extend_from_slice(&[5, b'l', b'o', b'c', b'a', b'l', 0]);
        // Type TXT (16) IN (1), TTL 120
        pkt.extend_from_slice(&16u16.to_be_bytes());
        pkt.extend_from_slice(&1u16.to_be_bytes());
        pkt.extend_from_slice(&120u32.to_be_bytes());
        let txt_kv = b"fn=Mi Box S";
        pkt.extend_from_slice(&((txt_kv.len() + 1) as u16).to_be_bytes());
        pkt.push(txt_kv.len() as u8);
        pkt.extend_from_slice(txt_kv);

        // AR1: <ptr to inst_offset> SRV 8009 -> mibox.local
        pkt.extend_from_slice(&(0xC000u16 | inst_offset).to_be_bytes());
        pkt.extend_from_slice(&33u16.to_be_bytes());
        pkt.extend_from_slice(&1u16.to_be_bytes());
        pkt.extend_from_slice(&120u32.to_be_bytes());
        let target_offset = (pkt.len() + 2 + 6) as u16;
        pkt.extend_from_slice(&(6 + 13u16).to_be_bytes());
        pkt.extend_from_slice(&[0, 0, 0, 0]);
        pkt.extend_from_slice(&8009u16.to_be_bytes());
        pkt.extend_from_slice(&[
            5, b'm', b'i', b'b', b'o', b'x', 5, b'l', b'o', b'c', b'a', b'l', 0,
        ]);

        // AR2: <ptr to target_offset> A 192.168.1.55
        pkt.extend_from_slice(&(0xC000u16 | target_offset).to_be_bytes());
        pkt.extend_from_slice(&1u16.to_be_bytes());
        pkt.extend_from_slice(&1u16.to_be_bytes());
        pkt.extend_from_slice(&120u32.to_be_bytes());
        pkt.extend_from_slice(&4u16.to_be_bytes());
        pkt.extend_from_slice(&[192, 168, 1, 55]);

        // AR3: duplicate bogus 0.0.0.0 should be ignored
        pkt.extend_from_slice(&[3, b'b', b'a', b'd', 0]);
        pkt.extend_from_slice(&1u16.to_be_bytes());
        pkt.extend_from_slice(&1u16.to_be_bytes());
        pkt.extend_from_slice(&120u32.to_be_bytes());
        pkt.extend_from_slice(&4u16.to_be_bytes());
        pkt.extend_from_slice(&[0, 0, 0, 0]);

        let parsed = parse_mdns_response(&pkt);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].ip, Ipv4Addr::new(192, 168, 1, 55));
        assert_eq!(parsed[0].name.as_deref(), Some("Mi Box S"));
        assert_eq!(parsed[0].port, 8008);
    }

    #[test]
    fn test_parse_proc_net_arp_lan_ips() {
        let arp = "\
IP address       HW type     Flags       HW address            Mask     Device
192.168.1.1      0x1         0x2         aa:bb:cc:dd:ee:01     *        br-lan
192.168.1.50     0x1         0x2         aa:bb:cc:dd:ee:02     *        br-lan
192.168.1.51     0x1         0x0         00:00:00:00:00:00     *        br-lan
10.0.0.2         0x1         0x2         aa:bb:cc:dd:ee:03     *        wan
192.168.1.52     0x1         0x6         aa:bb:cc:dd:ee:04     *        br-lan
";
        let ips = parse_proc_net_arp_lan_ips(arp, &[Ipv4Addr::new(192, 168, 1, 1)]);
        assert_eq!(
            ips,
            vec![
                Ipv4Addr::new(192, 168, 1, 50),
                Ipv4Addr::new(192, 168, 1, 52)
            ]
        );
    }

    #[test]
    fn test_browser_channel_parser_handles_utf16_emoji_length_drift() {
        let mut parser = BrowserChannelParser::default();
        // UTF-16 length includes surrogate pair (+1) compared to Rust char count
        let payload = r#"[[2,["nowPlaying",{"videoId":"dQw4w9WgXcQ","title":"🔥 test","currentTime":"12.5"}]]]"#;
        let utf16_len = payload.encode_utf16().count() + 1;
        assert!(parser.push_line(&utf16_len.to_string()).is_empty());
        let batches = parser.push_line(payload);
        assert_eq!(batches.len(), 1);
        assert_eq!(batches[0][0][1][0], "nowPlaying");
    }

    #[test]
    fn test_lounge_state_is_playing_and_initial_rid() {
        assert_eq!(INITIAL_LOUNGE_COMMAND_RID, 2);
        assert!(lounge_state_is_playing("", "dQw4w9WgXcQ", false));
        assert!(!lounge_state_is_playing("", "", false));
        assert!(lounge_state_is_playing("1", "dQw4w9WgXcQ", false));
        assert!(!lounge_state_is_playing("2", "dQw4w9WgXcQ", true));
        assert!(!lounge_state_is_playing("0", "dQw4w9WgXcQ", true));
        assert!(!lounge_state_is_playing("-1", "dQw4w9WgXcQ", true));
        assert!(lounge_state_is_playing("3", "dQw4w9WgXcQ", true));
    }
}
