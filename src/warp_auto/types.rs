//! Core state types, synchronization locks, and NAND-safe persistence for WARP Auto.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex, OnceLock};

use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, Notify};

use crate::core_mgr::WarpAccountBundle;
use crate::crypto_gen::write_bytes_with_mode_if_changed;
use crate::snapshots::data_dir_for_state;
use crate::store::{AppState, OutboundSource, RouterStoreData, unix_now_secs};

use super::policy::materialize_cached_nodes;

pub const DEFAULT_POOL_COUNT: u8 = 3;
pub const MAX_POOL_COUNT: u8 = 16;
pub const DEFAULT_INTERVAL_MINS: u32 = 360;
pub const DEFAULT_MIN_DATA_KB: u32 = 64;
pub const DEFAULT_COOLDOWN_SECS: i64 = 900;
pub(super) const REACTIVE_REPAIR_COOLDOWN_SECS: i64 = 180;
pub(super) const REACTIVE_SCAN_MIN_GAP_SECS: i64 = 120;
pub const DEFAULT_SCAN_DEADLINE_SECS: u64 = 120;
pub const DEFAULT_AWG_I1: &str = "<r 2><b 0x858000010001000000000669636c6f756403636f6d0000010001c00c000100010000105a00044d583737>";
pub const DEFAULT_MASQUE_SNI: &str = "consumer-masque.cloudflareclient.com";
/// Fixed tunnel MTU used across WARP Auto WG/AWG31/MASQUE probe & runtime nodes.
pub(crate) const WARP_AUTO_FIXED_MTU: u16 = 1280;
/// Fixed AmneziaWG 3.1 obfuscation parameters applied on top of `i1`.
pub(crate) const WARP_AUTO_AWG31_JC: u16 = 16;
pub(crate) const WARP_AUTO_AWG31_JMIN: u16 = 40;
pub(crate) const WARP_AUTO_AWG31_JMAX: u16 = 120;
pub(crate) const WARP_AUTO_AWG31_FIXED_PARAMS: &str =
    "jc=16;jmin=40;jmax=120;s=0,0,0,0;h=1,2,3,4;pad=16-128;rt=1";

/// Verify a candidate runtime directory is a non-symlink directory and (when enforced on Linux)
/// resides on RAM-backed `tmpfs` rather than flash/USB storage.
pub(super) fn verify_tmpfs_dir_with_mounts(
    dir: &Path,
    mounts_raw: &str,
    enforce_linux_tmpfs: bool,
) -> std::io::Result<PathBuf> {
    let meta = std::fs::symlink_metadata(dir)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!(
                "runtime dir is not a non-symlink directory: {}",
                dir.display()
            ),
        ));
    }
    let canonical = std::fs::canonicalize(dir)?;
    if enforce_linux_tmpfs {
        let info = crate::platform::detect_storage_info_from_mounts(&canonical, mounts_raw);
        if info.kind != crate::platform::StorageKind::TmpfsOnly {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!(
                    "refusing non-tmpfs runtime directory {} (kind={:?}, fs={})",
                    canonical.display(),
                    info.kind,
                    info.fs_type
                ),
            ));
        }
    }
    Ok(canonical)
}

/// Resolve and harden the RAM-backed temporary runtime directory for WARP Auto.
pub(super) fn warp_auto_runtime_tmpfs_dir() -> std::io::Result<PathBuf> {
    #[cfg(all(target_os = "linux", not(test)))]
    let (base, mounts_raw, enforce) = (
        crate::platform::resolve_ram_tmpfs_dir(),
        std::fs::read_to_string("/proc/mounts").unwrap_or_default(),
        true,
    );
    #[cfg(not(all(target_os = "linux", not(test))))]
    let (base, mounts_raw, enforce) = (
        std::env::temp_dir().join(format!("tachyon-rs-test-{}", std::process::id())),
        String::new(),
        false,
    );
    if let Ok(meta) = std::fs::symlink_metadata(&base)
        && (meta.file_type().is_symlink() || !meta.is_dir())
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "runtime base dir is a symlink or non-directory",
        ));
    }
    std::fs::create_dir_all(&base)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o700));
    }
    let sub = base.join("warp-auto");
    if let Ok(meta) = std::fs::symlink_metadata(&sub)
        && (meta.file_type().is_symlink() || !meta.is_dir())
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "warp-auto runtime dir is a symlink or non-directory",
        ));
    }
    std::fs::create_dir_all(&sub)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o700));
    }
    verify_tmpfs_dir_with_mounts(&sub, &mounts_raw, enforce)
}

/// Create an isolated `0o700` temporary directory inside verified RAM tmpfs (fails on pre-existing/symlink).
pub(super) fn create_private_temp_dir(prefix: &str) -> std::io::Result<PathBuf> {
    let base = warp_auto_runtime_tmpfs_dir()?;
    for _ in 0..16 {
        let p = base.join(format!(
            "{prefix}_{}_{}",
            std::process::id(),
            crate::crypto_gen::generate_hex(8)
        ));
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.create(&p) {
            Ok(()) => return Ok(p),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "failed to create private temp directory",
    ))
}

pub(super) const BUILTIN_WG_CIDRS: &[&str] = &[
    "8.6.112.0/24",
    "8.34.70.0/24",
    "8.34.146.0/24",
    "8.35.211.0/24",
    "8.39.125.0/24",
    "8.39.204.0/24",
    "8.39.214.0/24",
    "8.47.69.0/24",
    "162.159.192.0/24",
    "162.159.195.0/24",
    "188.114.96.0/24",
    "188.114.97.0/24",
    "188.114.98.0/24",
    "188.114.99.0/24",
];
pub(super) const BUILTIN_WG_PORTS: &[u16] = &[2408, 500, 1701, 4500];
pub(super) const BUILTIN_MASQUE_H3_IPS: &[&str] = &["162.159.198.1", "162.159.198.2"];
pub(super) const BUILTIN_MASQUE_H2_CIDRS: &[&str] = &["162.159.198.0/24", "162.159.199.0/24"];
pub(super) const BUILTIN_MASQUE_PORTS: &[u16] = &[443, 8095, 4500, 1701, 500, 4443, 8443];

pub(super) static WARP_AUTO_SCAN_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
pub(super) static WARP_AUTO_ACTIVE_SCANS: OnceLock<StdMutex<HashMap<String, Arc<ScanControl>>>> =
    OnceLock::new();

pub(super) fn scan_lock() -> &'static Mutex<()> {
    WARP_AUTO_SCAN_LOCK.get_or_init(|| Mutex::new(()))
}

pub(super) fn active_scans_map() -> &'static StdMutex<HashMap<String, Arc<ScanControl>>> {
    WARP_AUTO_ACTIVE_SCANS.get_or_init(|| StdMutex::new(HashMap::new()))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WarpAutoScanProgress {
    pub running: bool,
    pub phase: String,
    pub checked: usize,
    pub total: usize,
    pub found: usize,
    pub started_unix: i64,
    pub cancel_requested: bool,
}

#[derive(Debug)]
pub(super) struct ScanControl {
    cancel_requested: AtomicBool,
    pub(super) cancel_notify: Notify,
    progress: StdMutex<WarpAutoScanProgress>,
}

impl ScanControl {
    pub(super) fn new(started_unix: i64) -> Self {
        Self {
            cancel_requested: AtomicBool::new(false),
            cancel_notify: Notify::new(),
            progress: StdMutex::new(WarpAutoScanProgress {
                running: true,
                phase: "starting".to_string(),
                checked: 0,
                total: 0,
                found: 0,
                started_unix,
                cancel_requested: false,
            }),
        }
    }

    pub(super) fn set_phase(&self, phase: &str) {
        if let Ok(mut p) = self.progress.lock() {
            p.phase = phase.to_string();
        }
    }

    pub(super) fn set_counts(&self, checked: usize, total: usize, found: usize) {
        if let Ok(mut p) = self.progress.lock() {
            p.checked = checked;
            p.total = total;
            p.found = found;
        }
    }

    pub(super) fn request_cancel(&self) {
        self.cancel_requested.store(true, Ordering::Release);
        if let Ok(mut p) = self.progress.lock() {
            p.cancel_requested = true;
        }
        self.cancel_notify.notify_waiters();
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.cancel_requested.load(Ordering::Acquire)
    }

    pub(super) fn snapshot(&self) -> WarpAutoScanProgress {
        self.progress.lock().map(|p| p.clone()).unwrap_or_default()
    }
}

pub(super) struct ActiveScanRegistration {
    pub(super) source_id: String,
    pub(super) control: Arc<ScanControl>,
}

impl ActiveScanRegistration {
    pub(super) fn try_register(source_id: &str) -> Option<Self> {
        let mut map = active_scans_map().lock().unwrap_or_else(|e| e.into_inner());
        if map.contains_key(source_id) {
            return None;
        }
        let ctrl = Arc::new(ScanControl::new(unix_now_secs()));
        map.insert(source_id.to_string(), Arc::clone(&ctrl));
        Some(Self {
            source_id: source_id.to_string(),
            control: ctrl,
        })
    }
}

impl Drop for ActiveScanRegistration {
    fn drop(&mut self) {
        let mut map = active_scans_map().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cur) = map.get(&self.source_id)
            && Arc::ptr_eq(cur, &self.control)
        {
            map.remove(&self.source_id);
        }
    }
}

pub fn get_scan_progress(source_id: &str) -> WarpAutoScanProgress {
    let map = active_scans_map().lock().unwrap_or_else(|e| e.into_inner());
    map.get(source_id)
        .map(|ctrl| ctrl.snapshot())
        .unwrap_or_default()
}

pub fn cancel_warp_auto_scan(source_id: &str) -> bool {
    let target = source_id.trim();
    let map = active_scans_map().lock().unwrap_or_else(|e| e.into_inner());
    if target.is_empty() {
        let mut any = false;
        for ctrl in map.values() {
            ctrl.request_cancel();
            any = true;
        }
        return any;
    }
    if let Some(ctrl) = map.get(target) {
        ctrl.request_cancel();
        return true;
    }
    false
}

pub fn cancel_all_active_scans() {
    let _ = cancel_warp_auto_scan("");
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WarpAutoProtocol {
    #[default]
    Auto,
    Awg31,
    Masque,
    MasqueH2,
    Wg,
}

impl WarpAutoProtocol {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "awg" | "awg31" | "amneziawg" | "amneziawg31" => Self::Awg31,
            "masque" | "masque-h3" | "masque_h3" | "h3" => Self::Masque,
            "masque-h2" | "masque_h2" | "h2" => Self::MasqueH2,
            "wg" | "wireguard" => Self::Wg,
            _ => Self::Auto,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Awg31 => "awg31",
            Self::Masque => "masque",
            Self::MasqueH2 => "masque-h2",
            Self::Wg => "wg",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ScannerBackend {
    #[default]
    Auto,
    #[serde(alias = "warpscout", alias = "scanner", alias = "external")]
    BuiltIn,
}

impl ScannerBackend {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "built_in" | "builtin" | "core" | "warpscout" | "scanner" | "external" => Self::BuiltIn,
            _ => Self::Auto,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SlotHealthState {
    #[default]
    Empty,
    Healthy,
    Suspect,
    Degraded,
    Unreachable,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidateEndpoint {
    pub protocol: String,
    pub endpoint: String,
    pub host: String,
    pub port: u16,
    pub sni: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServiceCheckRecord {
    pub check_id: String,
    pub ok: bool,
    pub required: bool,
    #[serde(default)]
    pub status_code: u16,
    #[serde(default)]
    pub elapsed_ms: u32,
    #[serde(default)]
    pub bytes_transferred: usize,
    #[serde(default)]
    pub confidence: String,
    #[serde(default)]
    pub error: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ServiceEvalRecord {
    pub service_id: String,
    pub status: String,
    #[serde(default)]
    pub profile_version: String,
    #[serde(default)]
    pub profile_tier: String,
    #[serde(default)]
    pub confidence: String,
    #[serde(default)]
    pub checked_unix: i64,
    #[serde(default)]
    pub latency_ms: u32,
    #[serde(default)]
    pub jitter_ms: u32,
    #[serde(default)]
    pub loss_pct: f32,
    #[serde(default)]
    pub failure_reason: String,
    #[serde(default)]
    pub confidence_note: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verified_aspects: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unverified_aspects: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub verification_scope: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<ServiceCheckRecord>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VerifiedCandidate {
    pub protocol: String,
    pub endpoint: String,
    pub host: String,
    pub port: u16,
    pub sni: String,
    pub i1: String,
    pub colo: String,
    pub colo_country: String,
    pub exit_country: String,
    pub latency_ms: u32,
    pub jitter_ms: u32,
    pub loss_pct: f32,
    pub torn: bool,
    pub data_ok: bool,
    pub data_bytes: usize,
    pub youtube_ok: Option<bool>,
    pub discord_ok: Option<bool>,
    pub telegram_ok: Option<bool>,
    pub custom_url_ok: Option<bool>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub service_evaluations: HashMap<String, ServiceEvalRecord>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub service_match_mode: String,
    #[serde(default)]
    pub service_and_matched: bool,
    #[serde(default)]
    pub service_any_matched: bool,
    pub verified_unix: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WarpSlotState {
    pub slot: u8,
    pub tag: String,
    #[serde(default)]
    pub protocol: String,
    #[serde(default)]
    pub endpoint: String,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub sni: String,
    #[serde(default)]
    pub i1: String,
    #[serde(default)]
    pub colo: String,
    #[serde(default)]
    pub colo_country: String,
    #[serde(default)]
    pub exit_country: String,
    #[serde(default)]
    pub latency_ms: u32,
    #[serde(default)]
    pub jitter_ms: u32,
    #[serde(default)]
    pub loss_pct: f32,
    #[serde(default)]
    pub data_ok: bool,
    #[serde(default)]
    pub data_bytes: usize,
    #[serde(default)]
    pub youtube_ok: Option<bool>,
    #[serde(default)]
    pub discord_ok: Option<bool>,
    #[serde(default)]
    pub telegram_ok: Option<bool>,
    #[serde(default)]
    pub custom_url_ok: Option<bool>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub service_evaluations: HashMap<String, ServiceEvalRecord>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub service_match_mode: String,
    #[serde(default)]
    pub service_and_matched: bool,
    #[serde(default)]
    pub service_any_matched: bool,
    #[serde(default)]
    pub health: SlotHealthState,
    #[serde(default)]
    pub fail_streak: u8,
    #[serde(default)]
    pub degraded_streak: u8,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub last_verified_unix: i64,
    #[serde(default)]
    pub last_replaced_unix: i64,
    #[serde(default)]
    pub last_error: String,
    #[serde(default)]
    pub last_core_pid: u32,
    #[serde(default)]
    pub last_dial_ok: u64,
    #[serde(default)]
    pub last_dial_fail: u64,
    #[serde(default)]
    pub account: WarpAccountBundle,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WarpAutoStateFile {
    pub source_id: String,
    #[serde(default)]
    pub config_hash: String,
    #[serde(default)]
    pub last_scan_unix: i64,
    #[serde(default)]
    pub next_allowed_scan_unix: i64,
    #[serde(default)]
    pub consecutive_scan_errors: u32,
    #[serde(default)]
    pub last_error: String,
    #[serde(default)]
    pub scanner_used: String,
    #[serde(default)]
    pub last_candidates_count: usize,
    #[serde(default)]
    pub filtered_out_geo: usize,
    #[serde(default)]
    pub filtered_out_data: usize,
    #[serde(default)]
    pub filtered_out_apps: usize,
    #[serde(default)]
    pub last_duration_ms: u64,
    #[serde(default)]
    pub last_probes_sent: usize,
    #[serde(default)]
    pub last_bytes_downloaded: usize,
    #[serde(default)]
    pub masque_shared: Option<WarpAccountBundle>,
    #[serde(default)]
    pub probe_wg_account: Option<WarpAccountBundle>,
    #[serde(default)]
    pub slots: Vec<WarpSlotState>,
}

/// Redacted public status returned by REST API, ubus RPC, Diagnostics, and AI Doctor.
/// Intentionally contains zero private keys, access tokens, or device credentials.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WarpSlotPublicStatus {
    pub slot: u8,
    pub tag: String,
    pub protocol: String,
    pub endpoint: String,
    pub colo: String,
    pub colo_country: String,
    pub exit_country: String,
    pub latency_ms: u32,
    pub jitter_ms: u32,
    pub loss_pct: f32,
    pub data_ok: bool,
    pub data_bytes: usize,
    pub youtube_ok: Option<bool>,
    pub discord_ok: Option<bool>,
    pub telegram_ok: Option<bool>,
    pub custom_url_ok: Option<bool>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub service_evaluations: HashMap<String, ServiceEvalRecord>,
    #[serde(default)]
    pub service_and_matched: bool,
    #[serde(default)]
    pub service_any_matched: bool,
    pub health: SlotHealthState,
    pub fail_streak: u8,
    pub pinned: bool,
    #[serde(default)]
    pub manually_selected: bool,
    #[serde(default)]
    pub failover_bound: bool,
    pub last_verified_unix: i64,
    pub last_replaced_unix: i64,
    pub last_error: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WarpAutoPublicStatus {
    pub source_id: String,
    pub name: String,
    pub enabled: bool,
    pub protocol: String,
    pub target_count: u8,
    pub interval_mins: u32,
    pub conservative: bool,
    #[serde(default)]
    pub replace_degraded: bool,
    pub scanner_mode: String,
    pub scanner_used: String,
    pub scanner_installed: bool,
    pub scanner_path: String,
    #[serde(default)]
    pub scanner_version: String,
    #[serde(default)]
    pub scanner_compatible: bool,
    pub last_scan_unix: i64,
    pub next_allowed_scan_unix: i64,
    pub consecutive_scan_errors: u32,
    pub last_error: String,
    pub last_candidates_count: usize,
    pub filtered_out_geo: usize,
    pub filtered_out_data: usize,
    pub filtered_out_apps: usize,
    #[serde(default)]
    pub last_duration_ms: u64,
    #[serde(default)]
    pub last_probes_sent: usize,
    #[serde(default)]
    pub last_bytes_downloaded: usize,
    pub healthy_slots: usize,
    pub degraded_slots: usize,
    #[serde(default)]
    pub unreachable_slots: usize,
    #[serde(default)]
    pub scan_progress: WarpAutoScanProgress,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub services: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub match_mode: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub resource_tier: String,
    #[serde(default)]
    pub qualified_slots: usize,
    #[serde(default)]
    pub partial_slots: usize,
    #[serde(default)]
    pub stale_slots: usize,
    #[serde(default)]
    pub untested_slots: usize,
    pub slots: Vec<WarpSlotPublicStatus>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReconciliationPlan {
    pub replaced_slots: Vec<u8>,
    pub added_slots: Vec<u8>,
    pub kept_healthy_slots: Vec<u8>,
    pub aborted_reason: Option<String>,
    pub config_changed: bool,
}

pub fn slot_tag(source_id: &str, slot: u8) -> String {
    format!("warp-auto-{source_id}-{slot}")
}

pub fn effective_pool_count(src: &OutboundSource) -> u8 {
    if src.warp_auto_count == 0 {
        DEFAULT_POOL_COUNT
    } else {
        src.warp_auto_count.clamp(1, MAX_POOL_COUNT)
    }
}

pub fn effective_interval_mins(src: &OutboundSource) -> u32 {
    match src.warp_auto_interval_mins {
        None => DEFAULT_INTERVAL_MINS,
        Some(0) => 0,
        Some(n) => n.clamp(15, 10_080),
    }
}

pub fn effective_min_data_kb(src: &OutboundSource) -> u32 {
    if src.warp_auto_min_data_kb == 0 {
        DEFAULT_MIN_DATA_KB
    } else {
        src.warp_auto_min_data_kb.clamp(1, 4096)
    }
}

pub fn effective_conservative(src: &OutboundSource) -> bool {
    src.warp_auto_conservative.unwrap_or(true)
}

pub fn sanitize_source_id(raw: &str) -> String {
    let clean: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(64)
        .collect();
    if clean.is_empty() {
        "warp_auto".to_string()
    } else {
        clean
    }
}

pub fn warp_auto_dir_from_data_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("warp-auto")
}

pub fn state_file_path(data_dir: &Path, source_id: &str) -> PathBuf {
    warp_auto_dir_from_data_dir(data_dir).join(format!("{}.json", sanitize_source_id(source_id)))
}

pub fn pending_state_file_path(st_path: &Path) -> PathBuf {
    let mut os = st_path.as_os_str().to_os_string();
    os.push(".pending");
    PathBuf::from(os)
}

/// Read a regular non-symlink UTF-8 file bounded by `max_bytes`.
pub(super) fn read_bounded_non_symlink_text(path: &Path, max_bytes: usize) -> Option<String> {
    use std::io::Read as _;
    let meta = std::fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return None;
    }
    let limit = u64::try_from(max_bytes).unwrap_or(u64::MAX);
    if meta.len() > limit {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    let mut raw = String::new();
    file.take(limit.saturating_add(1))
        .read_to_string(&mut raw)
        .ok()?;
    (raw.len() <= max_bytes).then_some(raw)
}

pub fn load_state_file(path: &Path) -> Option<WarpAutoStateFile> {
    const MAX_STATE_BYTES: usize = 4 * 1024 * 1024;
    let raw = read_bounded_non_symlink_text(path, MAX_STATE_BYTES)?;
    serde_json::from_str(&raw).ok()
}

pub fn save_state_file(path: &Path, st: &WarpAutoStateFile) -> anyhow::Result<bool> {
    if let Some(parent) = path.parent() {
        if let Ok(meta) = std::fs::symlink_metadata(parent)
            && (meta.file_type().is_symlink() || !meta.is_dir())
        {
            anyhow::bail!(
                "refusing to save WARP Auto state into symlinked dir: {}",
                parent.display()
            );
        }
        std::fs::create_dir_all(parent)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
    }
    let bytes = serde_json::to_vec_pretty(st)?;
    write_bytes_with_mode_if_changed(path, &bytes, 0o600)
}

pub fn delete_warp_auto_state_in_dir(data_dir: &Path, source_id: &str) {
    let st_path = state_file_path(data_dir, source_id);
    let pending = pending_state_file_path(&st_path);
    let _ = std::fs::remove_file(&pending);
    let _ = std::fs::remove_file(&st_path);
}

pub fn delete_warp_auto_state(state: &AppState, source_id: &str) {
    let data_dir = data_dir_for_state(state);
    delete_warp_auto_state_in_dir(&data_dir, source_id);
}

pub fn prune_orphan_state_files(state: &AppState, store: &RouterStoreData) {
    let valid_ids: HashSet<String> = store
        .outbound_sources
        .iter()
        .filter(|s| s.source_type == "warp_auto")
        .map(|s| format!("{}.json", sanitize_source_id(&s.id)))
        .collect();
    let dir = warp_auto_dir_from_data_dir(&data_dir_for_state(state));
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return;
    };
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(base) = name.strip_suffix(".pending") {
            if !valid_ids.contains(base) {
                let _ = std::fs::remove_file(entry.path());
            }
        } else if name.ends_with(".json") && !valid_ids.contains(&name) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

pub fn reconcile_pending_state_in_dir(data_dir: &Path, store: &RouterStoreData) {
    let dir = warp_auto_dir_from_data_dir(data_dir);
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return;
    };
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(base_json) = name.strip_suffix(".pending") else {
            continue;
        };
        let pending_path = entry.path();
        let final_path = dir.join(base_json);
        let matching_src = store.outbound_sources.iter().find(|s| {
            s.source_type == "warp_auto"
                && format!("{}.json", sanitize_source_id(&s.id)) == base_json
        });
        let promote = matching_src.is_some_and(|src| {
            let Some(pending_st) = load_state_file(&pending_path) else {
                return false;
            };
            let pending_nodes = materialize_cached_nodes(&pending_st.slots);
            let pending_pairs: Vec<(&str, &str, u16)> = pending_nodes
                .iter()
                .map(|n| (n.tag.as_str(), n.server.as_str(), n.server_port))
                .collect();
            let store_pairs: Vec<(&str, &str, u16)> = src
                .cached_nodes
                .iter()
                .map(|n| (n.tag.as_str(), n.server.as_str(), n.server_port))
                .collect();
            !pending_pairs.is_empty() && pending_pairs == store_pairs
        });
        if promote {
            let final_is_sym =
                std::fs::symlink_metadata(&final_path).is_ok_and(|m| m.file_type().is_symlink());
            let pending_is_sym =
                std::fs::symlink_metadata(&pending_path).is_ok_and(|m| m.file_type().is_symlink());
            if !final_is_sym && !pending_is_sym {
                let _ = std::fs::rename(&pending_path, &final_path);
            } else {
                let _ = std::fs::remove_file(&pending_path);
            }
        } else {
            let _ = std::fs::remove_file(&pending_path);
        }
    }
}

pub async fn reconcile_pending_state_files(state: &AppState) {
    let data_dir = data_dir_for_state(state);
    let store = state.data.read().await;
    reconcile_pending_state_in_dir(&data_dir, &store);
}
