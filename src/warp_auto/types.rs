//! Core state types, synchronization locks, and NAND-safe persistence for WARP Auto.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex, OnceLock};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::sync::{Mutex, Notify};

use crate::config_gen::{normalize_awg_tag_chain, parse_awg_h_value, wg_h1_allows_reserved};
use crate::core_mgr::WarpAccountBundle;
use crate::crypto_gen::write_bytes_with_mode_if_changed;
use crate::snapshots::data_dir_for_state;
use crate::store::{AppState, OutboundSource, RouterStoreData, unix_now_secs};

use super::policy::materialize_cached_nodes_for_source;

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
/// Default AmneziaWG 2.0 obfuscation presets when no user override is provided.
pub(crate) const WARP_AUTO_AWG20_JC: u16 = 4;
pub(crate) const WARP_AUTO_AWG20_JMIN: u16 = 40;
pub(crate) const WARP_AUTO_AWG20_JMAX: u16 = 70;
pub(crate) const WARP_AUTO_AWG20_S1: u16 = 0;
pub(crate) const WARP_AUTO_AWG20_S2: u16 = 0;
/// Default AmneziaWG 3.1 obfuscation parameters applied on top of `i1`.
pub(crate) const WARP_AUTO_AWG31_JC: u16 = 16;
pub(crate) const WARP_AUTO_AWG31_JMIN: u16 = 40;
pub(crate) const WARP_AUTO_AWG31_JMAX: u16 = 120;
pub(crate) const WARP_AUTO_AWG31_S1: u16 = 0;
pub(crate) const WARP_AUTO_AWG31_S2: u16 = 0;
pub(crate) const WARP_AUTO_AWG31_S3: u16 = 0;
pub(crate) const WARP_AUTO_AWG31_S4: u16 = 0;
pub(crate) const WARP_AUTO_AWG31_H1: &str = "1";
pub(crate) const WARP_AUTO_AWG31_H2: &str = "2";
pub(crate) const WARP_AUTO_AWG31_H3: &str = "3";
pub(crate) const WARP_AUTO_AWG31_H4: &str = "4";
pub(crate) const WARP_AUTO_AWG31_CONTENT_PADDING: &str = "16-128";
pub(crate) const WARP_AUTO_AWG31_RANDOM_TRAILERS: bool = true;
#[cfg(test)]
pub(crate) const WARP_AUTO_AWG31_FIXED_PARAMS: &str =
    "jc=16;jmin=40;jmax=120;s=0,0,0,0;h=1,2,3,4;pad=16-128;rt=1";

pub(crate) const WARP_AUTO_AWG_ALL_JSON_KEYS: &[&str] = &[
    "jc",
    "jmin",
    "jmax",
    "s1",
    "s2",
    "s3",
    "s4",
    "h1",
    "h2",
    "h3",
    "h4",
    "j1",
    "j2",
    "j3",
    "i1",
    "i2",
    "i3",
    "i4",
    "i5",
    "content_padding_addition",
    "random_trailers",
];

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

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedScanProgress {
    pid: u32,
    progress: WarpAutoScanProgress,
}

fn scan_progress_file_name(source_id: &str) -> String {
    let safe: String = source_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = safe.trim_matches('_');
    let slug = if trimmed.is_empty() {
        "default"
    } else {
        trimmed
    };
    format!("scan-progress-{slug}.json")
}

fn scan_progress_path(source_id: &str) -> std::io::Result<PathBuf> {
    Ok(warp_auto_runtime_tmpfs_dir()?.join(scan_progress_file_name(source_id)))
}

fn is_scan_process_alive(pid: u32, started_unix: i64) -> bool {
    if pid == 0 {
        return false;
    }
    let now = unix_now_secs();
    let max_age = i64::try_from(DEFAULT_SCAN_DEADLINE_SECS).unwrap_or(120) + 180;
    if started_unix <= 0 || now.saturating_sub(started_unix) > max_age {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
            return false;
        };
        let Some(rparen) = stat.rfind(')') else {
            return false;
        };
        let state = stat
            .get(rparen + 1..)
            .and_then(|rest| rest.trim_start().bytes().next());
        !matches!(state, None | Some(b'Z' | b'X' | b'x'))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        true
    }
}

fn persist_scan_progress_snapshot(source_id: &str, progress: &WarpAutoScanProgress) {
    if source_id.trim().is_empty() {
        return;
    }
    let Ok(path) = scan_progress_path(source_id) else {
        return;
    };
    let payload = PersistedScanProgress {
        pid: std::process::id(),
        progress: progress.clone(),
    };
    let Ok(bytes) = serde_json::to_vec(&payload) else {
        return;
    };
    let Some(parent) = path.parent() else {
        return;
    };
    let tmp_name = format!(
        ".tmp.{}.{}",
        scan_progress_file_name(source_id),
        std::process::id()
    );
    let tmp_path = parent.join(tmp_name);
    if std::fs::write(&tmp_path, &bytes).is_ok() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o600));
        }
        if std::fs::rename(&tmp_path, &path).is_err() {
            let _ = std::fs::remove_file(&tmp_path);
        }
    }
}

fn remove_persisted_scan_progress(source_id: &str) {
    if source_id.trim().is_empty() {
        return;
    }
    if let Ok(path) = scan_progress_path(source_id) {
        let _ = std::fs::remove_file(path);
    }
}

pub(super) fn cleanup_if_stale_progress_file(path: &Path) -> bool {
    let Ok(raw) = std::fs::read(path) else {
        let _ = std::fs::remove_file(path);
        return true;
    };
    let Ok(parsed) = serde_json::from_slice::<PersistedScanProgress>(&raw) else {
        let _ = std::fs::remove_file(path);
        return true;
    };
    if !parsed.progress.running || !is_scan_process_alive(parsed.pid, parsed.progress.started_unix)
    {
        let _ = std::fs::remove_file(path);
        return true;
    }
    false
}

pub(super) fn read_persisted_scan_progress_at(path: &Path) -> WarpAutoScanProgress {
    let Ok(raw) = std::fs::read(path) else {
        return WarpAutoScanProgress::default();
    };
    let Ok(parsed) = serde_json::from_slice::<PersistedScanProgress>(&raw) else {
        let _ = std::fs::remove_file(path);
        return WarpAutoScanProgress::default();
    };
    if !parsed.progress.running || !is_scan_process_alive(parsed.pid, parsed.progress.started_unix)
    {
        let _ = std::fs::remove_file(path);
        return WarpAutoScanProgress::default();
    }
    parsed.progress
}

#[derive(Debug)]
pub(super) struct ScanControl {
    source_id: String,
    cancel_requested: AtomicBool,
    pub(super) cancel_notify: Notify,
    progress: StdMutex<WarpAutoScanProgress>,
}

impl ScanControl {
    pub(super) fn new_with_source(source_id: &str, started_unix: i64) -> Self {
        let ctrl = Self {
            source_id: source_id.to_string(),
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
        };
        if let Ok(p) = ctrl.progress.lock() {
            persist_scan_progress_snapshot(&ctrl.source_id, &p);
        }
        ctrl
    }

    #[cfg(test)]
    pub(super) fn new(started_unix: i64) -> Self {
        Self::new_with_source("", started_unix)
    }

    pub(super) fn set_phase(&self, phase: &str) {
        if let Ok(mut p) = self.progress.lock() {
            p.phase = phase.to_string();
            persist_scan_progress_snapshot(&self.source_id, &p);
        }
    }

    pub(super) fn set_counts(&self, checked: usize, total: usize, found: usize) {
        if let Ok(mut p) = self.progress.lock() {
            p.checked = checked;
            p.total = total;
            p.found = found;
            persist_scan_progress_snapshot(&self.source_id, &p);
        }
    }

    pub(super) fn request_cancel(&self) {
        self.cancel_requested.store(true, Ordering::Release);
        if let Ok(mut p) = self.progress.lock() {
            p.cancel_requested = true;
            persist_scan_progress_snapshot(&self.source_id, &p);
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
        let ctrl = Arc::new(ScanControl::new_with_source(source_id, unix_now_secs()));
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
            remove_persisted_scan_progress(&self.source_id);
        }
    }
}

pub fn get_scan_progress(source_id: &str) -> WarpAutoScanProgress {
    {
        let map = active_scans_map().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ctrl) = map.get(source_id) {
            return ctrl.snapshot();
        }
    }
    let Ok(path) = scan_progress_path(source_id) else {
        return WarpAutoScanProgress::default();
    };
    read_persisted_scan_progress_at(&path)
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
    Awg20,
    Awg31,
    Masque,
    MasqueH2,
    Wg,
}

impl WarpAutoProtocol {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "awg2" | "awg20" | "awg2.0" | "amneziawg2" | "amneziawg20" | "amneziawg2.0" => {
                Self::Awg20
            }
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
            Self::Awg20 => "awg20",
            Self::Awg31 => "awg31",
            Self::Masque => "masque",
            Self::MasqueH2 => "masque-h2",
            Self::Wg => "wg",
        }
    }

    pub fn is_awg(self) -> bool {
        matches!(self, Self::Awg20 | Self::Awg31)
    }

    pub fn is_wg_family(self) -> bool {
        matches!(self, Self::Awg20 | Self::Awg31 | Self::Wg)
    }
}

#[inline]
pub(crate) fn is_masque_protocol(proto: &str) -> bool {
    matches!(proto.trim(), "masque" | "masque-h2")
}

#[inline]
pub(crate) fn is_awg_protocol(proto: &str) -> bool {
    matches!(proto.trim(), "awg20" | "awg31")
}

#[inline]
pub(crate) fn is_wg_family_protocol(proto: &str) -> bool {
    matches!(proto.trim(), "awg20" | "awg31" | "wg")
}

#[inline]
pub(crate) fn opt_trimmed(v: Option<&str>) -> Option<&str> {
    v.map(str::trim).filter(|s| !s.is_empty())
}

pub(crate) fn resolve_effective_masque_sni(src: &OutboundSource) -> String {
    let selected = WarpAutoProtocol::parse(&src.warp_auto_protocol);
    if !matches!(
        selected,
        WarpAutoProtocol::Auto | WarpAutoProtocol::Masque | WarpAutoProtocol::MasqueH2
    ) {
        return DEFAULT_MASQUE_SNI.to_string();
    }
    opt_trimmed(src.warp_auto_sni.as_deref())
        .unwrap_or(DEFAULT_MASQUE_SNI)
        .to_string()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResolvedWarpAutoAwgProfile {
    pub is_awg31: bool,
    pub jc: u16,
    pub jmin: u16,
    pub jmax: u16,
    pub s1: u16,
    pub s2: u16,
    pub s3: u16,
    pub s4: u16,
    pub h1: String,
    pub h2: String,
    pub h3: String,
    pub h4: String,
    pub mtu: u16,
    pub j1: Option<String>,
    pub j2: Option<String>,
    pub j3: Option<String>,
    pub i1: String,
    pub i2: Option<String>,
    pub i3: Option<String>,
    pub i4: Option<String>,
    pub i5: Option<String>,
}

impl ResolvedWarpAutoAwgProfile {
    pub(crate) fn defaults_for_protocol(proto: &str) -> Option<Self> {
        match proto.trim() {
            "awg20" => Some(Self {
                is_awg31: false,
                jc: WARP_AUTO_AWG20_JC,
                jmin: WARP_AUTO_AWG20_JMIN,
                jmax: WARP_AUTO_AWG20_JMAX,
                s1: WARP_AUTO_AWG20_S1,
                s2: WARP_AUTO_AWG20_S2,
                s3: 0,
                s4: 0,
                h1: WARP_AUTO_AWG31_H1.to_string(),
                h2: WARP_AUTO_AWG31_H2.to_string(),
                h3: WARP_AUTO_AWG31_H3.to_string(),
                h4: WARP_AUTO_AWG31_H4.to_string(),
                mtu: WARP_AUTO_FIXED_MTU,
                j1: None,
                j2: None,
                j3: None,
                i1: String::new(),
                i2: None,
                i3: None,
                i4: None,
                i5: None,
            }),
            "awg31" => Some(Self {
                is_awg31: true,
                jc: WARP_AUTO_AWG31_JC,
                jmin: WARP_AUTO_AWG31_JMIN,
                jmax: WARP_AUTO_AWG31_JMAX,
                s1: WARP_AUTO_AWG31_S1,
                s2: WARP_AUTO_AWG31_S2,
                s3: WARP_AUTO_AWG31_S3,
                s4: WARP_AUTO_AWG31_S4,
                h1: WARP_AUTO_AWG31_H1.to_string(),
                h2: WARP_AUTO_AWG31_H2.to_string(),
                h3: WARP_AUTO_AWG31_H3.to_string(),
                h4: WARP_AUTO_AWG31_H4.to_string(),
                mtu: WARP_AUTO_FIXED_MTU,
                j1: None,
                j2: None,
                j3: None,
                i1: DEFAULT_AWG_I1.to_string(),
                i2: None,
                i3: None,
                i4: None,
                i5: None,
            }),
            _ => None,
        }
    }

    pub(crate) fn resolve_for_protocol(src: &OutboundSource, node_proto: &str) -> Option<Self> {
        let mut prof = Self::defaults_for_protocol(node_proto)?;
        let selected = WarpAutoProtocol::parse(&src.warp_auto_protocol);
        // Ignore stale AWG overrides when the active transport is pure MASQUE or WireGuard.
        if !matches!(
            selected,
            WarpAutoProtocol::Auto | WarpAutoProtocol::Awg20 | WarpAutoProtocol::Awg31
        ) {
            return Some(prof);
        }
        if let Some(jc) = src.warp_auto_awg_jc {
            prof.jc = jc;
        }
        if let Some(jmin) = src.warp_auto_awg_jmin {
            prof.jmin = jmin;
        }
        if let Some(jmax) = src.warp_auto_awg_jmax {
            prof.jmax = jmax;
        }
        if let Some(s1) = src.warp_auto_awg_s1 {
            prof.s1 = s1;
        }
        if let Some(s2) = src.warp_auto_awg_s2 {
            prof.s2 = s2;
        }
        if let Some(h1) = opt_trimmed(src.warp_auto_awg_h1.as_deref()) {
            prof.h1 = h1.to_string();
        }
        if let Some(h2) = opt_trimmed(src.warp_auto_awg_h2.as_deref()) {
            prof.h2 = h2.to_string();
        }
        if let Some(h3) = opt_trimmed(src.warp_auto_awg_h3.as_deref()) {
            prof.h3 = h3.to_string();
        }
        if let Some(h4) = opt_trimmed(src.warp_auto_awg_h4.as_deref()) {
            prof.h4 = h4.to_string();
        }
        if let Some(mtu) = src.warp_auto_awg_mtu {
            prof.mtu = mtu;
        }
        if prof.is_awg31 && matches!(selected, WarpAutoProtocol::Auto | WarpAutoProtocol::Awg31) {
            if let Some(s3) = src.warp_auto_awg_s3 {
                prof.s3 = s3;
            }
            if let Some(s4) = src.warp_auto_awg_s4 {
                prof.s4 = s4;
            }
            prof.j1 =
                opt_trimmed(src.warp_auto_awg_j1.as_deref()).and_then(normalize_awg_tag_chain);
            prof.j2 =
                opt_trimmed(src.warp_auto_awg_j2.as_deref()).and_then(normalize_awg_tag_chain);
            prof.j3 =
                opt_trimmed(src.warp_auto_awg_j3.as_deref()).and_then(normalize_awg_tag_chain);
            if let Some(i1) =
                opt_trimmed(src.warp_auto_awg_i1.as_deref()).and_then(normalize_awg_tag_chain)
            {
                prof.i1 = i1;
            }
            prof.i2 =
                opt_trimmed(src.warp_auto_awg_i2.as_deref()).and_then(normalize_awg_tag_chain);
            prof.i3 =
                opt_trimmed(src.warp_auto_awg_i3.as_deref()).and_then(normalize_awg_tag_chain);
            prof.i4 =
                opt_trimmed(src.warp_auto_awg_i4.as_deref()).and_then(normalize_awg_tag_chain);
            prof.i5 =
                opt_trimmed(src.warp_auto_awg_i5.as_deref()).and_then(normalize_awg_tag_chain);
        }
        Some(prof)
    }

    pub(crate) fn apply_to_outbound_json(&self, obj: &mut Map<String, Value>) {
        for &k in WARP_AUTO_AWG_ALL_JSON_KEYS {
            obj.remove(k);
        }
        let eff_jmax = self.jmax.max(self.jmin);
        obj.insert("mtu".into(), json!(self.mtu));
        obj.insert("jc".into(), json!(self.jc));
        obj.insert("jmin".into(), json!(self.jmin));
        obj.insert("jmax".into(), json!(eff_jmax));
        obj.insert("s1".into(), json!(self.s1));
        obj.insert("s2".into(), json!(self.s2));
        for (h_key, h_raw, h_def) in [
            ("h1", self.h1.as_str(), 1u32),
            ("h2", self.h2.as_str(), 2u32),
            ("h3", self.h3.as_str(), 3u32),
            ("h4", self.h4.as_str(), 4u32),
        ] {
            let val = parse_awg_h_value(h_raw).unwrap_or_else(|| json!(h_def));
            obj.insert(h_key.into(), val);
        }
        if !wg_h1_allows_reserved(obj.get("h1")) {
            obj.remove("reserved");
            if let Some(peers) = obj.get_mut("peers").and_then(Value::as_array_mut) {
                for peer in peers {
                    if let Some(peer_obj) = peer.as_object_mut() {
                        peer_obj.remove("reserved");
                    }
                }
            }
        }
        if self.is_awg31 {
            obj.insert("s3".into(), json!(self.s3));
            obj.insert("s4".into(), json!(self.s4));
            for (k, opt_v) in [
                ("j1", self.j1.as_deref()),
                ("j2", self.j2.as_deref()),
                ("j3", self.j3.as_deref()),
            ] {
                if let Some(v) = opt_v.and_then(normalize_awg_tag_chain) {
                    obj.insert(k.into(), json!(v));
                }
            }
            let i1 =
                normalize_awg_tag_chain(&self.i1).unwrap_or_else(|| DEFAULT_AWG_I1.to_string());
            obj.insert("i1".into(), json!(i1));
            for (k, opt_v) in [
                ("i2", self.i2.as_deref()),
                ("i3", self.i3.as_deref()),
                ("i4", self.i4.as_deref()),
                ("i5", self.i5.as_deref()),
            ] {
                if let Some(v) = opt_v.and_then(normalize_awg_tag_chain) {
                    obj.insert(k.into(), json!(v));
                }
            }
            obj.insert(
                "content_padding_addition".into(),
                json!(WARP_AUTO_AWG31_CONTENT_PADDING),
            );
            obj.insert(
                "random_trailers".into(),
                json!(WARP_AUTO_AWG31_RANDOM_TRAILERS),
            );
        }
    }

    pub(crate) fn params_signature(&self) -> String {
        let mut s = if self.is_awg31 {
            format!(
                "jc={};jmin={};jmax={};s={},{},{},{};h={},{},{},{};pad={};rt=1",
                self.jc,
                self.jmin,
                self.jmax.max(self.jmin),
                self.s1,
                self.s2,
                self.s3,
                self.s4,
                self.h1,
                self.h2,
                self.h3,
                self.h4,
                WARP_AUTO_AWG31_CONTENT_PADDING
            )
        } else {
            format!(
                "jc={};jmin={};jmax={};s={},{};h={},{},{},{}",
                self.jc,
                self.jmin,
                self.jmax.max(self.jmin),
                self.s1,
                self.s2,
                self.h1,
                self.h2,
                self.h3,
                self.h4
            )
        };
        if self.is_awg31 {
            for (k, opt_v) in [
                ("j1", self.j1.as_deref()),
                ("j2", self.j2.as_deref()),
                ("j3", self.j3.as_deref()),
                ("i2", self.i2.as_deref()),
                ("i3", self.i3.as_deref()),
                ("i4", self.i4.as_deref()),
                ("i5", self.i5.as_deref()),
            ] {
                if let Some(v) = opt_v {
                    s.push(';');
                    s.push_str(k);
                    s.push('=');
                    s.push_str(v);
                }
            }
        }
        s
    }

    pub(crate) fn native_h_u32(raw: &str, default_val: u32) -> u32 {
        match parse_awg_h_value(raw) {
            Some(Value::Number(n)) => n
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or(default_val),
            Some(Value::String(s)) => s
                .split('-')
                .next()
                .and_then(|p| p.trim().parse::<u32>().ok())
                .unwrap_or(default_val),
            _ => default_val,
        }
    }

    pub(crate) fn extra_cps_packets(&self) -> Vec<String> {
        if !self.is_awg31 {
            return Vec::new();
        }
        [
            self.i2.as_deref(),
            self.i3.as_deref(),
            self.i4.as_deref(),
            self.i5.as_deref(),
            self.j1.as_deref(),
            self.j2.as_deref(),
            self.j3.as_deref(),
        ]
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect()
    }
}

fn infer_outbound_node_protocol<'a>(node_proto: &'a str, obj: &Map<String, Value>) -> &'a str {
    let trimmed = node_proto.trim();
    if !trimmed.is_empty() {
        return trimmed;
    }
    match obj.get("type").and_then(Value::as_str).unwrap_or("") {
        "masque" => "masque",
        "wireguard" => {
            if obj.contains_key("s3") || obj.contains_key("i1") {
                "awg31"
            } else if obj.contains_key("jc") {
                "awg20"
            } else {
                "wg"
            }
        }
        _ => "",
    }
}

pub fn apply_runtime_transport_overrides(
    src: &OutboundSource,
    node_proto: &str,
    obj: &mut Map<String, Value>,
) {
    let eff_proto = infer_outbound_node_protocol(node_proto, obj);
    if is_masque_protocol(eff_proto) {
        for &k in WARP_AUTO_AWG_ALL_JSON_KEYS {
            obj.remove(k);
        }
        obj.insert("mtu".into(), json!(WARP_AUTO_FIXED_MTU));
        let masque_selected = matches!(
            WarpAutoProtocol::parse(&src.warp_auto_protocol),
            WarpAutoProtocol::Auto | WarpAutoProtocol::Masque | WarpAutoProtocol::MasqueH2
        );
        let override_sni = if masque_selected {
            opt_trimmed(src.warp_auto_sni.as_deref())
        } else {
            None
        };
        let tls_obj = obj
            .entry("tls".to_string())
            .or_insert_with(|| json!({ "enabled": true }));
        if let Some(tls_map) = tls_obj.as_object_mut() {
            tls_map.insert("enabled".into(), json!(true));
            if let Some(sni) = override_sni {
                tls_map.insert("server_name".into(), json!(sni));
            } else {
                let has_existing_sni = tls_map
                    .get("server_name")
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.trim().is_empty());
                if !has_existing_sni {
                    tls_map.insert("server_name".into(), json!(DEFAULT_MASQUE_SNI));
                }
            }
        }
        return;
    }
    if is_awg_protocol(eff_proto)
        && let Some(profile) = ResolvedWarpAutoAwgProfile::resolve_for_protocol(src, eff_proto)
    {
        profile.apply_to_outbound_json(obj);
        return;
    }
    if eff_proto == "wg" {
        for &k in WARP_AUTO_AWG_ALL_JSON_KEYS {
            obj.remove(k);
        }
        obj.insert("mtu".into(), json!(WARP_AUTO_FIXED_MTU));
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
            let pending_nodes = materialize_cached_nodes_for_source(src, &pending_st.slots);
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
