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
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::UdpSocket;
use tokio::process::Command;
use tokio::sync::{Mutex, RwLock, watch};
use tokio::task::JoinHandle;

use crate::store::{AppState, unix_now_secs, url_encode_component};

const YT_LOUNGE_BASE: &str = "https://www.youtube.com/api/lounge";
const SPONSORBLOCK_API_BASE: &str = "https://sponsor.ajay.app/api/skipSegments";
const SSDP_MULTICAST_V4: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
const SSDP_PORT: u16 = 1900;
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
    pub last_error: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiscoveredTv {
    pub name: String,
    pub screen_id: String,
    pub location: String,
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
        && let Ok(parsed) = serde_json::from_str::<TvSkipSettings>(&raw)
    {
        return parsed.normalized();
    }
    TvSkipSettings::default()
}

pub fn save_tv_skip_settings(path: &Path, settings: &TvSkipSettings) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(settings)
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

pub fn extract_xml_tag_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let start_idx = xml.find(&open)?;
    let after_open = &xml[start_idx + open.len()..];
    let gt_rel = after_open.find('>')?;
    let body = &after_open[gt_rel + 1..];
    let end_rel = body.find(&close)?;
    let inner = body[..end_rel].trim();
    if inner.is_empty() {
        return None;
    }
    Some(
        inner
            .replace("&amp;", "&")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'"),
    )
}

pub fn parse_dial_youtube_screen_id(xml: &str) -> Option<String> {
    extract_xml_tag_text(xml, "screenId")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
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

        if self.buffer.chars().count() + 1 >= expected
            && let Ok(parsed) = serde_json::from_str::<Vec<Value>>(self.buffer.trim())
        {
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

    let mut cmd = Command::new("curl");
    cmd.arg("-sS")
        .arg("--max-time")
        .arg(timeout_secs.to_string())
        .arg("-X")
        .arg("POST")
        .arg("-H")
        .arg("Content-Type: application/x-www-form-urlencoded")
        .arg("-w")
        .arg("\n__HTTP_CODE:%{http_code}")
        .arg("--data")
        .arg(&encoded)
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
    let mut cmd = Command::new("curl");
    cmd.arg("-sS")
        .arg("--max-time")
        .arg(timeout_secs.to_string());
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

async fn connect_lounge_session(
    lounge_token: &str,
    device_id: &str,
) -> Result<LoungeSession, (u16, String)> {
    let url = format!("{YT_LOUNGE_BASE}/bc/bind?RID=1&VER=8&CVER=1&auth_failure_option=send_error");
    let (code, body) = run_curl_post_form(
        &url,
        &[
            ("app", "web"),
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
        command_offset: 1,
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
        ("ofs".to_string(), "0".to_string()),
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

async fn fetch_segments_cached(video_id: &str, categories: &[String]) -> Vec<SkipSegment> {
    let vid = video_id.trim();
    if vid.is_empty() {
        return Vec::new();
    }
    let cache_key = format!("{}:{}", vid, categories.join(","));
    let now = now_u64();
    {
        let st = service_state().read().await;
        if let Some(hit) = st.segment_cache.get(&cache_key)
            && now.saturating_sub(hit.fetched_at) < SEGMENT_CACHE_TTL_SECS
        {
            return hit.segments.clone();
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
    let segments = match run_curl_get(&url, false, 6).await {
        Ok((200, body)) => parse_sponsorblock_segments(&body, vid),
        _ => Vec::new(),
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
    segments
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
    last_skip_ad_at: Option<Instant>,
    ad_skip_attempts: u8,
    pending_segment_fetch: bool,
}

impl PlaybackTracker {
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
        let _ = send_lounge_command(&mut session, "getNowPlaying", &[]).await;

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

        let Ok(mut child) = Command::new("curl")
            .args([
                "-sS",
                "-N",
                "--http1.1",
                "--connect-timeout",
                "15",
                "--max-time",
                "600",
                &sub_url,
            ])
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
                        let cats = { service_state().read().await.settings.categories.clone() };
                        tracker.segments = fetch_segments_cached(&tracker.video_id, &cats).await;
                    }
                }
                _ = tick.tick() => {
                    if *shutdown_rx.borrow() {
                        let _ = child.kill().await;
                        break;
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
                .unwrap_or(0.0);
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
                tracker.segments.clear();
                tracker.mute_segment_end = None;
                tracker.pending_segment_fetch = !vid.is_empty();
            } else if !channel.is_empty() {
                tracker.channel_name = channel;
            }
            tracker.base_time = cur_time;
            tracker.last_sync = Some(Instant::now());
            tracker.is_playing = st_code == "1";
            tracker.ad_playing = false;
            tracker.ad_skippable = false;

            let mut st = service_state().write().await;
            if let Some(rt) = st.runtimes.get_mut(dev_id) {
                rt.video_id = tracker.video_id.clone();
                rt.channel_name = tracker.channel_name.clone();
                rt.current_time_secs = tracker.base_time;
                rt.ad_playing = false;
                rt.playback_state = match st_code.as_str() {
                    "1" => "playing".to_string(),
                    "2" => "paused".to_string(),
                    "3" => "buffering".to_string(),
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
            if let Some(t) = cur_time {
                tracker.base_time = t;
            }
            tracker.last_sync = Some(Instant::now());
            tracker.is_playing = st_code == "1";

            let mut st = service_state().write().await;
            if let Some(rt) = st.runtimes.get_mut(dev_id) {
                rt.current_time_secs = tracker.base_time;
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
            let new_time = format!("{end_secs:.2}");
            if send_lounge_command(session, "seekTo", &[("newTime", &new_time)])
                .await
                .is_ok()
            {
                if !uuid.is_empty() {
                    tracker.skipped_uuids.insert(uuid);
                }
                tracker.base_time = end_secs;
                tracker.last_sync = Some(Instant::now());
                let mut st = service_state().write().await;
                if let Some(rt) = st.runtimes.get_mut(dev_id) {
                    rt.current_time_secs = end_secs;
                    rt.skipped_segments = rt.skipped_segments.saturating_add(1);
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
fn discover_bind_lan_ipv4s() -> Vec<Ipv4Addr> {
    let Ok(out) = std::process::Command::new("ip")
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
        if lower == "lo"
            || lower.starts_with("tun")
            || lower.starts_with("wg")
            || lower.starts_with("awg")
            || lower.starts_with("wan")
            || lower.starts_with("pppoe")
            || lower.starts_with("docker")
            || lower.starts_with("veth")
        {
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

pub async fn discover_dial_tvs() -> Vec<DiscoveredTv> {
    let lan_ips = tokio::task::spawn_blocking(discover_bind_lan_ipv4s)
        .await
        .unwrap_or_default();
    let bind_addrs: Vec<Ipv4Addr> = if lan_ips.is_empty() {
        vec![Ipv4Addr::UNSPECIFIED]
    } else {
        lan_ips
    };

    let msearch_pkt = "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: urn:dial-multiscreen-org:service:dial:1\r\n\r\n";
    let dest = SocketAddr::V4(SocketAddrV4::new(SSDP_MULTICAST_V4, SSDP_PORT));
    let mut locations: HashSet<String> = HashSet::new();

    for bind_ip in bind_addrs {
        let Ok(sock) = UdpSocket::bind((bind_ip, 0)).await else {
            continue;
        };
        let _ = sock.set_multicast_ttl_v4(2);
        let _ = sock.send_to(msearch_pkt.as_bytes(), dest).await;
        let _ = sock.send_to(msearch_pkt.as_bytes(), dest).await;

        let deadline = Instant::now() + Duration::from_millis(1600);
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

    let mut discovered = Vec::new();
    let mut seen_screens = HashSet::new();
    for loc in locations {
        let Ok((200, raw)) = run_curl_get(&loc, true, 3).await else {
            continue;
        };
        let (headers_part, body_part) = raw
            .split_once("\r\n\r\n")
            .or_else(|| raw.split_once("\n\n"))
            .unwrap_or(("", raw.as_str()));
        let Some(app_url) = extract_http_header_ci(headers_part, "Application-URL") else {
            continue;
        };
        let friendly = extract_xml_tag_text(body_part, "friendlyName")
            .unwrap_or_else(|| "Smart TV".to_string());
        let yt_url = format!("{}/YouTube", app_url.trim_end_matches('/'));
        let Ok((200, yt_xml)) = run_curl_get(&yt_url, false, 3).await else {
            continue;
        };
        if let Some(screen_id) = parse_dial_youtube_screen_id(&yt_xml)
            && seen_screens.insert(screen_id.clone())
        {
            discovered.push(DiscoveredTv {
                name: friendly,
                screen_id,
                location: loc,
            });
        }
    }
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
}
