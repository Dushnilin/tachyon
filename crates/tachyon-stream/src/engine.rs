//! Core torrent session engine: metainfo resolution, swarm orchestration, persistence, and metrics.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Result, bail};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64_STD};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Notify, RwLock, Semaphore, watch};

use crate::dht::{discover_dht_peers_with_ipv6, discover_lpd_peers};
use crate::metainfo::{
    TorrentFileInfo, TorrentMeta, decode_hex_hash, parse_info_dict_bytes, parse_magnet_uri,
    parse_torrent_bytes, to_hex,
};
use crate::net_mark::{connect_tcp_host_marked, connect_tcp_via_proxy};
use crate::peer::{
    PeerCallbacks, RateLimiter, read_inbound_handshake, run_peer_session_with_evict,
    serve_inbound_peer,
};
use crate::storage::{
    CachePieceState, GlobalCacheRegistry, PieceStorage, ReaderLease,
    is_safe_disk_cache_path_with_mounts,
};
use crate::tracker::{announce_tracker_with_proxy, validate_public_http_url};

const DEFAULT_PUBLIC_UDP_TRACKERS: &[&str] = &[
    "udp://tracker.opentrackr.org:1337/announce",
    "udp://open.stealth.si:80/announce",
    "udp://tracker.torrent.eu.org:451/announce",
    "udp://exodus.desync.com:6969/announce",
    "udp://open.demonii.com:1337/announce",
];

const PEER_HISTORY_MAX: usize = 512;
const RECENT_TOKENS_TTL: Duration = Duration::from_secs(60);
const RECENT_TOKENS_MAX: usize = 512;
const EMA_ALPHA: f64 = 0.3;

#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub struct PreemptPolicy {
    pub check_interval: Duration,
    pub grace_period: Duration,
    pub median_warmup: Duration,
    pub choke_stall_timeout: Duration,
    pub min_bps: f64,
    pub median_fraction: f64,
    pub evict_cooldown: Duration,
}

impl Default for PreemptPolicy {
    fn default() -> Self {
        Self {
            check_interval: Duration::from_secs(8),
            grace_period: Duration::from_secs(10),
            median_warmup: Duration::from_secs(5),
            choke_stall_timeout: Duration::from_secs(8),
            min_bps: 64.0 * 1024.0,
            median_fraction: 0.15,
            evict_cooldown: Duration::from_secs(30),
        }
    }
}

#[doc(hidden)]
#[derive(Debug, Clone)]
pub struct ActivePeerStats {
    pub connected_at: Instant,
    pub last_progress_at: Instant,
    pub last_sample_at: Instant,
    pub ema_bps: f64,
    pub ema_block_ms: f64,
    pub bytes_received: usize,
    pub peer_token: usize,
    pub choking: bool,
    pub evict_tx: Option<watch::Sender<bool>>,
}

#[derive(Debug, Clone)]
pub(crate) struct PeerScoreHistory {
    pub last_ema_bps: f64,
    pub bad_hash_strikes: u32,
    pub last_seen: Instant,
}

fn evict_oldest_history_entry(history: &mut HashMap<SocketAddr, PeerScoreHistory>) {
    if let Some(oldest_addr) = history
        .iter()
        .min_by_key(|(_, v)| v.last_seen)
        .map(|(&addr, _)| addr)
    {
        history.remove(&oldest_addr);
    }
}

#[doc(hidden)]
pub fn select_preemption_victim(
    active_peers: &HashMap<SocketAddr, ActivePeerStats>,
    connections_limit: usize,
    has_probe_candidate: bool,
    now: Instant,
    policy: &PreemptPolicy,
) -> Option<SocketAddr> {
    if !has_probe_candidate || active_peers.len() < connections_limit || active_peers.is_empty() {
        return None;
    }

    let mut warm_speeds: Vec<f64> = active_peers
        .values()
        .filter(|s| {
            now.saturating_duration_since(s.connected_at) >= policy.median_warmup && s.ema_bps > 0.0
        })
        .map(|s| s.ema_bps)
        .collect();
    warm_speeds.sort_by(f64::total_cmp);
    let median_bps = if warm_speeds.is_empty() {
        0.0
    } else if warm_speeds.len() % 2 == 1 {
        warm_speeds[warm_speeds.len() / 2]
    } else {
        let mid = warm_speeds.len() / 2;
        (warm_speeds[mid - 1] + warm_speeds[mid]) * 0.5
    };

    let active_count = active_peers.len();
    let mut best_victim: Option<(SocketAddr, &ActivePeerStats)> = None;
    for (&addr, stats) in active_peers {
        if now.saturating_duration_since(stats.connected_at) < policy.grace_period {
            continue;
        }
        if active_count >= 3 && median_bps > 0.0 && stats.ema_bps >= median_bps {
            continue;
        }
        let stalled_choke = stats.choking
            && now.saturating_duration_since(stats.last_progress_at) >= policy.choke_stall_timeout;
        let below_floor = stats.ema_bps < policy.min_bps;
        let far_below_median =
            median_bps > 0.0 && stats.ema_bps < median_bps * policy.median_fraction;

        if !(stalled_choke || below_floor || far_below_median) {
            continue;
        }

        let replace = match best_victim {
            None => true,
            Some((cur_addr, cur)) => match stats.ema_bps.total_cmp(&cur.ema_bps) {
                std::cmp::Ordering::Less => true,
                std::cmp::Ordering::Greater => false,
                std::cmp::Ordering::Equal => {
                    match stats.last_progress_at.cmp(&cur.last_progress_at) {
                        std::cmp::Ordering::Less => true,
                        std::cmp::Ordering::Greater => false,
                        std::cmp::Ordering::Equal => addr < cur_addr,
                    }
                }
            },
        };
        if replace {
            best_victim = Some((addr, stats));
        }
    }
    best_victim.map(|(addr, _)| addr)
}

pub(crate) fn rank_peer_candidates(
    known_peers: &HashSet<SocketAddr>,
    connecting_peers: &HashSet<SocketAddr>,
    backoff_until: &HashMap<SocketAddr, Instant>,
    peer_history: &HashMap<SocketAddr, PeerScoreHistory>,
    now: Instant,
) -> Vec<SocketAddr> {
    const PROVEN_FAST_FLOOR_BPS: f64 = 64.0 * 1024.0;
    let mut eligible: Vec<(u8, u32, f64, SocketAddr)> = known_peers
        .iter()
        .copied()
        .filter(|addr| {
            !connecting_peers.contains(addr)
                && !backoff_until.get(addr).is_some_and(|until| *until > now)
        })
        .map(|addr| {
            let (tier, strikes, score) = match peer_history.get(&addr) {
                Some(h) if h.last_ema_bps >= PROVEN_FAST_FLOOR_BPS => {
                    (0u8, h.bad_hash_strikes, h.last_ema_bps)
                }
                Some(h) if h.last_ema_bps > 0.0 || h.bad_hash_strikes > 0 => {
                    (2u8, h.bad_hash_strikes, h.last_ema_bps)
                }
                _ => (1u8, 0, 0.0),
            };
            (tier, strikes, score, addr)
        })
        .collect();
    eligible.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| b.2.total_cmp(&a.2))
            .then_with(|| a.3.cmp(&b.3))
    });
    eligible.into_iter().map(|(_, _, _, addr)| addr).collect()
}

struct ActivePeerGuard {
    rt: Arc<TorrentRuntime>,
    addr: SocketAddr,
}

impl ActivePeerGuard {
    fn new(
        rt: Arc<TorrentRuntime>,
        addr: SocketAddr,
        evict_tx: Option<watch::Sender<bool>>,
    ) -> Self {
        let now = Instant::now();
        rt.active_peers.fetch_add(1, Ordering::Relaxed);
        rt.active_peer_stats
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                addr,
                ActivePeerStats {
                    connected_at: now,
                    last_progress_at: now,
                    last_sample_at: now,
                    ema_bps: 0.0,
                    ema_block_ms: 0.0,
                    bytes_received: 0,
                    peer_token: 0,
                    choking: true,
                    evict_tx,
                },
            );
        Self { rt, addr }
    }
}

impl Drop for ActivePeerGuard {
    fn drop(&mut self) {
        let mut cur = self.rt.active_peers.load(Ordering::Relaxed);
        loop {
            let next = cur.saturating_sub(1);
            match self.rt.active_peers.compare_exchange_weak(
                cur,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(actual) => cur = actual,
            }
        }
        self.rt
            .connecting_peers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.addr);
        let removed_stats = self
            .rt
            .active_peer_stats
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.addr);
        if let Some(stats) = removed_stats {
            let now = Instant::now();
            if stats.peer_token != 0 {
                let mut recent = self
                    .rt
                    .recent_tokens
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if recent.len() >= RECENT_TOKENS_MAX {
                    recent.retain(|_, (_, ts)| {
                        now.saturating_duration_since(*ts) <= RECENT_TOKENS_TTL
                    });
                    if recent.len() >= RECENT_TOKENS_MAX
                        && let Some(oldest_tok) = recent
                            .iter()
                            .min_by_key(|(_, (_, ts))| *ts)
                            .map(|(&tok, _)| tok)
                    {
                        recent.remove(&oldest_tok);
                    }
                }
                recent.insert(stats.peer_token, (self.addr, now));
            }
            if stats.ema_bps > 0.0 {
                let mut hist = self
                    .rt
                    .peer_history
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if !hist.contains_key(&self.addr) && hist.len() >= PEER_HISTORY_MAX {
                    evict_oldest_history_entry(&mut hist);
                }
                hist.entry(self.addr)
                    .and_modify(|e| {
                        e.last_ema_bps = stats.ema_bps;
                        e.last_seen = now;
                    })
                    .or_insert(PeerScoreHistory {
                        last_ema_bps: stats.ema_bps,
                        bad_hash_strikes: 0,
                        last_seen: now,
                    });
            }
        }
    }
}

fn unix_secs_now() -> usize {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as usize)
        .unwrap_or(0)
}

pub(crate) fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Ok(existing) = std::fs::read(path)
        && existing == bytes
    {
        return Ok(());
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_else(|| std::borrow::Cow::Borrowed("file"));
    static TMP_SEQ: AtomicUsize = AtomicUsize::new(0);
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_file_name(format!("{file_name}.tmp.{}.{seq}", std::process::id()));
    let write_res = (|| -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

fn write_if_changed(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write_bytes_atomic(path, bytes)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StreamSettings {
    pub cache_size_mb: usize,
    pub readahead_pieces: usize,
    pub connections_limit: usize,
    pub max_total_peers: usize,
    pub enable_dht: bool,
    pub enable_dlna: bool,
    pub disk_cache_path: String,
    pub disconnect_timeout_secs: usize,
    pub direct_bypass: bool,
    pub proxy_url: String,
    pub username: String,
    pub password: String,
    pub preload_cache_pct: usize,
    pub reader_readahead_pct: usize,
    pub remove_cache_on_drop: bool,
    pub friendly_name: String,
    pub enable_ipv6: bool,
    pub enable_lpd: bool,
    pub disable_pex: bool,
    pub disable_utp: bool,
    pub disable_upload: bool,
    pub download_rate_limit_kib: u32,
    pub upload_rate_limit_kib: u32,
    pub peers_listen_port: u16,
    pub retrackers_mode: u8,
    pub trackers_list_url: String,
    pub show_fs_active_torr: bool,
    pub responsive_mode: bool,
    pub read_only_db: bool,
}

impl Default for StreamSettings {
    fn default() -> Self {
        Self {
            cache_size_mb: 32,
            readahead_pieces: 8,
            connections_limit: 24,
            max_total_peers: 64,
            enable_dht: true,
            enable_dlna: false,
            disk_cache_path: String::new(),
            disconnect_timeout_secs: 45,
            direct_bypass: false,
            proxy_url: String::new(),
            username: String::new(),
            password: String::new(),
            preload_cache_pct: 50,
            reader_readahead_pct: 95,
            remove_cache_on_drop: false,
            friendly_name: String::new(),
            enable_ipv6: false,
            enable_lpd: false,
            disable_pex: false,
            disable_utp: false,
            disable_upload: true,
            download_rate_limit_kib: 0,
            upload_rate_limit_kib: 0,
            peers_listen_port: 0,
            retrackers_mode: 1,
            trackers_list_url: String::new(),
            show_fs_active_torr: true,
            responsive_mode: true,
            read_only_db: false,
        }
    }
}

impl StreamSettings {
    pub fn normalized(mut self) -> Self {
        self.cache_size_mb = self.cache_size_mb.clamp(4, 512);
        self.readahead_pieces = self.readahead_pieces.clamp(2, 64);
        self.connections_limit = self.connections_limit.clamp(2, 128);
        self.max_total_peers = self.max_total_peers.clamp(4, 256);
        self.disconnect_timeout_secs = self.disconnect_timeout_secs.clamp(5, 3600);
        self.preload_cache_pct = self.preload_cache_pct.min(100);
        self.reader_readahead_pct = self.reader_readahead_pct.clamp(1, 100);
        self.download_rate_limit_kib = self.download_rate_limit_kib.min(1_000_000);
        self.upload_rate_limit_kib = self.upload_rate_limit_kib.min(1_000_000);
        self.retrackers_mode = self.retrackers_mode.min(3);
        self.proxy_url = self.proxy_url.trim().to_string();
        self
    }
}

pub(crate) fn merge_stream_settings_patch(
    mut cur: StreamSettings,
    patch: &serde_json::Value,
) -> StreamSettings {
    use serde_json::Value;
    if let Some(mb) = patch.get("cache_size_mb").and_then(Value::as_u64) {
        cur.cache_size_mb = mb as usize;
    } else if let Some(bytes) = patch.get("CacheSize").and_then(Value::as_u64) {
        cur.cache_size_mb = bytes.div_ceil(1024 * 1024).max(1) as usize;
    }
    if let Some(v) = patch.get("readahead_pieces").and_then(Value::as_u64) {
        cur.readahead_pieces = v as usize;
    }
    if let Some(v) = patch
        .get("preload_cache_pct")
        .or_else(|| patch.get("PreloadCache"))
        .and_then(Value::as_u64)
    {
        cur.preload_cache_pct = v as usize;
    }
    if let Some(v) = patch
        .get("reader_readahead_pct")
        .or_else(|| patch.get("ReaderReadAHead"))
        .and_then(Value::as_u64)
    {
        cur.reader_readahead_pct = v as usize;
    }
    if let Some(v) = patch
        .get("connections_limit")
        .or_else(|| patch.get("ConnectionsLimit"))
        .and_then(Value::as_u64)
    {
        cur.connections_limit = v as usize;
    }
    if let Some(v) = patch.get("max_total_peers").and_then(Value::as_u64) {
        cur.max_total_peers = v as usize;
    }
    if let Some(v) = patch.get("enable_dht").and_then(Value::as_bool) {
        cur.enable_dht = v;
    } else if let Some(v) = patch.get("DisableDHT").and_then(Value::as_bool) {
        cur.enable_dht = !v;
    }
    if let Some(v) = patch
        .get("enable_dlna")
        .or_else(|| patch.get("EnableDLNA"))
        .and_then(Value::as_bool)
    {
        cur.enable_dlna = v;
    }
    if let Some(v) = patch
        .get("disk_cache_path")
        .or_else(|| patch.get("TorrentsSavePath"))
        .and_then(Value::as_str)
    {
        cur.disk_cache_path = v.trim().to_string();
    } else if patch.get("UseDisk").and_then(Value::as_bool) == Some(false) {
        cur.disk_cache_path.clear();
    }
    if let Some(v) = patch.get("disconnect_timeout_secs").and_then(Value::as_u64) {
        cur.disconnect_timeout_secs = v as usize;
    }
    if let Some(v) = patch.get("direct_bypass").and_then(Value::as_bool) {
        cur.direct_bypass = v;
    }
    if let Some(v) = patch.get("username").and_then(Value::as_str) {
        cur.username = v.to_string();
    }
    if let Some(v) = patch.get("password").and_then(Value::as_str) {
        cur.password = v.to_string();
    }
    if let Some(v) = patch
        .get("remove_cache_on_drop")
        .or_else(|| patch.get("RemoveCacheOnDrop"))
        .and_then(Value::as_bool)
    {
        cur.remove_cache_on_drop = v;
    }
    if let Some(v) = patch
        .get("friendly_name")
        .or_else(|| patch.get("FriendlyName"))
        .and_then(Value::as_str)
    {
        cur.friendly_name = v.trim().to_string();
    }
    if let Some(v) = patch
        .get("enable_ipv6")
        .or_else(|| patch.get("EnableIPv6"))
        .and_then(Value::as_bool)
    {
        cur.enable_ipv6 = v;
    }
    if let Some(v) = patch
        .get("enable_lpd")
        .or_else(|| patch.get("EnableLPD"))
        .and_then(Value::as_bool)
    {
        cur.enable_lpd = v;
    }
    if let Some(v) = patch
        .get("disable_pex")
        .or_else(|| patch.get("DisablePEX"))
        .and_then(Value::as_bool)
    {
        cur.disable_pex = v;
    }
    if let Some(v) = patch
        .get("disable_utp")
        .or_else(|| patch.get("DisableUTP"))
        .and_then(Value::as_bool)
    {
        cur.disable_utp = v;
    }
    if let Some(v) = patch
        .get("disable_upload")
        .or_else(|| patch.get("DisableUpload"))
        .and_then(Value::as_bool)
    {
        cur.disable_upload = v;
    }
    if let Some(v) = patch
        .get("download_rate_limit_kib")
        .or_else(|| patch.get("DownloadRateLimit"))
        .and_then(Value::as_u64)
    {
        cur.download_rate_limit_kib = v.min(1_000_000) as u32;
    }
    if let Some(v) = patch
        .get("upload_rate_limit_kib")
        .or_else(|| patch.get("UploadRateLimit"))
        .and_then(Value::as_u64)
    {
        cur.upload_rate_limit_kib = v.min(1_000_000) as u32;
    }
    if let Some(v) = patch
        .get("peers_listen_port")
        .or_else(|| patch.get("PeersListenPort"))
        .and_then(Value::as_u64)
    {
        cur.peers_listen_port = v.min(u16::MAX as u64) as u16;
    }
    if let Some(v) = patch
        .get("retrackers_mode")
        .or_else(|| patch.get("RetrackersMode"))
        .and_then(Value::as_u64)
    {
        cur.retrackers_mode = v.min(3) as u8;
    }
    if let Some(v) = patch
        .get("trackers_list_url")
        .or_else(|| patch.get("TrackersListUrl"))
        .and_then(Value::as_str)
    {
        cur.trackers_list_url = v.trim().to_string();
    }
    if let Some(v) = patch
        .get("show_fs_active_torr")
        .or_else(|| patch.get("ShowFSActiveTorr"))
        .and_then(Value::as_bool)
    {
        cur.show_fs_active_torr = v;
    }
    if let Some(v) = patch
        .get("responsive_mode")
        .or_else(|| patch.get("ResponsiveMode"))
        .and_then(Value::as_bool)
    {
        cur.responsive_mode = v;
    }
    if let Some(v) = patch
        .get("read_only_db")
        .or_else(|| patch.get("ReadOnlyDB"))
        .and_then(Value::as_bool)
    {
        cur.read_only_db = v;
    }
    if let Some(v) = patch
        .get("proxy_url")
        .or_else(|| patch.get("ProxyURL"))
        .and_then(Value::as_str)
    {
        cur.proxy_url = v.trim().to_string();
    }
    cur.normalized()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImportSummary {
    pub imported_torrents: usize,
    pub imported_viewed: usize,
    pub settings_updated: bool,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedTorrentRecord {
    pub hash: String,
    pub title: String,
    #[serde(default)]
    pub poster: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub data: String,
    pub link: String,
    #[serde(default)]
    pub timestamp: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TorrentPublicStatus {
    pub hash: String,
    pub title: String,
    pub name: String,
    pub poster: String,
    pub category: String,
    pub data: String,
    pub timestamp: usize,
    pub torrent_size: u64,
    pub piece_length: usize,
    pub stat: u8, // 0=added, 1=getting_info, 2=preloading, 3=working, 4=closed
    pub stat_string: String,
    pub active_peers: usize,
    pub total_peers: usize,
    pub download_speed: usize,
    pub bytes_downloaded: usize,
    pub cached_bytes: usize,
    pub preloaded_bytes: usize,
    pub preload_size: usize,
    pub file_stats: Vec<TorrentFileInfo>,
    pub files: Vec<TorrentFileInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ViewedEntry {
    pub hash: String,
    pub file_index: usize,
    #[serde(default)]
    pub position_secs: u64,
    #[serde(default)]
    pub duration_secs: u64,
}

#[derive(Debug, Clone, Default)]
pub struct TorrentExtra<'a> {
    pub title: Option<&'a str>,
    pub poster: Option<&'a str>,
    pub category: Option<&'a str>,
    pub data: Option<&'a str>,
}

pub struct TorrentRuntime {
    hash: String,
    info_hash: [u8; 20],
    title: StdMutex<String>,
    poster: StdMutex<String>,
    category: StdMutex<String>,
    data: StdMutex<String>,
    link: StdMutex<String>,
    trackers: StdMutex<Vec<String>>,
    timestamp: usize,
    meta: RwLock<Option<Arc<TorrentMeta>>>,
    storage: RwLock<Option<Arc<PieceStorage>>>,
    meta_notify: Arc<Notify>,
    known_peers: StdMutex<HashSet<SocketAddr>>,
    connecting_peers: StdMutex<HashSet<SocketAddr>>,
    peer_backoff_until: StdMutex<HashMap<SocketAddr, Instant>>,
    active_peer_stats: StdMutex<HashMap<SocketAddr, ActivePeerStats>>,
    peer_history: StdMutex<HashMap<SocketAddr, PeerScoreHistory>>,
    recent_tokens: StdMutex<HashMap<usize, (SocketAddr, Instant)>>,
    preempt_policy: StdMutex<PreemptPolicy>,
    active_peers: Arc<AtomicUsize>,
    swarm_active: AtomicBool,
    last_activity_unix: AtomicUsize,
    speed_sample: StdMutex<(Instant, usize, usize)>, // (last_instant, last_bytes, bytes_per_sec)
    swarm_stop_tx: StdMutex<Option<watch::Sender<bool>>>,
    preload_stop_tx: StdMutex<Option<watch::Sender<bool>>>,
    preload_gen: AtomicUsize,
}

pub fn compute_preload_budget_bytes(
    cache_bytes: usize,
    preload_pct: usize,
    file_len: u64,
) -> usize {
    if preload_pct == 0 || cache_bytes == 0 || file_len == 0 {
        return 0;
    }
    let pct_cap = cache_bytes.saturating_mul(preload_pct.min(100)) / 100;
    let quarter_cap = cache_bytes / 4;
    let cap = pct_cap.min(quarter_cap);
    (cap as u64).min(file_len) as usize
}

impl TorrentRuntime {
    #[doc(hidden)]
    pub fn add_known_peer(&self, addr: SocketAddr) {
        self.known_peers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(addr);
    }

    #[doc(hidden)]
    pub fn set_preempt_policy(&self, policy: PreemptPolicy) {
        *self
            .preempt_policy
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = policy;
    }

    #[doc(hidden)]
    pub fn active_peer_count(&self) -> usize {
        self.active_peers.load(Ordering::Relaxed)
    }

    #[doc(hidden)]
    pub async fn storage_arc(&self) -> Option<Arc<PieceStorage>> {
        self.storage.read().await.clone()
    }

    fn touch(&self) {
        self.last_activity_unix
            .store(unix_secs_now(), Ordering::Relaxed);
    }

    fn cancel_preload(&self) {
        if let Some(tx) = self
            .preload_stop_tx
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            let _ = tx.send(true);
        }
    }

    pub(crate) fn process_bad_hash_contributors(
        &self,
        events: Vec<(usize, Vec<usize>)>,
        now: Instant,
    ) {
        if events.is_empty() {
            return;
        }
        let mut offending_addrs: Vec<SocketAddr> = Vec::new();
        {
            let active = self
                .active_peer_stats
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let mut recent = self.recent_tokens.lock().unwrap_or_else(|e| e.into_inner());
            recent.retain(|_, (_, ts)| now.saturating_duration_since(*ts) <= RECENT_TOKENS_TTL);
            for (_piece_idx, tokens) in events {
                let mut seen_in_piece = HashSet::new();
                for tok in tokens {
                    if !seen_in_piece.insert(tok) {
                        continue;
                    }
                    if let Some((&addr, _)) = active.iter().find(|(_, st)| st.peer_token == tok) {
                        offending_addrs.push(addr);
                    } else if let Some(&(addr, ts)) = recent.get(&tok)
                        && now.saturating_duration_since(ts) <= RECENT_TOKENS_TTL
                    {
                        offending_addrs.push(addr);
                    }
                }
            }
        }
        if offending_addrs.is_empty() {
            return;
        }

        let mut to_evict: Vec<watch::Sender<bool>> = Vec::new();
        for addr in offending_addrs {
            let strikes = {
                let mut hist = self.peer_history.lock().unwrap_or_else(|e| e.into_inner());
                if !hist.contains_key(&addr) && hist.len() >= PEER_HISTORY_MAX {
                    evict_oldest_history_entry(&mut hist);
                }
                let entry = hist.entry(addr).or_insert(PeerScoreHistory {
                    last_ema_bps: 0.0,
                    bad_hash_strikes: 0,
                    last_seen: now,
                });
                entry.bad_hash_strikes = entry.bad_hash_strikes.saturating_add(1);
                entry.last_seen = now;
                entry.bad_hash_strikes
            };
            let penalty = if strikes <= 1 {
                Duration::from_secs(60)
            } else {
                Duration::from_secs(300)
            };
            let until = now + penalty;
            {
                let mut backoff = self
                    .peer_backoff_until
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                backoff
                    .entry(addr)
                    .and_modify(|cur| {
                        if *cur < until {
                            *cur = until;
                        }
                    })
                    .or_insert(until);
            }
            if let Some(tx) = self
                .active_peer_stats
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&addr)
                .and_then(|st| st.evict_tx.clone())
            {
                to_evict.push(tx);
            }
        }
        for tx in to_evict {
            let _ = tx.send(true);
        }
    }

    fn current_speed_bps(&self, total_bytes: usize) -> usize {
        let mut g = self.speed_sample.lock().unwrap_or_else(|e| e.into_inner());
        let elapsed = g.0.elapsed();
        if elapsed >= Duration::from_secs(1) {
            let delta = total_bytes.saturating_sub(g.1);
            let secs = elapsed.as_secs_f64().max(0.1);
            let bps = ((delta as f64) / secs) as usize;
            *g = (Instant::now(), total_bytes, bps);
            bps
        } else {
            g.2
        }
    }

    async fn public_status(&self, cache_bytes: usize, preload_pct: usize) -> TorrentPublicStatus {
        let meta_opt = self.meta.read().await.clone();
        let storage_opt = self.storage.read().await.clone();
        let title = self.title.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let poster = self
            .poster
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let category = self
            .category
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let data = self.data.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let total_peers = self
            .known_peers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len();
        let active_peers = self.active_peers.load(Ordering::Relaxed);
        let working = self.swarm_active.load(Ordering::Relaxed);

        let (name, torrent_size, piece_length, files) = match meta_opt {
            Some(ref m) => (
                m.name.clone(),
                m.total_size,
                m.piece_length,
                m.files.clone(),
            ),
            None => (title.clone(), 0, 0, Vec::new()),
        };

        let (bytes_downloaded, cached_bytes) = match storage_opt {
            Some(ref st) => (st.downloaded_bytes(), st.cached_bytes()),
            None => (0, 0),
        };
        let speed = self.current_speed_bps(bytes_downloaded);

        let preloading = self
            .preload_stop_tx
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some();
        let (stat, stat_string) = if !working {
            (4, "Closed".to_string())
        } else if files.is_empty() {
            (1, "Getting metadata".to_string())
        } else if preloading {
            (2, "Preloading".to_string())
        } else if cached_bytes > 0 {
            (3, "Working".to_string())
        } else {
            (2, "Preloading".to_string())
        };

        let preload_size = compute_preload_budget_bytes(
            cache_bytes,
            preload_pct,
            if torrent_size > 0 {
                torrent_size
            } else {
                u64::MAX
            },
        );

        TorrentPublicStatus {
            hash: self.hash.clone(),
            title,
            name,
            poster,
            category,
            data,
            timestamp: self.timestamp,
            torrent_size,
            piece_length,
            stat,
            stat_string,
            active_peers,
            total_peers,
            download_speed: speed,
            bytes_downloaded,
            cached_bytes,
            preloaded_bytes: cached_bytes,
            preload_size,
            file_stats: files.clone(),
            files,
        }
    }
}

pub struct StreamEngine {
    peer_id: [u8; 20],
    listen_port: u16,
    data_dir: Option<PathBuf>,
    read_only: bool,
    settings: RwLock<StreamSettings>,
    cache_registry: Arc<GlobalCacheRegistry>,
    global_peer_sem: StdMutex<Arc<Semaphore>>,
    download_limiter: Arc<RateLimiter>,
    upload_limiter: Arc<RateLimiter>,
    retracker_cache: tokio::sync::Mutex<(Option<Instant>, String, Vec<String>)>,
    inbound_bt_stop: StdMutex<Option<(u16, watch::Sender<bool>)>>,
    torrents: RwLock<HashMap<String, Arc<TorrentRuntime>>>,
    viewed: RwLock<Vec<ViewedEntry>>,
    shutdown: watch::Sender<bool>,
}

impl StreamEngine {
    pub fn new(
        listen_port: u16,
        data_dir: Option<PathBuf>,
        read_only: bool,
        initial_settings: StreamSettings,
    ) -> Arc<Self> {
        let mut peer_id = [0u8; 20];
        peer_id[..8].copy_from_slice(b"-TS0100-");
        rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut peer_id[8..]);

        let mut loaded_settings = initial_settings.normalized();
        let mut initial_torrents = HashMap::new();
        let mut initial_viewed = Vec::new();

        if let Some(ref dir) = data_dir {
            if let Ok(raw) = std::fs::read_to_string(dir.join("settings.json"))
                && let Ok(parsed) = serde_json::from_str::<StreamSettings>(&raw)
            {
                loaded_settings = parsed.normalized();
            }
            if let Ok(raw) = std::fs::read_to_string(dir.join("viewed.json"))
                && let Ok(parsed) = serde_json::from_str::<Vec<ViewedEntry>>(&raw)
            {
                initial_viewed = parsed;
            }
            if let Ok(raw) = std::fs::read_to_string(dir.join("torrents.json"))
                && let Ok(records) = serde_json::from_str::<Vec<PersistedTorrentRecord>>(&raw)
            {
                for rec in records {
                    if let Ok(info_hash) = decode_hex_hash(&rec.hash) {
                        let trackers = if rec.link.starts_with("magnet:?") {
                            parse_magnet_uri(&rec.link)
                                .map(|m| m.trackers)
                                .unwrap_or_default()
                        } else {
                            Vec::new()
                        };
                        let hash_lower = rec.hash.to_ascii_lowercase();
                        let loaded_meta =
                            std::fs::read(dir.join("meta").join(format!("{hash_lower}.info")))
                                .ok()
                                .and_then(|raw_info| {
                                    parse_info_dict_bytes(
                                        &raw_info,
                                        Some(info_hash),
                                        trackers.clone(),
                                    )
                                    .ok()
                                })
                                .map(Arc::new);
                        let rt = Arc::new(TorrentRuntime {
                            hash: hash_lower,
                            info_hash,
                            title: StdMutex::new(rec.title),
                            poster: StdMutex::new(rec.poster),
                            category: StdMutex::new(rec.category),
                            data: StdMutex::new(rec.data),
                            link: StdMutex::new(rec.link),
                            trackers: StdMutex::new(trackers),
                            timestamp: rec.timestamp,
                            meta: RwLock::new(loaded_meta),
                            storage: RwLock::new(None),
                            meta_notify: Arc::new(Notify::new()),
                            known_peers: StdMutex::new(HashSet::new()),
                            connecting_peers: StdMutex::new(HashSet::new()),
                            peer_backoff_until: StdMutex::new(HashMap::new()),
                            active_peer_stats: StdMutex::new(HashMap::new()),
                            peer_history: StdMutex::new(HashMap::new()),
                            recent_tokens: StdMutex::new(HashMap::new()),
                            preempt_policy: StdMutex::new(PreemptPolicy::default()),
                            active_peers: Arc::new(AtomicUsize::new(0)),
                            swarm_active: AtomicBool::new(false),
                            last_activity_unix: AtomicUsize::new(unix_secs_now()),
                            speed_sample: StdMutex::new((Instant::now(), 0, 0)),
                            swarm_stop_tx: StdMutex::new(None),
                            preload_stop_tx: StdMutex::new(None),
                            preload_gen: AtomicUsize::new(0),
                        });
                        initial_torrents.insert(rt.hash.clone(), rt);
                    }
                }
            }
        }

        let sem = Arc::new(Semaphore::new(loaded_settings.max_total_peers));
        let cache_registry = GlobalCacheRegistry::new(loaded_settings.cache_size_mb * 1024 * 1024);
        let download_limiter = Arc::new(RateLimiter::new(loaded_settings.download_rate_limit_kib));
        let upload_limiter = Arc::new(RateLimiter::new(loaded_settings.upload_rate_limit_kib));
        let peers_listen_port = loaded_settings.peers_listen_port;
        let (shutdown, _) = watch::channel(false);

        let engine = Arc::new(Self {
            peer_id,
            listen_port,
            data_dir,
            read_only,
            settings: RwLock::new(loaded_settings),
            cache_registry,
            global_peer_sem: StdMutex::new(sem),
            download_limiter,
            upload_limiter,
            retracker_cache: tokio::sync::Mutex::new((None, String::new(), Vec::new())),
            inbound_bt_stop: StdMutex::new(None),
            torrents: RwLock::new(initial_torrents),
            viewed: RwLock::new(initial_viewed),
            shutdown,
        });

        engine.spawn_idle_reaper();
        if peers_listen_port > 0 && tokio::runtime::Handle::try_current().is_ok() {
            engine.sync_inbound_bt_listener(peers_listen_port);
        }
        engine
    }

    pub fn data_dir_path(&self) -> Option<&PathBuf> {
        self.data_dir.as_ref()
    }

    pub async fn is_read_only(&self) -> bool {
        self.read_only || self.settings.read().await.read_only_db
    }

    pub async fn is_read_only_db(&self) -> bool {
        self.settings.read().await.read_only_db
    }

    pub fn shutdown(&self) {
        let _ = self.shutdown.send(true);
        if let Ok(map) = self.torrents.try_read() {
            for rt in map.values() {
                rt.cancel_preload();
            }
        }
        if let Some((_, tx)) = self
            .inbound_bt_stop
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            let _ = tx.send(true);
        }
    }

    fn sync_inbound_bt_listener(self: &Arc<Self>, port: u16) {
        let mut guard = self
            .inbound_bt_stop
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some((cur_port, _)) = *guard
            && cur_port == port
        {
            return;
        }
        if let Some((_, old_tx)) = guard.take() {
            let _ = old_tx.send(true);
        }
        if port == 0 {
            return;
        }
        let (stop_tx, mut stop_rx) = watch::channel(false);
        *guard = Some((port, stop_tx));
        drop(guard);

        let eng = Arc::clone(self);
        tokio::spawn(async move {
            let Ok(listener) = tokio::net::TcpListener::bind(("0.0.0.0", port)).await else {
                return;
            };
            let mut global_sh = eng.shutdown.subscribe();
            loop {
                tokio::select! {
                    _ = stop_rx.changed() => break,
                    _ = global_sh.changed() => break,
                    accepted = listener.accept() => {
                        let Ok((mut stream, _peer_addr)) = accepted else { break };
                        let eng_c = Arc::clone(&eng);
                        let conn_stop = stop_rx.clone();
                        tokio::spawn(async move {
                            let Ok(peer_hs) = read_inbound_handshake(&mut stream).await else {
                                return;
                            };
                            let mut ih = [0u8; 20];
                            ih.copy_from_slice(&peer_hs[28..48]);
                            let hash = to_hex(&ih);
                            let Some(rt) = eng_c.torrents.read().await.get(&hash).cloned() else {
                                return;
                            };
                            let s = eng_c.get_settings().await;
                            let g_sem = eng_c
                                .global_peer_sem
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .clone();
                            let Ok(g_permit) = g_sem.try_acquire_owned() else {
                                return;
                            };
                            let t_sem = Arc::new(Semaphore::new(s.connections_limit));
                            let Ok(t_permit) = t_sem.try_acquire_owned() else {
                                return;
                            };
                            let cb = Arc::new(PeerCallbacks {
                                info_hash: rt.info_hash,
                                peer_id: eng_c.peer_id,
                                trackers: rt.trackers.lock().unwrap_or_else(|e| e.into_inner()).clone(),
                                direct_bypass: s.direct_bypass,
                                proxy_url: None,
                                disable_pex: s.disable_pex,
                                disable_utp: s.disable_utp,
                                enable_ipv6: s.enable_ipv6,
                                disable_upload: s.disable_upload,
                                download_limiter: Some(Arc::clone(&eng_c.download_limiter)),
                                upload_limiter: Some(Arc::clone(&eng_c.upload_limiter)),
                                get_storage: {
                                    let r = Arc::clone(&rt);
                                    Arc::new(move || r.storage.try_read().ok().and_then(|g| g.clone()))
                                },
                                on_metadata: Arc::new(|_| {}),
                                on_discovered_peers: {
                                    let r = Arc::clone(&rt);
                                    Arc::new(move |peers| {
                                        let mut g = r.known_peers.lock().unwrap_or_else(|e| e.into_inner());
                                        for p in peers {
                                            if g.len() < 512 {
                                                g.insert(p);
                                            }
                                        }
                                    })
                                },
                                on_peer_token: None,
                                on_peer_sample: None,
                                on_peer_choke: None,
                            });
                            let _ = serve_inbound_peer(stream, peer_hs, cb, g_permit, t_permit, conn_stop).await;
                        });
                    }
                }
            }
        });
    }

    fn spawn_idle_reaper(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        let mut rx = self.shutdown.subscribe();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = rx.changed() => break,
                    _ = tokio::time::sleep(Duration::from_secs(3)) => {}
                }
                let Some(eng) = weak.upgrade() else { break };
                let timeout = eng.settings.read().await.disconnect_timeout_secs;
                let mem_tight = eng
                    .cache_registry
                    .mem_available_bytes()
                    .is_some_and(|avail| avail < 48 * 1024 * 1024);
                let now = unix_secs_now();
                let runtimes: Vec<Arc<TorrentRuntime>> =
                    eng.torrents.read().await.values().cloned().collect();
                for rt in runtimes {
                    let st_opt = rt.storage.read().await.clone();
                    let active_readers = st_opt
                        .as_ref()
                        .map(|st| st.active_reader_count())
                        .unwrap_or(0);
                    if rt.swarm_active.load(Ordering::Relaxed) {
                        if active_readers > 0 {
                            continue;
                        }
                        let resolving_meta = rt.meta.read().await.is_none();
                        let last = rt.last_activity_unix.load(Ordering::Relaxed);
                        let idle_secs = now.saturating_sub(last);
                        let effective_timeout = if resolving_meta {
                            timeout.max(60)
                        } else {
                            timeout
                        };
                        if idle_secs >= effective_timeout
                            || (!resolving_meta && mem_tight && idle_secs >= 30)
                        {
                            eng.stop_swarm(&rt).await;
                        }
                    } else if active_readers == 0
                        && let Some(st) = st_opt
                        && st.ram_usage_bytes() > 0
                    {
                        let _ = st.clear_ram_cache();
                    }
                }
                let _ = eng.cache_registry.ensure_headroom(0, 0);
            }
        });
    }

    async fn persist_torrents(&self) {
        if self.read_only {
            return;
        }
        let Some(ref dir) = self.data_dir else {
            return;
        };
        let list: Vec<PersistedTorrentRecord> = {
            let map = self.torrents.read().await;
            let mut records: Vec<PersistedTorrentRecord> = map
                .values()
                .map(|rt| PersistedTorrentRecord {
                    hash: rt.hash.clone(),
                    title: rt.title.lock().unwrap_or_else(|e| e.into_inner()).clone(),
                    poster: rt.poster.lock().unwrap_or_else(|e| e.into_inner()).clone(),
                    category: rt
                        .category
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clone(),
                    data: rt.data.lock().unwrap_or_else(|e| e.into_inner()).clone(),
                    link: rt.link.lock().unwrap_or_else(|e| e.into_inner()).clone(),
                    timestamp: rt.timestamp,
                })
                .collect();
            records.sort_by(|a, b| a.hash.cmp(&b.hash));
            records
        };
        if let Ok(json) = serde_json::to_vec_pretty(&list) {
            let _ = write_if_changed(&dir.join("torrents.json"), &json);
        }
    }

    async fn persist_settings(&self, s: &StreamSettings) {
        if self.read_only {
            return;
        }
        let Some(ref dir) = self.data_dir else {
            return;
        };
        if let Ok(json) = serde_json::to_vec_pretty(s) {
            let _ = write_if_changed(&dir.join("settings.json"), &json);
        }
    }

    async fn persist_viewed(&self) {
        if self.read_only {
            return;
        }
        let Some(ref dir) = self.data_dir else {
            return;
        };
        let list = self.viewed.read().await.clone();
        if let Ok(json) = serde_json::to_vec_pretty(&list) {
            let _ = write_if_changed(&dir.join("viewed.json"), &json);
        }
    }

    #[doc(hidden)]
    pub async fn torrent_runtime(&self, hash: &str) -> Option<Arc<TorrentRuntime>> {
        let key = hash.trim().to_ascii_lowercase();
        self.torrents.read().await.get(&key).cloned()
    }

    pub async fn get_settings(&self) -> StreamSettings {
        self.settings.read().await.clone()
    }

    pub async fn update_settings(self: &Arc<Self>, next: StreamSettings) -> Result<StreamSettings> {
        let mut clean = next.normalized();
        if !clean.disk_cache_path.trim().is_empty() {
            let p = Path::new(clean.disk_cache_path.trim());
            #[cfg(all(target_os = "linux", not(test)))]
            let (mounts, enforce) = (
                std::fs::read_to_string("/proc/mounts").unwrap_or_default(),
                true,
            );
            #[cfg(not(all(target_os = "linux", not(test))))]
            let (mounts, enforce) = (String::new(), false);
            if let Err(e) = is_safe_disk_cache_path_with_mounts(p, &mounts, enforce) {
                bail!("{e}");
            }
        } else {
            clean.disk_cache_path.clear();
        }

        {
            let mut g = self.settings.write().await;
            *g = clean.clone();
        }
        *self
            .global_peer_sem
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Arc::new(Semaphore::new(clean.max_total_peers));
        self.download_limiter
            .set_rate_kib(clean.download_rate_limit_kib);
        self.upload_limiter
            .set_rate_kib(clean.upload_rate_limit_kib);
        if tokio::runtime::Handle::try_current().is_ok() {
            self.sync_inbound_bt_listener(clean.peers_listen_port);
        }

        let cache_bytes = clean.cache_size_mb * 1024 * 1024;
        self.cache_registry.set_configured_budget(cache_bytes);
        let runtimes: Vec<Arc<TorrentRuntime>> =
            self.torrents.read().await.values().cloned().collect();
        for rt in runtimes {
            if let Some(st) = rt.storage.read().await.as_ref() {
                st.set_limits(cache_bytes, clean.readahead_pieces);
                st.set_readahead_pct(clean.reader_readahead_pct);
                st.set_responsive_mode(clean.responsive_mode);
            }
        }
        let _ = self.cache_registry.ensure_headroom(0, 0);

        self.persist_settings(&clean).await;
        Ok(clean)
    }

    pub async fn reset_settings(self: &Arc<Self>) -> StreamSettings {
        let def = StreamSettings::default();
        let _ = self.update_settings(def.clone()).await;
        def
    }

    fn persist_meta_info(&self, hash: &str, raw_info: &[u8]) {
        if self.read_only || raw_info.is_empty() {
            return;
        }
        let Some(ref dir) = self.data_dir else {
            return;
        };
        let path = dir.join("meta").join(format!("{hash}.info"));
        let _ = write_if_changed(&path, raw_info);
    }

    fn delete_meta_and_disk_cache(&self, disk_cache_path: &str, hash: &str) {
        if let Some(ref dir) = self.data_dir {
            let _ = std::fs::remove_file(dir.join("meta").join(format!("{hash}.info")));
        }
        let trimmed = disk_cache_path.trim();
        if !trimmed.is_empty() {
            let _ = std::fs::remove_dir_all(PathBuf::from(trimmed).join(hash));
        }
    }

    fn resolve_disk_dir_for_torrent(&self, s: &StreamSettings, hash: &str) -> Option<PathBuf> {
        let raw = s.disk_cache_path.trim();
        if raw.is_empty() {
            return None;
        }
        Some(PathBuf::from(raw).join(hash))
    }

    async fn ensure_storage_for_meta(&self, rt: &Arc<TorrentRuntime>, meta: TorrentMeta) {
        self.persist_meta_info(&rt.hash, &meta.raw_info);
        let s = self.get_settings().await;
        let disk_dir = self.resolve_disk_dir_for_torrent(&s, &rt.hash);
        let storage = PieceStorage::new_with_registry(
            Arc::new(meta.clone()),
            s.cache_size_mb * 1024 * 1024,
            s.readahead_pieces,
            disk_dir,
            Arc::clone(&self.cache_registry),
        );
        storage.set_readahead_pct(s.reader_readahead_pct);
        storage.set_responsive_mode(s.responsive_mode);
        {
            let mut m_lock = rt.meta.write().await;
            *m_lock = Some(Arc::new(meta.clone()));
        }
        {
            let mut s_lock = rt.storage.write().await;
            *s_lock = Some(storage);
        }
        let mut t_guard = rt.title.lock().unwrap_or_else(|e| e.into_inner());
        if t_guard.is_empty() || *t_guard == rt.hash {
            *t_guard = meta.name.clone();
        }
        rt.meta_notify.notify_waiters();
    }

    pub async fn add_torrent(
        self: &Arc<Self>,
        link: &str,
        extra: TorrentExtra<'_>,
        torrent_bytes: Option<&[u8]>,
        save: bool,
    ) -> Result<TorrentPublicStatus> {
        let trimmed_link = link.trim();
        let mut parsed_meta: Option<TorrentMeta> = None;
        let trackers: Vec<String>;
        let derived_name: String;
        let (hash_hex, info_hash) = if let Some(raw_bytes) = torrent_bytes {
            let meta = parse_torrent_bytes(raw_bytes)?;
            let hex = meta.hash_hex.clone();
            let ih = meta.info_hash;
            trackers = meta.trackers.clone();
            derived_name = meta.name.clone();
            parsed_meta = Some(meta);
            (hex, ih)
        } else if let Some(b64) = trimmed_link.strip_prefix("base64:") {
            let decoded = BASE64_STD.decode(b64.trim())?;
            let meta = parse_torrent_bytes(&decoded)?;
            let hex = meta.hash_hex.clone();
            let ih = meta.info_hash;
            trackers = meta.trackers.clone();
            derived_name = meta.name.clone();
            parsed_meta = Some(meta);
            (hex, ih)
        } else if trimmed_link.starts_with("magnet:?") {
            let mag = parse_magnet_uri(trimmed_link)?;
            trackers = mag.trackers;
            derived_name = mag.name;
            (mag.hash_hex, mag.info_hash)
        } else if trimmed_link.starts_with("http://") || trimmed_link.starts_with("https://") {
            let (direct_bypass, proxy_url) = {
                let s = self.settings.read().await;
                (s.direct_bypass, s.proxy_url.clone())
            };
            let proxy_opt = Some(proxy_url.trim()).filter(|p| !p.is_empty());
            let bytes = fetch_http_bytes_checked(trimmed_link, direct_bypass, proxy_opt).await?;
            let meta = parse_torrent_bytes(&bytes)?;
            let hex = meta.hash_hex.clone();
            let ih = meta.info_hash;
            trackers = meta.trackers.clone();
            derived_name = meta.name.clone();
            parsed_meta = Some(meta);
            (hex, ih)
        } else if trimmed_link.len() == 40 && trimmed_link.bytes().all(|b| b.is_ascii_hexdigit()) {
            let ih = decode_hex_hash(trimmed_link)?;
            let hex = to_hex(&ih);
            trackers = Vec::new();
            derived_name = hex.clone();
            (hex, ih)
        } else {
            bail!("unsupported torrent source: {trimmed_link}");
        };

        let existing = self.torrents.read().await.get(&hash_hex).cloned();
        let rt = if let Some(found) = existing {
            if let Some(t) = extra.title.map(str::trim).filter(|s| !s.is_empty()) {
                *found.title.lock().unwrap_or_else(|e| e.into_inner()) = t.to_string();
            }
            if let Some(p) = extra.poster.map(str::trim).filter(|s| !s.is_empty()) {
                *found.poster.lock().unwrap_or_else(|e| e.into_inner()) = p.to_string();
            }
            if let Some(c) = extra.category.map(str::trim).filter(|s| !s.is_empty()) {
                *found.category.lock().unwrap_or_else(|e| e.into_inner()) = c.to_string();
            }
            if let Some(d) = extra.data {
                *found.data.lock().unwrap_or_else(|e| e.into_inner()) = d.to_string();
            }
            if !trackers.is_empty() {
                let mut tr_g = found.trackers.lock().unwrap_or_else(|e| e.into_inner());
                for tr in trackers {
                    if !tr_g.contains(&tr) {
                        tr_g.push(tr);
                    }
                }
            }
            found
        } else {
            let eff_title = extra
                .title
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    if derived_name.is_empty() {
                        hash_hex.clone()
                    } else {
                        derived_name
                    }
                });
            let eff_link = if trimmed_link.is_empty() {
                format!("magnet:?xt=urn:btih:{hash_hex}")
            } else {
                trimmed_link.to_string()
            };
            let rt = Arc::new(TorrentRuntime {
                hash: hash_hex.clone(),
                info_hash,
                title: StdMutex::new(eff_title),
                poster: StdMutex::new(extra.poster.unwrap_or("").trim().to_string()),
                category: StdMutex::new(extra.category.unwrap_or("").trim().to_string()),
                data: StdMutex::new(extra.data.unwrap_or("").to_string()),
                link: StdMutex::new(eff_link),
                trackers: StdMutex::new(trackers),
                timestamp: unix_secs_now(),
                meta: RwLock::new(None),
                storage: RwLock::new(None),
                meta_notify: Arc::new(Notify::new()),
                known_peers: StdMutex::new(HashSet::new()),
                connecting_peers: StdMutex::new(HashSet::new()),
                peer_backoff_until: StdMutex::new(HashMap::new()),
                active_peer_stats: StdMutex::new(HashMap::new()),
                peer_history: StdMutex::new(HashMap::new()),
                recent_tokens: StdMutex::new(HashMap::new()),
                preempt_policy: StdMutex::new(PreemptPolicy::default()),
                active_peers: Arc::new(AtomicUsize::new(0)),
                swarm_active: AtomicBool::new(false),
                last_activity_unix: AtomicUsize::new(unix_secs_now()),
                speed_sample: StdMutex::new((Instant::now(), 0, 0)),
                swarm_stop_tx: StdMutex::new(None),
                preload_stop_tx: StdMutex::new(None),
                preload_gen: AtomicUsize::new(0),
            });
            self.torrents
                .write()
                .await
                .insert(hash_hex.clone(), Arc::clone(&rt));
            rt
        };

        if let Some(meta) = parsed_meta
            && rt.meta.read().await.is_none()
        {
            self.ensure_storage_for_meta(&rt, meta).await;
        }

        if save {
            self.persist_torrents().await;
        }

        if rt.meta.read().await.is_none() {
            let _ = self.ensure_swarm_started(&rt.hash).await;
        }

        let s = self.get_settings().await;
        Ok(rt
            .public_status(s.cache_size_mb * 1024 * 1024, s.preload_cache_pct)
            .await)
    }

    pub async fn get_torrent(&self, hash: &str) -> Option<TorrentPublicStatus> {
        let key = hash.trim().to_ascii_lowercase();
        let rt = self.torrents.read().await.get(&key).cloned()?;
        let s = self.get_settings().await;
        Some(
            rt.public_status(s.cache_size_mb * 1024 * 1024, s.preload_cache_pct)
                .await,
        )
    }

    /// Fetch torrent status for API callers (`POST /torrents` get, `?stat`),
    /// starting the swarm and briefly waiting for BEP-9 metadata on magnets.
    pub async fn get_torrent_for_api(
        self: &Arc<Self>,
        hash: &str,
        meta_wait: Duration,
    ) -> Option<TorrentPublicStatus> {
        let key = hash.trim().to_ascii_lowercase();
        let rt = self.torrents.read().await.get(&key).cloned()?;
        rt.touch();
        let s = self.get_settings().await;
        if rt.meta.read().await.is_none() && !meta_wait.is_zero() {
            let has_discovery_source = s.enable_dht
                || s.enable_lpd
                || !rt
                    .trackers
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .is_empty()
                || !rt
                    .known_peers
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .is_empty();
            if has_discovery_source && self.ensure_swarm_started(&key).await.is_ok() {
                let deadline = tokio::time::Instant::now() + meta_wait;
                while rt.meta.read().await.is_none() {
                    let now = tokio::time::Instant::now();
                    if now >= deadline {
                        break;
                    }
                    let _ = tokio::time::timeout(deadline - now, rt.meta_notify.notified()).await;
                }
            }
        }
        Some(
            rt.public_status(s.cache_size_mb * 1024 * 1024, s.preload_cache_pct)
                .await,
        )
    }

    pub async fn list_torrents(&self) -> Vec<TorrentPublicStatus> {
        let s = self.get_settings().await;
        let cache_bytes = s.cache_size_mb * 1024 * 1024;
        let runtimes: Vec<Arc<TorrentRuntime>> =
            self.torrents.read().await.values().cloned().collect();
        let mut out = Vec::with_capacity(runtimes.len());
        for rt in runtimes {
            out.push(rt.public_status(cache_bytes, s.preload_cache_pct).await);
        }
        out.sort_by(|a, b| {
            b.timestamp
                .cmp(&a.timestamp)
                .then_with(|| a.hash.cmp(&b.hash))
        });
        out
    }

    pub async fn cancel_preload(&self, hash: &str) {
        let key = hash.trim().to_ascii_lowercase();
        if let Some(rt) = self.torrents.read().await.get(&key).cloned() {
            rt.cancel_preload();
        }
    }

    pub async fn remove_torrent(&self, hash: &str) -> bool {
        let key = hash.trim().to_ascii_lowercase();
        let removed = self.torrents.write().await.remove(&key);
        if let Some(rt) = removed {
            rt.cancel_preload();
            self.stop_swarm(&rt).await;
            if let Some(st) = rt.storage.read().await.as_ref() {
                st.clear_disk_cache();
            }
            let disk_path = self.settings.read().await.disk_cache_path.clone();
            self.delete_meta_and_disk_cache(&disk_path, &key);
            self.persist_torrents().await;
            true
        } else {
            false
        }
    }

    pub async fn drop_torrent(&self, hash: &str) -> bool {
        let key = hash.trim().to_ascii_lowercase();
        let Some(rt) = self.torrents.read().await.get(&key).cloned() else {
            return false;
        };
        let s = self.get_settings().await;
        rt.cancel_preload();
        self.stop_swarm(&rt).await;
        if s.remove_cache_on_drop {
            if let Some(st) = rt.storage.read().await.as_ref() {
                let _ = st.clear_ram_cache();
                st.clear_disk_cache();
            }
            let disk_path = s.disk_cache_path.trim();
            if !disk_path.is_empty() {
                let _ = std::fs::remove_dir_all(PathBuf::from(disk_path).join(&key));
            }
        }
        true
    }

    pub async fn drop_all_caches(&self) {
        let s = self.get_settings().await;
        let runtimes: Vec<Arc<TorrentRuntime>> =
            self.torrents.read().await.values().cloned().collect();
        for rt in runtimes {
            self.stop_swarm(&rt).await;
            if s.remove_cache_on_drop
                && let Some(st) = rt.storage.read().await.as_ref()
            {
                let _ = st.clear_ram_cache();
                st.clear_disk_cache();
            }
        }
    }

    pub fn effective_global_cache_budget_bytes(&self) -> usize {
        self.cache_registry.effective_budget_bytes()
    }

    pub fn total_ram_usage_bytes(&self) -> usize {
        self.cache_registry.total_ram_usage_bytes()
    }

    pub async fn wipe_all(&self) {
        let runtimes: Vec<Arc<TorrentRuntime>> = {
            let mut map = self.torrents.write().await;
            map.drain().map(|(_, v)| v).collect()
        };
        let disk_path = self.settings.read().await.disk_cache_path.clone();
        for rt in runtimes {
            self.stop_swarm(&rt).await;
            if let Some(st) = rt.storage.read().await.as_ref() {
                st.clear_disk_cache();
            }
            self.delete_meta_and_disk_cache(&disk_path, &rt.hash);
        }
        self.persist_torrents().await;
    }

    async fn stop_swarm(&self, rt: &Arc<TorrentRuntime>) {
        rt.cancel_preload();
        rt.swarm_active.store(false, Ordering::Release);
        if let Some(tx) = rt
            .swarm_stop_tx
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            let _ = tx.send(true);
        }
        if let Some(st) = rt.storage.read().await.as_ref() {
            st.close();
        }
    }

    pub async fn ensure_swarm_started(self: &Arc<Self>, hash: &str) -> Result<Arc<TorrentRuntime>> {
        let key = hash.trim().to_ascii_lowercase();
        let rt = self
            .torrents
            .read()
            .await
            .get(&key)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("torrent {key} not found"))?;
        rt.touch();

        // Release the read guard before trying to acquire a write guard.
        let need_storage = {
            let st_g = rt.storage.read().await;
            st_g.is_none() || st_g.as_ref().is_some_and(|st| st.is_closed())
        };
        let meta = if need_storage {
            rt.meta.read().await.clone()
        } else {
            None
        };
        if let Some(meta) = meta {
            let s = self.get_settings().await;
            let disk_dir = self.resolve_disk_dir_for_torrent(&s, &rt.hash);
            let mut storage = rt.storage.write().await;
            if storage.is_none() || storage.as_ref().is_some_and(|st| st.is_closed()) {
                let st = PieceStorage::new_with_registry(
                    meta,
                    s.cache_size_mb * 1024 * 1024,
                    s.readahead_pieces,
                    disk_dir,
                    Arc::clone(&self.cache_registry),
                );
                st.set_readahead_pct(s.reader_readahead_pct);
                st.set_responsive_mode(s.responsive_mode);
                *storage = Some(st);
            }
        }

        if rt
            .swarm_active
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Ok(rt);
        }

        let (stop_tx, stop_rx) = watch::channel(false);
        *rt.swarm_stop_tx.lock().unwrap_or_else(|e| e.into_inner()) = Some(stop_tx);

        let engine = Arc::clone(self);
        let rt_c = Arc::clone(&rt);
        tokio::spawn(async move {
            engine.swarm_loop(rt_c, stop_rx).await;
        });

        Ok(rt)
    }

    async fn swarm_loop(
        self: Arc<Self>,
        rt: Arc<TorrentRuntime>,
        mut stop_rx: watch::Receiver<bool>,
    ) {
        let mut shutdown_rx = self.shutdown.subscribe();
        let settings_init = self.get_settings().await;
        let torrent_sem = Arc::new(Semaphore::new(settings_init.connections_limit));
        let mut last_announce = Instant::now() - Duration::from_secs(120);
        let mut last_preempt_check = Instant::now();

        let rt_meta_eng = Arc::clone(&self);
        let rt_meta_ref = Arc::clone(&rt);
        let rt_peers_ref = Arc::clone(&rt);
        let rt_tok_ref = Arc::clone(&rt);
        let rt_sample_ref = Arc::clone(&rt);
        let rt_choke_ref = Arc::clone(&rt);

        let proxy_init = Some(settings_init.proxy_url.trim().to_string()).filter(|p| !p.is_empty());
        let callbacks = Arc::new(PeerCallbacks {
            info_hash: rt.info_hash,
            peer_id: self.peer_id,
            trackers: rt
                .trackers
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
            direct_bypass: settings_init.direct_bypass,
            proxy_url: proxy_init,
            disable_pex: settings_init.disable_pex,
            disable_utp: settings_init.disable_utp,
            enable_ipv6: settings_init.enable_ipv6,
            disable_upload: settings_init.disable_upload,
            download_limiter: Some(Arc::clone(&self.download_limiter)),
            upload_limiter: Some(Arc::clone(&self.upload_limiter)),
            get_storage: {
                let r = Arc::clone(&rt);
                Arc::new(move || r.storage.try_read().ok().and_then(|g| g.clone()))
            },
            on_metadata: Arc::new(move |meta| {
                let eng = Arc::clone(&rt_meta_eng);
                let target = Arc::clone(&rt_meta_ref);
                tokio::spawn(async move {
                    if target.meta.read().await.is_none() {
                        eng.ensure_storage_for_meta(&target, meta).await;
                    }
                });
            }),
            on_discovered_peers: Arc::new(move |new_peers| {
                let mut g = rt_peers_ref
                    .known_peers
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                for p in new_peers {
                    if g.len() < 512 {
                        g.insert(p);
                    }
                }
            }),
            on_peer_token: Some(Arc::new(move |addr, tok| {
                let now = Instant::now();
                if let Some(st) = rt_tok_ref
                    .active_peer_stats
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get_mut(&addr)
                {
                    st.peer_token = tok;
                }
                let mut recent = rt_tok_ref
                    .recent_tokens
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if recent.len() >= RECENT_TOKENS_MAX {
                    recent.retain(|_, (_, ts)| {
                        now.saturating_duration_since(*ts) <= RECENT_TOKENS_TTL
                    });
                    if recent.len() >= RECENT_TOKENS_MAX
                        && let Some(oldest_tok) = recent
                            .iter()
                            .min_by_key(|(_, (_, ts))| *ts)
                            .map(|(&t, _)| t)
                    {
                        recent.remove(&oldest_tok);
                    }
                }
                recent.insert(tok, (addr, now));
            })),
            on_peer_sample: Some(Arc::new(
                move |addr, block_bytes, block_rtt_ms, is_choking| {
                    let mut active = rt_sample_ref
                        .active_peer_stats
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    if let Some(st) = active.get_mut(&addr) {
                        let now = Instant::now();
                        st.choking = is_choking;
                        st.bytes_received = st.bytes_received.saturating_add(block_bytes);
                        if block_bytes > 0 {
                            let dt = now
                                .duration_since(st.last_sample_at)
                                .as_secs_f64()
                                .max(0.05);
                            let inst_bps = (block_bytes as f64) / dt;
                            st.ema_bps = if st.ema_bps <= 0.0 {
                                inst_bps
                            } else {
                                EMA_ALPHA * inst_bps + (1.0 - EMA_ALPHA) * st.ema_bps
                            };
                            st.last_progress_at = now;
                            st.last_sample_at = now;
                        }
                        if block_rtt_ms > 0.0 {
                            st.ema_block_ms = if st.ema_block_ms <= 0.0 {
                                block_rtt_ms
                            } else {
                                EMA_ALPHA * block_rtt_ms + (1.0 - EMA_ALPHA) * st.ema_block_ms
                            };
                        }
                    }
                },
            )),
            on_peer_choke: Some(Arc::new(move |addr, is_choking| {
                let mut active = rt_choke_ref
                    .active_peer_stats
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if let Some(st) = active.get_mut(&addr) {
                    st.choking = is_choking;
                    if !is_choking {
                        st.last_sample_at = Instant::now();
                    }
                }
            })),
        });

        loop {
            if *stop_rx.borrow()
                || *shutdown_rx.borrow()
                || !rt.swarm_active.load(Ordering::Relaxed)
            {
                break;
            }

            if last_announce.elapsed() >= Duration::from_secs(20) {
                last_announce = Instant::now();
                let s = self.get_settings().await;
                let base_trackers = rt
                    .trackers
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                let trackers = self.effective_trackers_for(&base_trackers, &s).await;
                let downloaded = rt
                    .storage
                    .read()
                    .await
                    .as_ref()
                    .map(|st| st.downloaded_bytes())
                    .unwrap_or(0);
                let total_size = rt
                    .meta
                    .read()
                    .await
                    .as_ref()
                    .map(|m| m.total_size)
                    .unwrap_or(1_000_000);
                let left = total_size.saturating_sub(downloaded as u64);
                let announce_port = if s.peers_listen_port > 0 {
                    s.peers_listen_port
                } else {
                    self.listen_port
                };

                let proxy_owned = Some(s.proxy_url.trim().to_string()).filter(|p| !p.is_empty());
                let proxy_active = proxy_owned.is_some();

                for tr in trackers {
                    if proxy_active && tr.trim().starts_with("udp://") {
                        continue;
                    }
                    let ih = rt.info_hash;
                    let pid = self.peer_id;
                    let bypass = s.direct_bypass;
                    let enable_ipv6 = s.enable_ipv6;
                    let proxy_owned = proxy_owned.clone();
                    let rt_tr = Arc::clone(&rt);
                    tokio::spawn(async move {
                        if let Ok(found) = announce_tracker_with_proxy(
                            &tr,
                            &ih,
                            &pid,
                            announce_port,
                            downloaded,
                            left,
                            bypass,
                            enable_ipv6,
                            proxy_owned.as_deref(),
                        )
                        .await
                        {
                            let mut added = false;
                            {
                                let mut g =
                                    rt_tr.known_peers.lock().unwrap_or_else(|e| e.into_inner());
                                for p in found {
                                    if (p.is_ipv4() || enable_ipv6) && g.len() < 512 && g.insert(p)
                                    {
                                        added = true;
                                    }
                                }
                            }
                            if added {
                                rt_tr.touch();
                            }
                        }
                    });
                }

                if s.enable_lpd && !proxy_active {
                    let ih = rt.info_hash;
                    let rt_lpd = Arc::clone(&rt);
                    let enable_ipv6 = s.enable_ipv6;
                    tokio::spawn(async move {
                        let found =
                            discover_lpd_peers(ih, announce_port, Duration::from_secs(2)).await;
                        let mut g = rt_lpd.known_peers.lock().unwrap_or_else(|e| e.into_inner());
                        for p in found {
                            if (p.is_ipv4() || enable_ipv6) && g.len() < 512 {
                                g.insert(p);
                            }
                        }
                    });
                }

                let need_meta = rt.meta.read().await.is_none();
                let known_len = rt
                    .known_peers
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .len();
                if s.enable_dht && !proxy_active && (need_meta || known_len < 16) {
                    let ih = rt.info_hash;
                    let bypass = s.direct_bypass;
                    let enable_ipv6 = s.enable_ipv6;
                    let rt_dht = Arc::clone(&rt);
                    tokio::spawn(async move {
                        let found =
                            discover_dht_peers_with_ipv6(&ih, &[], 80, bypass, enable_ipv6).await;
                        let mut g = rt_dht.known_peers.lock().unwrap_or_else(|e| e.into_inner());
                        for p in found {
                            if (p.is_ipv4() || enable_ipv6) && g.len() < 512 {
                                g.insert(p);
                            }
                        }
                    });
                }
            }

            // Drain bad-hash piece contributors and penalize/evict offending peers.
            if let Some(st) = rt.storage.try_read().ok().and_then(|g| g.clone()) {
                let events = st.take_bad_hash_contributors();
                if !events.is_empty() {
                    rt.process_bad_hash_contributors(events, Instant::now());
                }
            }

            // Rank eligible known peers (proven fast -> unprobed -> proven slow).
            let ranked_candidates: Vec<SocketAddr> = {
                let now = Instant::now();
                let known = rt.known_peers.lock().unwrap_or_else(|e| e.into_inner());
                let connecting = rt
                    .connecting_peers
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let mut backoff = rt
                    .peer_backoff_until
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if backoff.len() > 256 {
                    backoff.retain(|_, until| *until > now);
                }
                let history = rt.peer_history.lock().unwrap_or_else(|e| e.into_inner());
                rank_peer_candidates(&known, &connecting, &backoff, &history, now)
            };

            // Periodically preempt at most 1 worst bad incumbent when slots are full and a probe candidate is waiting.
            let policy = *rt.preempt_policy.lock().unwrap_or_else(|e| e.into_inner());
            if last_preempt_check.elapsed() >= policy.check_interval {
                let active_count = rt.active_peers.load(Ordering::Relaxed);
                let need_meta = rt.meta.try_read().ok().is_some_and(|g| g.is_none());
                let has_active_readers = rt
                    .storage
                    .try_read()
                    .ok()
                    .and_then(|g| g.clone())
                    .is_some_and(|st| st.active_reader_count() > 0);
                if active_count > 0 && (has_active_readers || need_meta) {
                    last_preempt_check = Instant::now();
                    let has_probe_candidate = !ranked_candidates.is_empty();
                    let now = Instant::now();
                    let victim_evict_tx = {
                        let active_stats = rt
                            .active_peer_stats
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        select_preemption_victim(
                            &active_stats,
                            settings_init.connections_limit,
                            has_probe_candidate,
                            now,
                            &policy,
                        )
                        .map(|victim_addr| {
                            let tx = active_stats
                                .get(&victim_addr)
                                .and_then(|s| s.evict_tx.clone());
                            (victim_addr, tx)
                        })
                    };
                    if let Some((victim_addr, tx_opt)) = victim_evict_tx {
                        let until = now + policy.evict_cooldown;
                        rt.peer_backoff_until
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .entry(victim_addr)
                            .and_modify(|cur| {
                                if *cur < until {
                                    *cur = until;
                                }
                            })
                            .or_insert(until);
                        if let Some(tx) = tx_opt {
                            let _ = tx.send(true);
                        }
                    }
                }
            }

            let global_sem = self
                .global_peer_sem
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();

            for addr in ranked_candidates.into_iter().take(16) {
                let Ok(g_permit) = Arc::clone(&global_sem).try_acquire_owned() else {
                    break;
                };
                let Ok(t_permit) = Arc::clone(&torrent_sem).try_acquire_owned() else {
                    break;
                };
                {
                    let mut active = rt
                        .connecting_peers
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    if !active.insert(addr) {
                        continue;
                    }
                }
                let (evict_tx, evict_rx) = watch::channel(false);
                let cb_c = Arc::clone(&callbacks);
                let peer_stop = stop_rx.clone();
                let peer_rt = Arc::clone(&rt);
                let peer_guard = ActivePeerGuard::new(Arc::clone(&rt), addr, Some(evict_tx));
                tokio::spawn(async move {
                    let _peer_guard = peer_guard;
                    if run_peer_session_with_evict(
                        addr,
                        cb_c,
                        g_permit,
                        t_permit,
                        peer_stop,
                        Some(evict_rx),
                    )
                    .await
                    .is_err()
                    {
                        let until = Instant::now() + Duration::from_secs(20);
                        peer_rt
                            .peer_backoff_until
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .entry(addr)
                            .and_modify(|cur| {
                                if *cur < until {
                                    *cur = until;
                                }
                            })
                            .or_insert(until);
                    }
                });
            }

            tokio::select! {
                _ = stop_rx.changed() => break,
                _ = shutdown_rx.changed() => break,
                _ = tokio::time::sleep(Duration::from_millis(200)) => {}
            }
        }
    }

    /// Wait until metadata + storage are ready (resolving BEP-9 magnet metadata via swarm).
    pub async fn wait_for_storage(
        self: &Arc<Self>,
        hash: &str,
        timeout: Duration,
    ) -> Result<(Arc<TorrentRuntime>, Arc<PieceStorage>)> {
        let rt = self.ensure_swarm_started(hash).await?;
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let st_opt = {
                let guard = rt.storage.read().await;
                guard.clone()
            };
            if let Some(st) = st_opt {
                return Ok((rt, st));
            }
            let now = tokio::time::Instant::now();
            if now >= deadline {
                bail!("timed out waiting for torrent metadata for {}", rt.hash);
            }
            let _ = tokio::time::timeout(deadline - now, rt.meta_notify.notified()).await;
        }
    }

    async fn fetch_extra_retrackers(
        &self,
        list_url: &str,
        direct_bypass: bool,
        proxy_url: Option<&str>,
    ) -> Vec<String> {
        let trimmed = list_url.trim();
        if trimmed.is_empty() {
            return DEFAULT_PUBLIC_UDP_TRACKERS
                .iter()
                .map(|s| (*s).to_string())
                .collect();
        }
        {
            let cache = self.retracker_cache.lock().await;
            if let (Some(ts), cached_url, list) = &*cache
                && cached_url == trimmed
                && ts.elapsed() < Duration::from_secs(3600)
                && !list.is_empty()
            {
                return list.clone();
            }
        }
        if validate_public_http_url(trimmed).await.is_ok()
            && let Ok(bytes) = fetch_http_bytes_checked(trimmed, direct_bypass, proxy_url).await
        {
            let parsed: Vec<String> = String::from_utf8_lossy(&bytes)
                .lines()
                .map(str::trim)
                .filter(|line| {
                    !line.is_empty()
                        && (line.starts_with("udp://")
                            || line.starts_with("http://")
                            || line.starts_with("https://"))
                })
                .take(32)
                .map(str::to_string)
                .collect();
            if !parsed.is_empty() {
                let mut cache = self.retracker_cache.lock().await;
                *cache = (Some(Instant::now()), trimmed.to_string(), parsed.clone());
                return parsed;
            }
        }
        DEFAULT_PUBLIC_UDP_TRACKERS
            .iter()
            .map(|s| (*s).to_string())
            .collect()
    }

    pub(crate) async fn effective_trackers_for(
        &self,
        base_trackers: &[String],
        s: &StreamSettings,
    ) -> Vec<String> {
        // 0 = don't add retrackers, 1 = add default/list, 2 = remove all, 3 = replace all.
        let mut out = Vec::new();
        let add_unique = |list: &mut Vec<String>, item: String| {
            if !item.trim().is_empty() && !list.iter().any(|existing| existing == &item) {
                list.push(item);
            }
        };
        match s.retrackers_mode {
            0 => {
                for t in base_trackers {
                    add_unique(&mut out, t.clone());
                }
            }
            2 => {}
            3 => {
                let proxy_opt = Some(s.proxy_url.trim()).filter(|p| !p.is_empty());
                for t in self
                    .fetch_extra_retrackers(&s.trackers_list_url, s.direct_bypass, proxy_opt)
                    .await
                {
                    add_unique(&mut out, t);
                }
            }
            _ => {
                for t in base_trackers {
                    add_unique(&mut out, t.clone());
                }
                if s.enable_dht || !s.trackers_list_url.trim().is_empty() {
                    let proxy_opt = Some(s.proxy_url.trim()).filter(|p| !p.is_empty());
                    for t in self
                        .fetch_extra_retrackers(&s.trackers_list_url, s.direct_bypass, proxy_opt)
                        .await
                    {
                        add_unique(&mut out, t);
                    }
                }
            }
        }
        out
    }

    /// Start an asynchronous cancellable background preload warming file head and tail.
    pub async fn preload_torrent(
        self: &Arc<Self>,
        hash: &str,
        file_id: Option<usize>,
    ) -> Result<TorrentPublicStatus> {
        let rt = self.ensure_swarm_started(hash).await?;
        let s = self.get_settings().await;
        let cache_bytes = s.cache_size_mb * 1024 * 1024;
        let preload_pct = s.preload_cache_pct;

        rt.cancel_preload();

        if preload_pct > 0 && cache_bytes > 0 {
            let preload_seq = rt
                .preload_gen
                .fetch_add(1, Ordering::AcqRel)
                .wrapping_add(1);
            let (stop_tx, mut stop_rx) = watch::channel(false);
            *rt.preload_stop_tx.lock().unwrap_or_else(|e| e.into_inner()) = Some(stop_tx);

            let engine = Arc::clone(self);
            let rt_bg = Arc::clone(&rt);
            let hash_owned = rt.hash.clone();
            let mut shutdown_rx = self.shutdown.subscribe();

            tokio::spawn(async move {
                struct PreloadCleanupGuard {
                    rt: Arc<TorrentRuntime>,
                    preload_seq: usize,
                }
                impl Drop for PreloadCleanupGuard {
                    fn drop(&mut self) {
                        if self.rt.preload_gen.load(Ordering::Acquire) == self.preload_seq {
                            let _ = self
                                .rt
                                .preload_stop_tx
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .take();
                        }
                    }
                }

                let _guard = PreloadCleanupGuard {
                    rt: Arc::clone(&rt_bg),
                    preload_seq,
                };

                if *stop_rx.borrow() || *shutdown_rx.borrow() {
                    return;
                }

                let (rt_loaded, st) = tokio::select! {
                    biased;
                    _ = stop_rx.changed() => return,
                    _ = shutdown_rx.changed() => return,
                    res = engine.wait_for_storage(&hash_owned, Duration::from_secs(20)) => {
                        match res {
                            Ok(pair) => pair,
                            Err(_) => return,
                        }
                    }
                };

                let Some(file) = st.meta.select_file(file_id).cloned() else {
                    return;
                };
                let max_preload =
                    compute_preload_budget_bytes(cache_bytes, preload_pct, file.length);
                if max_preload == 0 {
                    return;
                }

                let (first_piece, _) = st.meta.file_piece_range(&file);
                let lease = st.register_reader(first_piece);
                st.pin_file_head_and_tail(Some(file.id));

                let head_target = ((max_preload * 3) / 4).max(1).min(max_preload);
                let tail_target = max_preload.saturating_sub(head_target);
                let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
                let mut scratch = Vec::with_capacity(64 * 1024);

                let mut offset = 0u64;
                while offset < head_target as u64 {
                    if *stop_rx.borrow() || *shutdown_rx.borrow() {
                        return;
                    }
                    let now = tokio::time::Instant::now();
                    if now >= deadline {
                        return;
                    }
                    let step = (64 * 1024).min((head_target as u64 - offset) as usize);
                    let timeout = (deadline - now).min(Duration::from_secs(4));
                    scratch.clear();
                    let res = tokio::select! {
                        biased;
                        _ = stop_rx.changed() => return,
                        _ = shutdown_rx.changed() => return,
                        r = Self::stream_file_chunk_into(
                            &rt_loaded,
                            &st,
                            &lease,
                            &file,
                            offset,
                            step,
                            &mut scratch,
                            timeout,
                        ) => r,
                    };
                    match res {
                        Ok(n) if n > 0 => offset = offset.saturating_add(n as u64),
                        _ => break,
                    }
                }

                if tail_target > 0 {
                    let mut tail_offset = file.length.saturating_sub(tail_target as u64);
                    while tail_offset < file.length {
                        if *stop_rx.borrow() || *shutdown_rx.borrow() {
                            return;
                        }
                        let now = tokio::time::Instant::now();
                        if now >= deadline {
                            return;
                        }
                        let step = (64 * 1024).min((file.length - tail_offset) as usize);
                        let timeout = (deadline - now).min(Duration::from_secs(4));
                        scratch.clear();
                        let res = tokio::select! {
                            biased;
                            _ = stop_rx.changed() => return,
                            _ = shutdown_rx.changed() => return,
                            r = Self::stream_file_chunk_into(
                                &rt_loaded,
                                &st,
                                &lease,
                                &file,
                                tail_offset,
                                step,
                                &mut scratch,
                                timeout,
                            ) => r,
                        };
                        match res {
                            Ok(n) if n > 0 => tail_offset = tail_offset.saturating_add(n as u64),
                            _ => break,
                        }
                    }
                }
            });
        }

        Ok(rt.public_status(cache_bytes, preload_pct).await)
    }

    pub async fn cache_snapshot(
        &self,
        hash: &str,
    ) -> Option<(
        usize,
        usize,
        usize,
        Vec<CachePieceState>,
        TorrentPublicStatus,
    )> {
        let key = hash.trim().to_ascii_lowercase();
        let rt = self.torrents.read().await.get(&key).cloned()?;
        let s = self.get_settings().await;
        let cache_bytes = s.cache_size_mb * 1024 * 1024;
        let status = rt.public_status(cache_bytes, s.preload_cache_pct).await;
        let storage_opt = rt.storage.read().await.clone();
        if let Some(st) = storage_opt {
            let (used, max_b, total_p, pieces) = st.cache_pieces_snapshot();
            Some((used, max_b, total_p, pieces, status))
        } else {
            Some((0, cache_bytes, 0, Vec::new(), status))
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn stream_file_chunk_into(
        rt: &Arc<TorrentRuntime>,
        st: &Arc<PieceStorage>,
        lease: &ReaderLease,
        file: &TorrentFileInfo,
        file_offset: u64,
        len: usize,
        out: &mut Vec<u8>,
        timeout: Duration,
    ) -> Result<usize> {
        rt.touch();
        let abs_start = file.offset.saturating_add(file_offset);
        let pl = st.meta.piece_length as u64;
        if pl == 0 || len == 0 {
            return Ok(0);
        }
        let start_len = out.len();
        let mut remaining = len;
        let mut cursor = abs_start;
        while remaining > 0 {
            let piece_idx = (cursor / pl) as usize;
            let within = (cursor % pl) as usize;
            let piece_sz = st.meta.piece_size(piece_idx);
            if piece_sz <= within {
                break;
            }
            let take = (piece_sz - within).min(remaining);
            let written = st
                .read_piece_slice_into_blocking(lease, piece_idx, within, take, out, timeout)
                .await?;
            cursor = cursor.saturating_add(written as u64);
            remaining -= written;
            if written == 0 {
                break;
            }
        }
        Ok(out.len() - start_len)
    }

    pub async fn stream_file_chunk(
        rt: &Arc<TorrentRuntime>,
        st: &Arc<PieceStorage>,
        lease: &ReaderLease,
        file: &TorrentFileInfo,
        file_offset: u64,
        len: usize,
        timeout: Duration,
    ) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(len);
        Self::stream_file_chunk_into(rt, st, lease, file, file_offset, len, &mut out, timeout)
            .await?;
        Ok(out)
    }

    pub async fn mark_viewed_with_progress(
        &self,
        hash: &str,
        file_index: usize,
        position_secs: u64,
        duration_secs: u64,
    ) {
        let key = hash.trim().to_ascii_lowercase();
        {
            let mut g = self.viewed.write().await;
            if let Some(existing) = g
                .iter_mut()
                .find(|e| e.hash == key && e.file_index == file_index)
            {
                existing.position_secs = position_secs;
                existing.duration_secs = duration_secs;
            } else {
                g.push(ViewedEntry {
                    hash: key,
                    file_index,
                    position_secs,
                    duration_secs,
                });
            }
        }
        self.persist_viewed().await;
    }

    pub async fn mark_viewed(&self, hash: &str, file_index: usize) {
        self.mark_viewed_with_progress(hash, file_index, 0, 0).await;
    }

    pub async fn remove_viewed(&self, hash: &str, file_index: Option<usize>) {
        let key = hash.trim().to_ascii_lowercase();
        {
            let mut g = self.viewed.write().await;
            g.retain(|e| e.hash != key || file_index.is_some_and(|fi| e.file_index != fi));
        }
        self.persist_viewed().await;
    }

    pub async fn list_viewed(&self, hash: Option<&str>) -> Vec<ViewedEntry> {
        let g = self.viewed.read().await;
        match hash.map(str::trim).filter(|s| !s.is_empty()) {
            Some(h) => {
                let key = h.to_ascii_lowercase();
                g.iter().filter(|e| e.hash == key).cloned().collect()
            }
            None => g.clone(),
        }
    }

    pub async fn import_bbolt_bytes(self: &Arc<Self>, data: &[u8]) -> Result<ImportSummary> {
        if self.is_read_only().await {
            bail!("database is read-only");
        }
        let imported = crate::bbolt_import::parse_bbolt_bytes(data)?;
        let mut warnings = imported.warnings;

        let mut imported_torrents = 0usize;
        for t in imported.torrents {
            let extra = TorrentExtra {
                title: (!t.title.is_empty()).then_some(t.title.as_str()),
                poster: (!t.poster.is_empty()).then_some(t.poster.as_str()),
                category: (!t.category.is_empty()).then_some(t.category.as_str()),
                data: (!t.data.is_empty()).then_some(t.data.as_str()),
            };
            match self.add_torrent(&t.link, extra, None, false).await {
                Ok(_) => imported_torrents += 1,
                Err(e) => warnings.push(format!("failed to import torrent '{}': {e}", t.hash)),
            }
        }
        if imported_torrents > 0 {
            self.persist_torrents().await;
        }

        let mut imported_viewed = 0usize;
        if !imported.viewed.is_empty() {
            {
                let mut g = self.viewed.write().await;
                for v in imported.viewed {
                    let key = v.hash.trim().to_ascii_lowercase();
                    if key.is_empty() {
                        continue;
                    }
                    if let Some(existing) = g
                        .iter_mut()
                        .find(|e| e.hash == key && e.file_index == v.file_index)
                    {
                        existing.position_secs = v.position_secs;
                        existing.duration_secs = v.duration_secs;
                    } else {
                        g.push(ViewedEntry {
                            hash: key,
                            file_index: v.file_index,
                            position_secs: v.position_secs,
                            duration_secs: v.duration_secs,
                        });
                    }
                    imported_viewed += 1;
                }
            }
            if imported_viewed > 0 {
                self.persist_viewed().await;
            }
        }

        let mut settings_updated = false;
        if let Some(ref patch) = imported.settings_json {
            let cur = self.get_settings().await;
            let prev_disk = cur.disk_cache_path.clone();
            let merged = merge_stream_settings_patch(cur, patch);
            match self.update_settings(merged.clone()).await {
                Ok(_) => settings_updated = true,
                Err(e) => {
                    warnings.push(format!("rejected imported settings disk path: {e}"));
                    let mut fallback = merged;
                    fallback.disk_cache_path = prev_disk;
                    if self.update_settings(fallback).await.is_ok() {
                        settings_updated = true;
                    }
                }
            }
        }

        Ok(ImportSummary {
            imported_torrents,
            imported_viewed,
            settings_updated,
            warnings,
        })
    }

    pub async fn import_bbolt_file(self: &Arc<Self>, path: &Path) -> Result<ImportSummary> {
        let meta = std::fs::metadata(path)?;
        if meta.len() > crate::bbolt_import::MAX_BBOLT_FILE_BYTES as u64 {
            bail!(
                "bbolt database exceeds maximum size of {} MiB",
                crate::bbolt_import::MAX_BBOLT_FILE_BYTES / (1024 * 1024)
            );
        }
        let bytes = std::fs::read(path)?;
        self.import_bbolt_bytes(&bytes).await
    }
}

async fn fetch_http_bytes_checked(
    url: &str,
    direct_bypass: bool,
    proxy_url: Option<&str>,
) -> Result<Vec<u8>> {
    let mut current_url = url.to_string();
    for _redirect in 0..4u8 {
        validate_public_http_url(&current_url).await?;
        if current_url.starts_with("https://") {
            return crate::tracker::fetch_url_via_curl_with_proxy(&current_url, 10, proxy_url)
                .await;
        }
        let rest = current_url
            .strip_prefix("http://")
            .ok_or_else(|| anyhow::anyhow!("unsupported http url"))?;
        let (host_port, path) = match rest.split_once('/') {
            Some((hp, p)) => (hp, format!("/{p}")),
            None => (rest, "/".to_string()),
        };
        let target = if host_port.starts_with('[') {
            if host_port.contains("]:") {
                host_port.to_string()
            } else {
                format!("{host_port}:80")
            }
        } else if host_port.contains(':') {
            host_port.to_string()
        } else {
            format!("{host_port}:80")
        };
        let mut stream = if let Some(proxy) = proxy_url.map(str::trim).filter(|p| !p.is_empty()) {
            connect_tcp_via_proxy(&target, proxy, direct_bypass, Duration::from_secs(5)).await?
        } else {
            connect_tcp_host_marked(&target, direct_bypass, Duration::from_secs(5)).await?
        };
        let req = format!(
            "GET {path} HTTP/1.1\r\nHost: {host_port}\r\nUser-Agent: tachyon-stream/0.1\r\nConnection: close\r\n\r\n"
        );
        tokio::time::timeout(Duration::from_secs(4), stream.write_all(req.as_bytes())).await??;
        let mut raw = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(8), stream.read_to_end(&mut raw)).await?;
        let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
            bail!("invalid http response for .torrent fetch");
        };
        let head = String::from_utf8_lossy(&raw[..pos]);
        let status_code = head
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse::<u16>().ok())
            .unwrap_or(0);
        if matches!(status_code, 301 | 302 | 303 | 307 | 308)
            && let Some(loc) = crate::tracker::extract_http_header_value(&head, "location")
        {
            if loc.starts_with("http://") || loc.starts_with("https://") {
                current_url = loc.to_string();
            } else if loc.starts_with('/') {
                current_url = format!("http://{host_port}{loc}");
            } else {
                bail!("unsupported relative redirect for .torrent fetch: {loc}");
            }
            continue;
        }
        if status_code != 200 {
            bail!("http fetch failed: {}", head.lines().next().unwrap_or(""));
        }
        let raw_body = &raw[pos + 4..];
        let is_chunked = crate::tracker::extract_http_header_value(&head, "transfer-encoding")
            .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
        if is_chunked {
            return crate::tracker::decode_http_chunked(raw_body)
                .ok_or_else(|| anyhow::anyhow!("invalid chunked .torrent response"));
        }
        return Ok(raw_body.to_vec());
    }
    bail!("too many redirects for .torrent fetch")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn resumes_torrent_after_storage_is_closed() {
        let settings = StreamSettings {
            enable_dht: false,
            ..StreamSettings::default()
        };
        let engine = StreamEngine::new(0, None, false, settings);
        let info_hash = [1; 20];
        let hash = to_hex(&info_hash);
        engine
            .add_torrent(&hash, TorrentExtra::default(), None, false)
            .await
            .unwrap();
        let rt = engine.torrents.read().await.get(&hash).unwrap().clone();
        let meta = TorrentMeta {
            info_hash,
            hash_hex: hash.clone(),
            name: "sample".into(),
            piece_length: 1,
            total_size: 1,
            piece_hashes: vec![[0; 20]],
            files: vec![],
            trackers: vec![],
            raw_info: vec![],
        };
        engine.ensure_storage_for_meta(&rt, meta).await;
        engine.stop_swarm(&rt).await;

        let (_, storage) = tokio::time::timeout(
            Duration::from_secs(1),
            engine.wait_for_storage(&hash, Duration::from_secs(1)),
        )
        .await
        .expect("resuming a torrent must not deadlock")
        .unwrap();
        assert!(!storage.is_closed());
        assert_eq!(engine.list_torrents().await.len(), 1);
        engine.shutdown();
    }

    #[tokio::test]
    async fn stop_swarm_never_underflows_active_peers() {
        let settings = StreamSettings {
            enable_dht: false,
            ..StreamSettings::default()
        };
        let engine = StreamEngine::new(0, None, false, settings);
        let hash = to_hex(&[7; 20]);
        engine
            .add_torrent(&hash, TorrentExtra::default(), None, false)
            .await
            .unwrap();
        let rt = engine.torrents.read().await.get(&hash).unwrap().clone();
        let addr: SocketAddr = "127.0.0.1:6881".parse().unwrap();
        rt.connecting_peers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(addr);
        let guard = ActivePeerGuard::new(Arc::clone(&rt), addr, None);
        assert_eq!(rt.active_peers.load(Ordering::Relaxed), 1);

        engine.stop_swarm(&rt).await;
        assert_eq!(rt.active_peers.load(Ordering::Relaxed), 1);

        drop(guard);
        assert_eq!(rt.active_peers.load(Ordering::Relaxed), 0);
        assert!(
            !rt.connecting_peers
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains(&addr)
        );
        engine.shutdown();
    }

    #[tokio::test]
    async fn stop_swarm_and_drop_all_free_ram_and_enforce_global_budget_across_torrents() {
        use crate::bencode::{self, BValue};
        use crate::sha1::Sha1;
        use std::collections::BTreeMap;

        fn build_torrent(tag: u8, num_pieces: usize, piece_len: usize) -> (Vec<u8>, Vec<Vec<u8>>) {
            let mut pieces_bytes = Vec::new();
            let mut raw_pieces = Vec::new();
            for i in 0..num_pieces {
                let chunk = vec![tag.wrapping_add(i as u8); piece_len];
                pieces_bytes.extend_from_slice(&Sha1::digest(&chunk));
                raw_pieces.push(chunk);
            }
            let total_size = (num_pieces * piece_len) as i64;
            let mut info = BTreeMap::new();
            info.insert(b"length".to_vec(), BValue::Int(total_size));
            info.insert(
                b"name".to_vec(),
                BValue::Bytes(format!("vid_{tag}.mkv").into_bytes()),
            );
            info.insert(b"piece length".to_vec(), BValue::Int(piece_len as i64));
            info.insert(b"pieces".to_vec(), BValue::Bytes(pieces_bytes));
            let mut root = BTreeMap::new();
            root.insert(b"info".to_vec(), BValue::Dict(info));
            (bencode::encode(&BValue::Dict(root)), raw_pieces)
        }

        // 4 MiB global budget across TWO torrents with 1 MiB pieces (4 pieces total max).
        let settings = StreamSettings {
            cache_size_mb: 4,
            readahead_pieces: 4,
            enable_dht: false,
            ..StreamSettings::default()
        };
        let engine = StreamEngine::new(0, None, false, settings);
        let (t1_raw, t1_pieces) = build_torrent(1, 5, 1024 * 1024);
        let (t2_raw, t2_pieces) = build_torrent(2, 5, 1024 * 1024);

        let s1 = engine
            .add_torrent("", TorrentExtra::default(), Some(&t1_raw), false)
            .await
            .unwrap();
        let s2 = engine
            .add_torrent("", TorrentExtra::default(), Some(&t2_raw), false)
            .await
            .unwrap();

        let rt1 = engine.torrents.read().await.get(&s1.hash).unwrap().clone();
        let rt2 = engine.torrents.read().await.get(&s2.hash).unwrap().clone();
        let st1 = rt1.storage.read().await.clone().unwrap();
        let st2 = rt2.storage.read().await.clone().unwrap();

        for p in t1_pieces.iter().take(4).enumerate() {
            st1.store_verified_piece(p.0, p.1.clone()).unwrap();
        }
        assert_eq!(st1.cached_bytes(), 4 * 1024 * 1024);

        // Second torrent starts streaming -> inactive first torrent must yield RAM immediately.
        let _lease2 = st2.register_reader(0);
        for p in t2_pieces.iter().take(3).enumerate() {
            st2.store_verified_piece(p.0, p.1.clone()).unwrap();
        }
        assert!(
            engine.total_ram_usage_bytes() <= 4 * 1024 * 1024,
            "total RAM {} exceeded 4 MiB global budget",
            engine.total_ram_usage_bytes()
        );
        assert_eq!(st1.cached_bytes(), 0);

        // Dropping cache frees RAM immediately while preserving the torrent entries.
        drop(_lease2);
        engine.drop_all_caches().await;
        assert_eq!(engine.total_ram_usage_bytes(), 0);
        assert_eq!(engine.list_torrents().await.len(), 2);
        engine.shutdown();
    }

    #[tokio::test]
    async fn meta_info_persists_across_restart_and_remove_cleans_up() {
        use crate::bencode::{self, BValue};
        use crate::sha1::Sha1;
        use std::collections::BTreeMap;

        let dir = std::env::temp_dir().join(format!("ts_meta_{}", rand::random::<u32>()));
        std::fs::create_dir_all(&dir).unwrap();
        let disk_dir = dir.join("diskcache");
        std::fs::create_dir_all(&disk_dir).unwrap();

        let piece = vec![0x42u8; 16384];
        let mut info = BTreeMap::new();
        info.insert(b"length".to_vec(), BValue::Int(16384));
        info.insert(b"name".to_vec(), BValue::Bytes(b"movie.mkv".to_vec()));
        info.insert(b"piece length".to_vec(), BValue::Int(16384));
        info.insert(
            b"pieces".to_vec(),
            BValue::Bytes(Sha1::digest(&piece).to_vec()),
        );
        let mut root = BTreeMap::new();
        root.insert(b"info".to_vec(), BValue::Dict(info));
        let raw_torrent = bencode::encode(&BValue::Dict(root));

        let settings = StreamSettings {
            enable_dht: false,
            remove_cache_on_drop: true,
            disk_cache_path: disk_dir.to_string_lossy().to_string(),
            ..StreamSettings::default()
        };
        let eng1 = StreamEngine::new(0, Some(dir.clone()), false, settings.clone());
        let st = eng1
            .add_torrent("", TorrentExtra::default(), Some(&raw_torrent), true)
            .await
            .unwrap();
        let hash = st.hash.clone();
        assert!(dir.join("meta").join(format!("{hash}.info")).is_file());
        let rt1 = eng1.torrents.read().await.get(&hash).unwrap().clone();
        rt1.storage
            .read()
            .await
            .as_ref()
            .unwrap()
            .store_verified_piece(0, piece.clone())
            .unwrap();
        assert!(disk_dir.join(&hash).exists());
        assert!(eng1.drop_torrent(&hash).await);
        assert!(!disk_dir.join(&hash).exists());
        eng1.shutdown();

        // Reload engine from disk_dir/torrents.json + meta/<hash>.info without peers.
        let eng2 = StreamEngine::new(0, Some(dir.clone()), false, settings);
        let loaded = eng2.get_torrent(&hash).await.unwrap();
        assert_eq!(loaded.name, "movie.mkv");
        assert_eq!(loaded.files.len(), 1);
        assert!(eng2.remove_torrent(&hash).await);
        assert!(!dir.join("meta").join(format!("{hash}.info")).is_file());
        eng2.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn retrackers_mode_and_ssrf_guard_work_as_configured() {
        let eng = StreamEngine::new(0, None, false, StreamSettings::default());
        let base = vec!["udp://custom.example:6969/announce".to_string()];

        let s0 = StreamSettings {
            retrackers_mode: 0,
            ..StreamSettings::default()
        };
        assert_eq!(eng.effective_trackers_for(&base, &s0).await, base);

        let s1 = StreamSettings {
            retrackers_mode: 1,
            ..StreamSettings::default()
        };
        let out1 = eng.effective_trackers_for(&base, &s1).await;
        assert!(out1.len() > 1 && out1[0] == base[0]);

        let s2 = StreamSettings {
            retrackers_mode: 2,
            ..StreamSettings::default()
        };
        assert!(eng.effective_trackers_for(&base, &s2).await.is_empty());

        let s3 = StreamSettings {
            retrackers_mode: 3,
            ..StreamSettings::default()
        };
        let out3 = eng.effective_trackers_for(&base, &s3).await;
        assert!(!out3.is_empty() && !out3.contains(&base[0]));

        assert!(
            eng.add_torrent(
                "http://127.0.0.1:80/secret.torrent",
                TorrentExtra::default(),
                None,
                false,
            )
            .await
            .is_err()
        );
        eng.shutdown();
    }

    #[tokio::test]
    async fn stream_file_chunk_into_reuses_caller_buffer_byte_exact() {
        use crate::bencode::{self, BValue};
        use crate::sha1::Sha1;
        use std::collections::BTreeMap;

        let piece_len = 64 * 1024;
        let num_pieces = 6usize;
        let total_size = piece_len * num_pieces - 1234; // non-aligned final piece
        let mut expected = Vec::with_capacity(total_size);
        for i in 0..total_size {
            expected.push(((i * 13 + (i >> 7) + 5) & 0xff) as u8);
        }

        let mut pieces_bytes = Vec::new();
        let mut raw_pieces = Vec::new();
        for chunk in expected.chunks(piece_len) {
            pieces_bytes.extend_from_slice(&Sha1::digest(chunk));
            raw_pieces.push(chunk.to_vec());
        }

        let mut info = BTreeMap::new();
        info.insert(b"length".to_vec(), BValue::Int(total_size as i64));
        info.insert(b"name".to_vec(), BValue::Bytes(b"stream_test.mkv".to_vec()));
        info.insert(b"piece length".to_vec(), BValue::Int(piece_len as i64));
        info.insert(b"pieces".to_vec(), BValue::Bytes(pieces_bytes));
        let mut root = BTreeMap::new();
        root.insert(b"info".to_vec(), BValue::Dict(info));
        let raw_torrent = bencode::encode(&BValue::Dict(root));

        let settings = StreamSettings {
            cache_size_mb: 1,
            readahead_pieces: 1,
            enable_dht: false,
            ..StreamSettings::default()
        };
        let engine = StreamEngine::new(0, None, true, settings);
        let st_info = engine
            .add_torrent("", TorrentExtra::default(), Some(&raw_torrent), false)
            .await
            .unwrap();
        let rt = engine
            .torrents
            .read()
            .await
            .get(&st_info.hash)
            .unwrap()
            .clone();
        let st = rt.storage.read().await.clone().unwrap();
        // Tight RAM cap: only 2 pieces fit in RAM simultaneously for a 6-piece file.
        st.set_limits(2 * piece_len, 1);

        let file = st.meta.select_file(None).unwrap().clone();
        let lease = st.register_reader(0);

        let st_feeder = Arc::clone(&st);
        let all_have = vec![true; num_pieces];
        let feeder = tokio::spawn(async move {
            let ptok = st_feeder.alloc_peer_token();
            let mut delivered = 0usize;
            while delivered < num_pieces {
                let reqs = st_feeder.claim_blocks_for_peer(ptok, &all_have, 8);
                if reqs.is_empty() {
                    if (0..num_pieces).all(|i| st_feeder.has_piece(i)) || st_feeder.is_closed() {
                        break;
                    }
                    tokio::select! {
                        _ = st_feeder.work_ready.notified() => {}
                        _ = tokio::time::sleep(Duration::from_millis(5)) => {}
                    }
                    continue;
                }
                for r in reqs {
                    let slice = &raw_pieces[r.piece_idx][r.begin..r.begin + r.len];
                    if matches!(
                        st_feeder.submit_block(ptok, r.piece_idx, r.begin, slice),
                        crate::storage::BlockSubmitOutcome::PieceCompleted
                    ) {
                        delivered += 1;
                    }
                }
            }
        });

        let chunk_size = 48 * 1024; // crosses 64 KiB piece boundaries on every chunk
        let mut buf = Vec::with_capacity(chunk_size);
        let initial_cap = buf.capacity();
        let initial_ptr = buf.as_ptr();
        let mut actual = Vec::with_capacity(total_size);
        let mut pos = 0u64;
        while pos < total_size as u64 {
            let to_read = ((total_size as u64 - pos).min(chunk_size as u64)) as usize;
            buf.clear();
            let n = StreamEngine::stream_file_chunk_into(
                &rt,
                &st,
                &lease,
                &file,
                pos,
                to_read,
                &mut buf,
                Duration::from_secs(5),
            )
            .await
            .unwrap();
            assert_eq!(n, buf.len());
            assert!(n > 0);
            assert_eq!(
                buf.capacity(),
                initial_cap,
                "caller buffer capacity must not grow past chunk size"
            );
            assert_eq!(
                buf.as_ptr(),
                initial_ptr,
                "caller buffer must be reused in place without reallocating"
            );
            actual.extend_from_slice(&buf);
            pos += n as u64;
        }
        assert_eq!(actual.len(), expected.len());
        assert_eq!(actual, expected);
        assert!(st.ram_usage_bytes() <= 2 * piece_len);

        drop(lease);
        st.close();
        let _ = feeder.await;
        engine.shutdown();
    }

    #[test]
    fn preemption_evicts_worst_slow_peer_only_when_candidate_available() {
        let now = Instant::now();
        let policy = PreemptPolicy::default();
        let fast1: SocketAddr = "10.0.0.1:6881".parse().unwrap();
        let fast2: SocketAddr = "10.0.0.2:6881".parse().unwrap();
        let fast3: SocketAddr = "10.0.0.3:6881".parse().unwrap();
        let slow: SocketAddr = "10.0.0.4:6881".parse().unwrap();

        let make_stats = |age_secs: u64, bps: f64| ActivePeerStats {
            connected_at: now - Duration::from_secs(age_secs),
            last_progress_at: now - Duration::from_secs(1),
            last_sample_at: now - Duration::from_secs(1),
            ema_bps: bps,
            ema_block_ms: 20.0,
            bytes_received: 64 * 1024,
            peer_token: 1,
            choking: false,
            evict_tx: None,
        };

        let mut active = HashMap::new();
        active.insert(fast1, make_stats(15, 2.0 * 1024.0 * 1024.0));
        active.insert(fast2, make_stats(15, 2.0 * 1024.0 * 1024.0));
        active.insert(fast3, make_stats(15, 2.0 * 1024.0 * 1024.0));
        active.insert(slow, make_stats(15, 20.0 * 1024.0));

        // 4 active peers with probe candidate available -> evicts worst slow peer.
        assert_eq!(
            select_preemption_victim(&active, 4, true, now, &policy),
            Some(slow)
        );

        // Anti-thrashing: without probe candidate, never evict working incumbents.
        assert_eq!(
            select_preemption_victim(&active, 4, false, now, &policy),
            None
        );

        // Grace period: slow peer connected < 10s must not be evicted.
        active.insert(slow, make_stats(5, 20.0 * 1024.0));
        assert_eq!(
            select_preemption_victim(&active, 4, true, now, &policy),
            None
        );

        // Single fast peer -> never evicted.
        let mut single_fast = HashMap::new();
        single_fast.insert(fast1, make_stats(15, 2.0 * 1024.0 * 1024.0));
        assert_eq!(
            select_preemption_victim(&single_fast, 1, true, now, &policy),
            None
        );

        // All peers fast (> 1 MiB/s, none < 15% median) -> none evicted.
        active.insert(slow, make_stats(15, 1.5 * 1024.0 * 1024.0));
        assert_eq!(
            select_preemption_victim(&active, 4, true, now, &policy),
            None
        );
    }

    #[test]
    fn rank_peer_candidates_prefers_fast_then_unknown_then_slow() {
        let now = Instant::now();
        let fast: SocketAddr = "10.0.1.1:6881".parse().unwrap();
        let unknown: SocketAddr = "10.0.1.2:6881".parse().unwrap();
        let slow: SocketAddr = "10.0.1.3:6881".parse().unwrap();
        let active: SocketAddr = "10.0.1.4:6881".parse().unwrap();
        let backed_off: SocketAddr = "10.0.1.5:6881".parse().unwrap();

        let known: HashSet<SocketAddr> = [fast, unknown, slow, active, backed_off].into();
        let connecting: HashSet<SocketAddr> = [active].into();
        let mut backoff = HashMap::new();
        backoff.insert(backed_off, now + Duration::from_secs(30));

        let mut history = HashMap::new();
        history.insert(
            fast,
            PeerScoreHistory {
                last_ema_bps: 1_500_000.0,
                bad_hash_strikes: 0,
                last_seen: now - Duration::from_secs(10),
            },
        );
        history.insert(
            slow,
            PeerScoreHistory {
                last_ema_bps: 10.0 * 1024.0,
                bad_hash_strikes: 0,
                last_seen: now - Duration::from_secs(10),
            },
        );

        let ranked = rank_peer_candidates(&known, &connecting, &backoff, &history, now);
        assert_eq!(ranked, vec![fast, unknown, slow]);
    }

    #[tokio::test]
    async fn bad_hash_strikes_escalate_backoff_and_evict_contributor() {
        let settings = StreamSettings {
            enable_dht: false,
            ..StreamSettings::default()
        };
        let engine = StreamEngine::new(0, None, false, settings);
        let hash = to_hex(&[0x55; 20]);
        engine
            .add_torrent(&hash, TorrentExtra::default(), None, false)
            .await
            .unwrap();
        let rt = engine.torrents.read().await.get(&hash).unwrap().clone();

        let active_bad: SocketAddr = "10.0.2.1:6881".parse().unwrap();
        let recent_bad: SocketAddr = "10.0.2.2:6881".parse().unwrap();
        let (evict_tx, evict_rx) = watch::channel(false);

        let now = Instant::now();
        {
            let mut active = rt
                .active_peer_stats
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            active.insert(
                active_bad,
                ActivePeerStats {
                    connected_at: now,
                    last_progress_at: now,
                    last_sample_at: now,
                    ema_bps: 0.0,
                    ema_block_ms: 0.0,
                    bytes_received: 0,
                    peer_token: 101,
                    choking: false,
                    evict_tx: Some(evict_tx),
                },
            );
        }
        {
            let mut recent = rt.recent_tokens.lock().unwrap_or_else(|e| e.into_inner());
            recent.insert(202, (recent_bad, now));
        }

        // Strike 1 for active_bad and recent_bad -> >= 60s backoff + eviction signal.
        rt.process_bad_hash_contributors(vec![(0, vec![101, 202])], now);
        assert!(
            *evict_rx.borrow(),
            "active bad-hash contributor must receive immediate eviction signal"
        );
        {
            let backoff = rt
                .peer_backoff_until
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            assert!(
                backoff
                    .get(&active_bad)
                    .is_some_and(|u| *u >= now + Duration::from_secs(60))
            );
            assert!(
                backoff
                    .get(&recent_bad)
                    .is_some_and(|u| *u >= now + Duration::from_secs(60))
            );
        }

        // Strike 2 for active_bad -> >= 300s backoff.
        rt.process_bad_hash_contributors(vec![(1, vec![101])], now);
        {
            let backoff = rt
                .peer_backoff_until
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            assert!(
                backoff
                    .get(&active_bad)
                    .is_some_and(|u| *u >= now + Duration::from_secs(300))
            );
        }
        engine.shutdown();
    }

    #[tokio::test]
    async fn swarm_preempts_slow_mock_peer_for_fast_candidate() {
        use crate::bencode::{self, BValue};
        use crate::sha1::Sha1;
        use std::collections::BTreeMap;

        let piece_len = 64 * 1024;
        let num_pieces = 8usize;
        let mut pieces_bytes = Vec::new();
        let mut raw_pieces = Vec::new();
        for i in 0..num_pieces {
            let chunk = vec![(i as u8).wrapping_add(0x41); piece_len];
            pieces_bytes.extend_from_slice(&Sha1::digest(&chunk));
            raw_pieces.push(chunk);
        }
        let total_size = (num_pieces * piece_len) as i64;
        let mut info = BTreeMap::new();
        info.insert(b"length".to_vec(), BValue::Int(total_size));
        info.insert(b"name".to_vec(), BValue::Bytes(b"preempt.mkv".to_vec()));
        info.insert(b"piece length".to_vec(), BValue::Int(piece_len as i64));
        info.insert(b"pieces".to_vec(), BValue::Bytes(pieces_bytes));
        let mut root = BTreeMap::new();
        root.insert(b"info".to_vec(), BValue::Dict(info));
        let raw_torrent = bencode::encode(&BValue::Dict(root));
        let meta = crate::metainfo::parse_torrent_bytes(&raw_torrent).unwrap();

        async fn spawn_throttled_seed(
            meta: TorrentMeta,
            pieces: Vec<Vec<u8>>,
            block_delay: Duration,
        ) -> (SocketAddr, Arc<AtomicBool>) {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let disconnected = Arc::new(AtomicBool::new(false));
            let disconnected_c = Arc::clone(&disconnected);
            let meta = Arc::new(meta);
            let pieces = Arc::new(pieces);
            tokio::spawn(async move {
                let Ok((mut stream, _)) = listener.accept().await else {
                    return;
                };
                let mut peer_hs = [0u8; 68];
                if stream.read_exact(&mut peer_hs).await.is_err() {
                    return;
                }
                let mut my_hs = [0u8; 68];
                my_hs[..20].copy_from_slice(b"\x13BitTorrent protocol");
                my_hs[25] = 0x10;
                my_hs[28..48].copy_from_slice(&meta.info_hash);
                my_hs[48..68].copy_from_slice(b"-TS0001-SLOWMOCK0000");
                if stream.write_all(&my_hs).await.is_err() {
                    return;
                }
                let bf_len = pieces.len().div_ceil(8);
                let bf = vec![0xffu8; bf_len];
                let mut bf_msg = Vec::with_capacity(5 + bf.len());
                bf_msg.extend_from_slice(&((1 + bf.len()) as u32).to_be_bytes());
                bf_msg.push(5);
                bf_msg.extend_from_slice(&bf);
                let _ = stream.write_all(&bf_msg).await;
                let _ = stream.write_all(&1u32.to_be_bytes()).await;
                let _ = stream.write_all(&[1u8]).await;

                loop {
                    let mut len_buf = [0u8; 4];
                    if stream.read_exact(&mut len_buf).await.is_err() {
                        disconnected_c.store(true, Ordering::Relaxed);
                        break;
                    }
                    let len = u32::from_be_bytes(len_buf) as usize;
                    if len == 0 {
                        continue;
                    }
                    let mut body = vec![0u8; len];
                    if stream.read_exact(&mut body).await.is_err() {
                        disconnected_c.store(true, Ordering::Relaxed);
                        break;
                    }
                    if body[0] == 6 && body.len() == 13 {
                        let deadline = tokio::time::Instant::now() + block_delay;
                        let mut peek_buf = [0u8; 1];
                        let mut closed = false;
                        while tokio::time::Instant::now() < deadline {
                            let step = Duration::from_millis(25).min(
                                deadline.saturating_duration_since(tokio::time::Instant::now()),
                            );
                            if step.is_zero() {
                                break;
                            }
                            tokio::time::sleep(step).await;
                            tokio::select! {
                                r = stream.peek(&mut peek_buf) => match r {
                                    Ok(0) | Err(_) => {
                                        closed = true;
                                        break;
                                    }
                                    Ok(_) => {}
                                },
                                _ = tokio::time::sleep(Duration::from_millis(1)) => {}
                            }
                        }
                        if closed {
                            disconnected_c.store(true, Ordering::Relaxed);
                            break;
                        }
                        let idx = u32::from_be_bytes([body[1], body[2], body[3], body[4]]) as usize;
                        let begin =
                            u32::from_be_bytes([body[5], body[6], body[7], body[8]]) as usize;
                        let rlen =
                            u32::from_be_bytes([body[9], body[10], body[11], body[12]]) as usize;
                        if let Some(p) = pieces.get(idx)
                            && let Some(slice) = p.get(begin..begin + rlen)
                        {
                            let msg_len = (9 + slice.len()) as u32;
                            let mut resp = Vec::with_capacity(4 + msg_len as usize);
                            resp.extend_from_slice(&msg_len.to_be_bytes());
                            resp.push(7);
                            resp.extend_from_slice(&(idx as u32).to_be_bytes());
                            resp.extend_from_slice(&(begin as u32).to_be_bytes());
                            resp.extend_from_slice(slice);
                            if stream.write_all(&resp).await.is_err() {
                                disconnected_c.store(true, Ordering::Relaxed);
                                break;
                            }
                        }
                    }
                }
            });
            (addr, disconnected)
        }

        // Two slow seeds (~20 KiB/s: 16 KiB per 800ms) occupy connections_limit = 2.
        let (slow1_addr, slow1_disc) =
            spawn_throttled_seed(meta.clone(), raw_pieces.clone(), Duration::from_millis(800))
                .await;
        let (slow2_addr, slow2_disc) =
            spawn_throttled_seed(meta.clone(), raw_pieces.clone(), Duration::from_millis(800))
                .await;
        let (fast_addr, _fast_stop) =
            crate::peer::spawn_mock_bt_seed(meta.clone(), raw_pieces.clone()).await;

        let settings = StreamSettings {
            cache_size_mb: 4,
            readahead_pieces: 8,
            connections_limit: 2,
            enable_dht: false,
            enable_lpd: false,
            disable_pex: true,
            retrackers_mode: 2,
            ..StreamSettings::default()
        };
        let engine = StreamEngine::new(0, None, true, settings);
        let st_info = engine
            .add_torrent("", TorrentExtra::default(), Some(&raw_torrent), false)
            .await
            .unwrap();
        let rt = engine
            .torrents
            .read()
            .await
            .get(&st_info.hash)
            .unwrap()
            .clone();
        *rt.preempt_policy.lock().unwrap_or_else(|e| e.into_inner()) = PreemptPolicy {
            check_interval: Duration::from_millis(150),
            grace_period: Duration::from_millis(350),
            median_warmup: Duration::from_millis(150),
            choke_stall_timeout: Duration::from_millis(350),
            ..PreemptPolicy::default()
        };
        {
            let mut known = rt.known_peers.lock().unwrap_or_else(|e| e.into_inner());
            known.insert(slow1_addr);
            known.insert(slow2_addr);
        }

        let st = rt.storage.read().await.clone().unwrap();
        let lease = st.register_reader(0);
        engine.ensure_swarm_started(&st_info.hash).await.unwrap();

        // Wait until both slow seeds occupy connections_limit = 2.
        tokio::time::timeout(Duration::from_secs(1), async {
            while rt.active_peers.load(Ordering::Relaxed) < 2 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("slow seeds must occupy both slots");

        // Now add the fast seed as a waiting probe candidate.
        rt.known_peers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(fast_addr);

        let file = st.meta.select_file(None).unwrap().clone();
        let mut out = Vec::with_capacity(total_size as usize);
        let mut scratch = Vec::with_capacity(64 * 1024);
        let mut pos = 0u64;
        while pos < total_size as u64 {
            let step = (64 * 1024).min((total_size as u64 - pos) as usize);
            scratch.clear();
            let n = StreamEngine::stream_file_chunk_into(
                &rt,
                &st,
                &lease,
                &file,
                pos,
                step,
                &mut scratch,
                Duration::from_secs(3),
            )
            .await
            .expect("transfer must complete promptly via fast seed after preemption");
            out.extend_from_slice(&scratch[..n]);
            pos += n as u64;
        }
        assert_eq!(out.len(), total_size as usize);
        for (i, chunk) in out.chunks(piece_len).enumerate() {
            assert_eq!(chunk, &raw_pieces[i][..]);
        }
        let _ = tokio::time::timeout(Duration::from_secs(2), async {
            while !(slow1_disc.load(Ordering::Relaxed) || slow2_disc.load(Ordering::Relaxed)) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        assert!(
            slow1_disc.load(Ordering::Relaxed) || slow2_disc.load(Ordering::Relaxed),
            "at least one slow seed must have been evicted by preemption"
        );

        drop(lease);
        engine.shutdown();
    }

    #[test]
    fn preload_budget_caps_at_quarter_of_cache() {
        let cache = 32 * 1024 * 1024;
        // 50% of 32 MiB = 16 MiB, capped at 25% = 8 MiB.
        assert_eq!(
            compute_preload_budget_bytes(cache, 50, 100 * 1024 * 1024),
            8 * 1024 * 1024
        );
        // 10% < 25%, so 10% wins.
        assert_eq!(
            compute_preload_budget_bytes(cache, 10, 100 * 1024 * 1024),
            (cache * 10) / 100
        );
        // File smaller than budget clamps to file_len.
        assert_eq!(
            compute_preload_budget_bytes(cache, 50, 2 * 1024 * 1024),
            2 * 1024 * 1024
        );
        // Zero pct or zero file_len yields 0.
        assert_eq!(compute_preload_budget_bytes(cache, 0, 100 * 1024 * 1024), 0);
        assert_eq!(compute_preload_budget_bytes(cache, 50, 0), 0);
    }

    #[test]
    fn write_bytes_atomic_skips_unchanged_and_replaces_cleanly() {
        let dir = std::env::temp_dir().join(format!("ts_atomic_write_{}", rand::random::<u32>()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("settings.json");

        write_bytes_atomic(&target, br#"{"v":1}"#).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), br#"{"v":1}"#);
        let mtime1 = std::fs::metadata(&target).unwrap().modified().unwrap();

        std::thread::sleep(Duration::from_millis(35));
        write_bytes_atomic(&target, br#"{"v":1}"#).unwrap();
        let mtime2 = std::fs::metadata(&target).unwrap().modified().unwrap();
        assert_eq!(mtime1, mtime2, "unchanged write must skip disk write");

        write_bytes_atomic(&target, br#"{"v":2}"#).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), br#"{"v":2}"#);

        let entries: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["settings.json".to_string()]);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
