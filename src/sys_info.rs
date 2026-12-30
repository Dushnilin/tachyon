//! Zero-dependency host telemetry, PID-recycling-safe process identity (`pid + starttime + boot_id`),
//! and LAN neighbor / DHCP lease discovery for OpenWrt routers.

use std::collections::HashMap;
use std::net::UdpSocket;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::platform;
use crate::platform_keenetic::{self, KeeneticHostEntry, KeeneticVersionInfo};

type KeeneticVersionCacheEntry = (Instant, Option<KeeneticVersionInfo>);

static DAEMON_START_INSTANT: OnceLock<Instant> = OnceLock::new();
static KEENETIC_VERSION_CACHE: OnceLock<Mutex<Option<KeeneticVersionCacheEntry>>> = OnceLock::new();
static KEENETIC_VERSION_INFLIGHT: AtomicBool = AtomicBool::new(false);
static KEENETIC_HOTSPOT_CACHE: OnceLock<Mutex<(Option<Instant>, Vec<KeeneticHostEntry>)>> =
    OnceLock::new();
static KEENETIC_HOTSPOT_INFLIGHT: AtomicBool = AtomicBool::new(false);

const KEENETIC_VERSION_CACHE_TTL: Duration = Duration::from_secs(300);
const KEENETIC_HOTSPOT_CACHE_TTL: Duration = Duration::from_secs(15);

pub fn init_daemon_start_time() {
    let _ = DAEMON_START_INSTANT.get_or_init(Instant::now);
}

pub fn daemon_uptime_secs() -> u64 {
    DAEMON_START_INSTANT
        .get_or_init(Instant::now)
        .elapsed()
        .as_secs()
        .max(1)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DnsmasqStatus {
    pub running: bool,
    pub pid: u32,
    pub memory_rss_mb: u64,
    pub uptime_secs: u64,
    pub cache_size: u32,
    pub local_cache_enabled: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HostSysInfo {
    pub os: String,
    pub arch: String,
    pub hostname: String,
    pub mem_total_bytes: u64,
    pub mem_used_bytes: u64,
    pub memory_total_mb: u64,
    pub memory_used_mb: u64,
    pub zram_total_bytes: u64,
    pub zram_used_bytes: u64,
    #[serde(default)]
    pub flash_total_bytes: u64,
    #[serde(default)]
    pub flash_used_bytes: u64,
    pub cpu_temp_c: f32,
    pub panel_rss_bytes: u64,
    pub host_uptime_secs: u64,
    pub load_avg: String,
    pub router_model: String,
    pub openwrt_release: String,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub firewall_backend: String,
    #[serde(default)]
    pub storage_kind: String,
    #[serde(default)]
    pub storage_fs: String,
    #[serde(default)]
    pub storage_mount: String,
    #[serde(default)]
    pub runtime_tmpfs_ok: bool,
    #[serde(default)]
    pub mem_avail_unknown: bool,
}

/// Triple process identity (`pid` + `/proc/<pid>/stat` `starttime` + `/proc/sys/kernel/random/boot_id`)
/// matching `core/process.uc` to prevent PID recycling false positives.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessIdentity {
    pub pid: u32,
    pub starttime_ticks: u64,
    pub boot_id: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LanDevice {
    pub ip: String,
    pub mac: String,
    pub hostname: String,
    #[serde(default)]
    pub custom_name: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub vendor: String,
    pub interface: String,
    pub reachable: bool,
    pub lease_expires: i64,
    #[serde(default)]
    pub static_lease: bool,
    #[serde(default)]
    pub routed_section: String,
    #[serde(default)]
    pub upload_bytes: u64,
    #[serde(default)]
    pub download_bytes: u64,
    #[serde(default)]
    pub proxied_upload: u64,
    #[serde(default)]
    pub proxied_download: u64,
    #[serde(default)]
    pub direct_upload: u64,
    #[serde(default)]
    pub direct_download: u64,
    #[serde(default)]
    pub upload_bps: u64,
    #[serde(default)]
    pub download_bps: u64,
    #[serde(default)]
    pub limit_up_bps: u64,
    #[serde(default)]
    pub limit_down_bps: u64,
    #[serde(default)]
    pub active_sessions: usize,
    #[serde(default)]
    pub offline_rule: bool,
}

pub fn read_boot_id() -> String {
    std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "host-boot-0".to_string())
}

/// Read `/proc/<pid>/stat` field 22 (`starttime` after the last `)`) on Linux.
pub fn read_pid_starttime(pid: u32) -> Option<u64> {
    if pid == 0 {
        return None;
    }
    #[cfg(target_os = "linux")]
    {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let close_paren = stat.rfind(')')?;
        let after_comm = stat.get(close_paren + 1..)?.trim();
        // Field 3 is state (index 0 in `after_comm`), field 22 is starttime (index 19 in `after_comm`).
        after_comm
            .split_whitespace()
            .nth(19)
            .and_then(|v| v.parse::<u64>().ok())
    }
    #[cfg(not(target_os = "linux"))]
    {
        Some(pid as u64)
    }
}

pub fn capture_process_identity(pid: u32) -> Option<ProcessIdentity> {
    let starttime_ticks = read_pid_starttime(pid)?;
    Some(ProcessIdentity {
        pid,
        starttime_ticks,
        boot_id: read_boot_id(),
    })
}

pub fn verify_process_identity(id: &ProcessIdentity) -> bool {
    if id.pid == 0 {
        return false;
    }
    if id.boot_id != read_boot_id() {
        return false;
    }
    match read_pid_starttime(id.pid) {
        Some(actual) => actual == id.starttime_ticks,
        None => false,
    }
}

/// Find a running process by `/proc/<pid>/comm` name on Linux, returning `(pid, uptime_secs)`.
pub fn find_running_process_by_name(comm_name: &str) -> Option<(u32, u64)> {
    #[cfg(target_os = "linux")]
    {
        let host_uptime = std::fs::read_to_string("/proc/uptime")
            .ok()
            .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
            .unwrap_or(0.0) as u64;
        let entries = std::fs::read_dir("/proc").ok()?;
        let self_pid = std::process::id();
        for entry in entries.flatten() {
            let fname = entry.file_name();
            let Some(pid_str) = fname.to_str() else {
                continue;
            };
            let Ok(pid) = pid_str.parse::<u32>() else {
                continue;
            };
            if pid == self_pid {
                continue;
            }
            if let Ok(comm) = std::fs::read_to_string(format!("/proc/{pid}/comm"))
                && comm.trim() == comm_name
            {
                let start_ticks = read_pid_starttime(pid).unwrap_or(0);
                let proc_uptime = host_uptime.saturating_sub(start_ticks / 100);
                return Some((pid, proc_uptime));
            }
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = comm_name;
        None
    }
}

#[cfg(any(target_os = "linux", test))]
fn cmdline_contains_arg(raw: &[u8], required_arg: &str) -> bool {
    raw.split(|&b| b == 0)
        .skip(1)
        .any(|part| std::str::from_utf8(part).is_ok_and(|s| s == required_arg))
}

/// Find a running process by `/proc/<pid>/comm` and an exact argv token (e.g., `"tachyon-core"` + `"run"`),
/// returning `(pid, uptime_secs)` while skipping short-lived CLI subcommands.
pub fn find_running_process_by_name_and_arg(
    comm_name: &str,
    required_arg: &str,
) -> Option<(u32, u64)> {
    #[cfg(target_os = "linux")]
    {
        let host_uptime = std::fs::read_to_string("/proc/uptime")
            .ok()
            .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
            .unwrap_or(0.0) as u64;
        let entries = std::fs::read_dir("/proc").ok()?;
        let self_pid = std::process::id();
        for entry in entries.flatten() {
            let fname = entry.file_name();
            let Some(pid_str) = fname.to_str() else {
                continue;
            };
            let Ok(pid) = pid_str.parse::<u32>() else {
                continue;
            };
            if pid == self_pid {
                continue;
            }
            if let Ok(comm) = std::fs::read_to_string(format!("/proc/{pid}/comm"))
                && comm.trim() == comm_name
                && let Ok(raw) = std::fs::read(format!("/proc/{pid}/cmdline"))
                && cmdline_contains_arg(&raw, required_arg)
            {
                let start_ticks = read_pid_starttime(pid).unwrap_or(0);
                let proc_uptime = host_uptime.saturating_sub(start_ticks / 100);
                return Some((pid, proc_uptime));
            }
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (comm_name, required_arg);
        None
    }
}

pub fn count_running_processes_by_name_and_arg(comm_name: &str, required_arg: &str) -> usize {
    #[cfg(target_os = "linux")]
    {
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return 0;
        };
        let self_pid = std::process::id();
        let mut count = 0usize;
        for entry in entries.flatten() {
            let fname = entry.file_name();
            let Some(pid_str) = fname.to_str() else {
                continue;
            };
            let Ok(pid) = pid_str.parse::<u32>() else {
                continue;
            };
            if pid == self_pid {
                continue;
            }
            if let Ok(comm) = std::fs::read_to_string(format!("/proc/{pid}/comm"))
                && comm.trim() == comm_name
                && let Ok(cmdline) = std::fs::read(format!("/proc/{pid}/cmdline"))
                && cmdline_contains_arg(&cmdline, required_arg)
            {
                count += 1;
            }
        }
        count
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (comm_name, required_arg);
        0
    }
}

#[cfg(feature = "full")]
pub fn count_running_processes_by_name(comm_name: &str) -> usize {
    #[cfg(target_os = "linux")]
    {
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return 0;
        };
        let self_pid = std::process::id();
        let mut count = 0usize;
        for entry in entries.flatten() {
            let fname = entry.file_name();
            let Some(pid_str) = fname.to_str() else {
                continue;
            };
            let Ok(pid) = pid_str.parse::<u32>() else {
                continue;
            };
            if pid == self_pid {
                continue;
            }
            if let Ok(comm) = std::fs::read_to_string(format!("/proc/{pid}/comm"))
                && comm.trim() == comm_name
            {
                count += 1;
            }
        }
        count
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = comm_name;
        0
    }
}

/// Returns `(avail_bytes, total_bytes, free_pct)` for the filesystem hosting `path`.
pub fn stat_fs_free_pct(path: &std::path::Path) -> Option<(u64, u64, u8)> {
    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let c_path = CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
        if rc != 0 {
            return None;
        }
        let frsize = u64::from(stat.f_frsize as u32).max(1);
        let total = (stat.f_blocks as u64).saturating_mul(frsize);
        let avail = (stat.f_bavail as u64).saturating_mul(frsize);
        if total == 0 {
            return None;
        }
        let pct = ((avail.saturating_mul(100)) / total).min(100) as u8;
        Some((avail, total, pct))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

/// Find all live non-zombie PIDs matching `comm_name` via `/proc/{pid}/comm`, `exe`, or `cmdline`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn find_all_running_processes_by_name(comm_name: &str) -> Vec<u32> {
    #[cfg(target_os = "linux")]
    {
        let target = comm_name.trim();
        if target.is_empty() {
            return Vec::new();
        }
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return Vec::new();
        };
        let self_pid = std::process::id();
        let mut pids = Vec::new();
        for entry in entries.flatten() {
            let fname = entry.file_name();
            let Some(pid_str) = fname.to_str() else {
                continue;
            };
            let Ok(pid) = pid_str.parse::<u32>() else {
                continue;
            };
            if pid == self_pid {
                continue;
            }
            if let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat"))
                && let Some(rp) = stat.rfind(") ")
            {
                let state = stat[rp + 2..].chars().next().unwrap_or(' ');
                if matches!(state, 'Z' | 'X' | 'x') {
                    continue;
                }
            }
            let comm_match = std::fs::read_to_string(format!("/proc/{pid}/comm"))
                .is_ok_and(|c| c.trim() == target);
            let exe_match = !comm_match
                && std::fs::read_link(format!("/proc/{pid}/exe"))
                    .ok()
                    .and_then(|p| p.file_name().map(|f| f.to_string_lossy().into_owned()))
                    .is_some_and(|name| {
                        name == target
                            || name == format!("{target} (deleted)")
                            || name.starts_with(&format!("{target}."))
                    });
            let cmd_match = !comm_match
                && !exe_match
                && std::fs::read(format!("/proc/{pid}/cmdline"))
                    .ok()
                    .and_then(|raw| {
                        let first = raw.split(|b| *b == 0).next()?;
                        let s = std::str::from_utf8(first).ok()?.trim();
                        let base = s.rsplit('/').next().unwrap_or(s);
                        Some(base == target)
                    })
                    .unwrap_or(false);
            if comm_match || exe_match || cmd_match {
                pids.push(pid);
            }
        }
        pids.sort_unstable();
        pids.dedup();
        pids
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = comm_name;
        Vec::new()
    }
}

#[cfg(any(target_os = "linux", test))]
fn runtime_storage_path(dir: &Path) -> std::path::PathBuf {
    // On Entware /var/run may point into a different mount under /tmp.
    // Keep the lexical path during early startup if the directory is absent.
    dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf())
}

/// Check whether `dir` is backed by RAM `tmpfs` (never `/opt` USB external storage).
pub fn is_runtime_dir_on_tmpfs(dir: &Path) -> bool {
    #[cfg(target_os = "linux")]
    {
        let dir = runtime_storage_path(dir);
        let s = dir.to_string_lossy();
        if s == "/opt" || s.starts_with("/opt/") {
            return false;
        }
        platform::detect_storage_info(&dir).kind == platform::StorageKind::TmpfsOnly
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = dir;
        true
    }
}

/// Refresh cached Keenetic RCI version info asynchronously without blocking the Tokio runtime.
pub async fn refresh_keenetic_version_cache() -> Option<KeeneticVersionInfo> {
    if !platform::is_keenetic() {
        return None;
    }
    let fetched = platform_keenetic::fetch_rci_version().await;
    let lock = KEENETIC_VERSION_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        *guard = Some((Instant::now(), fetched.clone()));
    }
    fetched
}

fn read_cached_keenetic_version() -> Option<KeeneticVersionInfo> {
    if !platform::is_keenetic() {
        return None;
    }
    let lock = KEENETIC_VERSION_CACHE.get_or_init(|| Mutex::new(None));
    let (cached, needs_refresh) = match lock.lock() {
        Ok(guard) => match guard.as_ref() {
            Some((at, info)) => (
                info.clone(),
                at.elapsed() >= KEENETIC_VERSION_CACHE_TTL && info.is_none(),
            ),
            None => (None, true),
        },
        Err(_) => (None, false),
    };
    if needs_refresh
        && let Ok(handle) = tokio::runtime::Handle::try_current()
        && KEENETIC_VERSION_INFLIGHT
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
    {
        handle.spawn(async {
            let _ = refresh_keenetic_version_cache().await;
            KEENETIC_VERSION_INFLIGHT.store(false, Ordering::Release);
        });
    }
    cached
}

/// Async system info collection that refreshes Keenetic RCI version metadata before reading host telemetry.
#[allow(dead_code)]
pub async fn collect_system_info() -> HostSysInfo {
    if platform::is_keenetic() {
        let needs_fetch = {
            let lock = KEENETIC_VERSION_CACHE.get_or_init(|| Mutex::new(None));
            lock.lock().ok().is_none_or(|g| {
                g.as_ref().is_none_or(|(at, info)| {
                    info.is_none() && at.elapsed() >= KEENETIC_VERSION_CACHE_TTL
                })
            })
        };
        if needs_fetch {
            let _ = refresh_keenetic_version_cache().await;
        }
    }
    collect_host_info()
}

pub fn collect_host_info() -> HostSysInfo {
    let model = read_router_model();
    let hostname = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| model.clone());
    let plat = platform::detect_platform();
    let fw_kind = platform::firewall_kind();
    let storage = platform::detect_storage_info(&platform::paths().data_dir);
    let runtime_tmpfs_ok = is_runtime_dir_on_tmpfs(&crate::store::runtime_state_dir());

    #[allow(unused_mut)]
    let mut info = HostSysInfo {
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        hostname,
        mem_total_bytes: 0,
        mem_used_bytes: 0,
        memory_total_mb: 0,
        memory_used_mb: 0,
        zram_total_bytes: 0,
        zram_used_bytes: 0,
        flash_total_bytes: 0,
        flash_used_bytes: 0,
        cpu_temp_c: 0.0,
        panel_rss_bytes: 0,
        host_uptime_secs: 0,
        load_avg: "0.00 / 0.00 / 0.00".to_string(),
        router_model: model,
        openwrt_release: read_os_release(),
        platform: plat.as_str().to_string(),
        firewall_backend: fw_kind.as_str().to_string(),
        storage_kind: storage.kind.as_str().to_string(),
        storage_fs: storage.fs_type,
        storage_mount: storage.mount_point,
        runtime_tmpfs_ok,
        mem_avail_unknown: false,
    };

    #[cfg(target_os = "linux")]
    {
        if let Ok(meminfo) = std::fs::read_to_string("/proc/meminfo") {
            let (mem_total_bytes, mem_avail_bytes, zram_total_bytes, zram_used_bytes) =
                parse_proc_meminfo_bytes(&meminfo);
            info.mem_total_bytes = mem_total_bytes;
            match mem_avail_bytes {
                Some(avail_bytes) => {
                    info.mem_used_bytes = mem_total_bytes.saturating_sub(avail_bytes);
                    info.mem_avail_unknown = false;
                }
                None => {
                    info.mem_used_bytes = 0;
                    info.mem_avail_unknown = mem_total_bytes > 0;
                }
            }
            info.memory_total_mb = info.mem_total_bytes / 1_048_576;
            info.memory_used_mb = info.mem_used_bytes / 1_048_576;
            info.zram_total_bytes = zram_total_bytes;
            info.zram_used_bytes = zram_used_bytes;
        }
        for tz in [
            "/sys/class/thermal/thermal_zone0/temp",
            "/sys/class/hwmon/hwmon0/temp1_input",
        ] {
            if let Ok(raw_t) = std::fs::read_to_string(tz)
                && let Ok(v) = raw_t.trim().parse::<f32>()
            {
                info.cpu_temp_c = if v > 200.0 { v / 1000.0 } else { v };
                break;
            }
        }
        if let Ok(uptime_str) = std::fs::read_to_string("/proc/uptime")
            && let Some(first) = uptime_str.split_whitespace().next()
            && let Ok(secs) = first.parse::<f64>()
        {
            info.host_uptime_secs = secs as u64;
        }
        if let Ok(loadavg) = std::fs::read_to_string("/proc/loadavg") {
            let parts: Vec<&str> = loadavg.split_whitespace().take(3).collect();
            if parts.len() == 3 {
                info.load_avg = format!("{} / {} / {}", parts[0], parts[1], parts[2]);
            }
        }
        if let Some(rss) = read_proc_status_rss_bytes("/proc/self/status") {
            info.panel_rss_bytes = rss;
        } else if let Ok(statm) = std::fs::read_to_string("/proc/self/statm")
            && let Some(res_pages) = statm.split_whitespace().nth(1)
            && let Ok(pages) = res_pages.parse::<u64>()
        {
            info.panel_rss_bytes = pages * 4096;
        }
        let (flash_total, flash_used) = read_flash_usage_bytes();
        info.flash_total_bytes = flash_total;
        info.flash_used_bytes = flash_used;
    }

    #[cfg(not(target_os = "linux"))]
    {
        info.mem_total_bytes = 512 * 1_048_576;
        info.mem_used_bytes = 64 * 1_048_576;
        info.memory_total_mb = 512;
        info.memory_used_mb = 64;
        info.host_uptime_secs = daemon_uptime_secs();
    }

    info
}

#[cfg(target_os = "linux")]
fn read_flash_usage_bytes() -> (u64, u64) {
    let target = if Path::new("/overlay").exists() {
        c"/overlay"
    } else {
        c"/"
    };
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(target.as_ptr(), &mut stat) };
    if rc != 0 {
        return (0, 0);
    }
    let frsize = if stat.f_frsize > 0 {
        stat.f_frsize as u64
    } else {
        stat.f_bsize as u64
    };
    let total = (stat.f_blocks as u64).saturating_mul(frsize);
    let free = (stat.f_bavail as u64).saturating_mul(frsize);
    (total, total.saturating_sub(free))
}

fn format_keenetic_model(ver: &KeeneticVersionInfo) -> Option<String> {
    let raw = ver.model.trim();
    if raw.is_empty() {
        return None;
    }
    if raw.to_ascii_lowercase().contains("keenetic") {
        Some(raw.to_string())
    } else {
        Some(format!("Keenetic {raw}"))
    }
}

fn format_keenetic_release(ver: &KeeneticVersionInfo) -> Option<String> {
    let rel = if !ver.release.trim().is_empty() {
        ver.release.trim()
    } else {
        ver.ndms.trim()
    };
    if rel.is_empty() {
        return None;
    }
    let lower = rel.to_ascii_lowercase();
    if lower.contains("keenetic") || lower.contains("ndms") {
        Some(rel.to_string())
    } else {
        Some(format!("KeeneticOS {rel}"))
    }
}

fn parse_entware_release(raw: &str) -> Option<String> {
    for prefix in ["DISTRIB_DESCRIPTION=", "PRETTY_NAME="] {
        for line in raw.lines() {
            if let Some(rest) = line.trim().strip_prefix(prefix) {
                let cleaned = rest.trim().trim_matches(|c| c == '\'' || c == '"').trim();
                if !cleaned.is_empty() {
                    return Some(cleaned.to_string());
                }
            }
        }
    }
    for line in raw.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() && !trimmed.starts_with('#') {
            return Some(trimmed.to_string());
        }
    }
    None
}

pub fn read_router_model() -> String {
    if let Some(ver) = read_cached_keenetic_version()
        && let Some(model) = format_keenetic_model(&ver)
    {
        return model;
    }
    for p in ["/tmp/sysinfo/model", "/proc/device-tree/model"] {
        if let Ok(s) = std::fs::read_to_string(p) {
            let trimmed = s.trim_matches(|c: char| c.is_whitespace() || c == '\0');
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    if platform::is_entware() {
        return platform::detect_platform().display_name().to_string();
    }
    "Generic Router / Host".to_string()
}

pub fn read_os_release() -> String {
    if let Some(ver) = read_cached_keenetic_version()
        && let Some(rel) = format_keenetic_release(&ver)
    {
        return rel;
    }
    if let Ok(raw) = std::fs::read_to_string("/etc/openwrt_release") {
        for line in raw.lines() {
            if let Some(rest) = line.strip_prefix("DISTRIB_DESCRIPTION=") {
                let cleaned = rest.trim_matches(|c| c == '\'' || c == '"').trim();
                if !cleaned.is_empty() {
                    return cleaned.to_string();
                }
            }
        }
    }
    if let Ok(raw) = std::fs::read_to_string("/opt/etc/entware_release")
        && let Some(desc) = parse_entware_release(&raw)
    {
        return desc;
    }
    if let Ok(raw) = std::fs::read_to_string("/etc/os-release") {
        for line in raw.lines() {
            if let Some(rest) = line.trim().strip_prefix("PRETTY_NAME=") {
                let cleaned = rest.trim_matches(|c| c == '\'' || c == '"').trim();
                if !cleaned.is_empty() {
                    return cleaned.to_string();
                }
            }
        }
    }
    format!("{} ({})", std::env::consts::OS, std::env::consts::ARCH)
}

/// Merge Keenetic RCI `/rci/show/ip/hotspot` entries into a base LAN device map/list.
pub fn merge_keenetic_hotspot_devices(
    base: Vec<LanDevice>,
    rci_hosts: &[KeeneticHostEntry],
) -> Vec<LanDevice> {
    if rci_hosts.is_empty() {
        return base;
    }
    let default_iface = platform::detect_default_lan_iface();
    let mut by_ip: HashMap<String, LanDevice> =
        base.into_iter().map(|d| (d.ip.clone(), d)).collect();
    for h in rci_hosts {
        let ip = h.ip.trim();
        if ip.is_empty() {
            continue;
        }
        let mac = h.mac.trim().to_ascii_uppercase();
        let vendor = if mac.is_empty() {
            String::new()
        } else {
            lookup_mac_vendor(&mac)
        };
        let iface = if h.interface.trim().is_empty() {
            default_iface.clone()
        } else {
            h.interface.trim().to_string()
        };
        let name = h.name.trim().to_string();
        by_ip
            .entry(ip.to_string())
            .and_modify(|d| {
                if d.mac.is_empty() && !mac.is_empty() {
                    d.mac = mac.clone();
                }
                if d.vendor.is_empty() && !vendor.is_empty() {
                    d.vendor = vendor.clone();
                }
                if d.hostname.is_empty() && !name.is_empty() {
                    d.hostname = name.clone();
                }
                if d.interface.is_empty() && !iface.is_empty() {
                    d.interface = iface.clone();
                }
                if h.active {
                    d.reachable = true;
                }
            })
            .or_insert_with(|| LanDevice {
                ip: ip.to_string(),
                mac,
                hostname: name,
                vendor,
                interface: iface,
                reachable: h.active,
                lease_expires: 0,
                ..Default::default()
            });
    }
    let mut list: Vec<LanDevice> = by_ip.into_values().collect();
    list.sort_by(|a, b| a.ip.cmp(&b.ip));
    list
}

fn read_cached_keenetic_hotspot_devices() -> Vec<KeeneticHostEntry> {
    if !platform::is_keenetic() {
        return Vec::new();
    }
    let lock = KEENETIC_HOTSPOT_CACHE.get_or_init(|| Mutex::new((None, Vec::new())));
    let (cached, needs_refresh) = match lock.lock() {
        Ok(guard) => match guard.0 {
            Some(at) => (guard.1.clone(), at.elapsed() >= KEENETIC_HOTSPOT_CACHE_TTL),
            None => (Vec::new(), true),
        },
        Err(_) => (Vec::new(), false),
    };
    if needs_refresh
        && let Ok(handle) = tokio::runtime::Handle::try_current()
        && KEENETIC_HOTSPOT_INFLIGHT
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
    {
        handle.spawn(async {
            let hosts = platform_keenetic::fetch_rci_hotspot_devices().await;
            let lock = KEENETIC_HOTSPOT_CACHE.get_or_init(|| Mutex::new((None, Vec::new())));
            if let Ok(mut guard) = lock.lock() {
                guard.0 = Some(Instant::now());
                guard.1 = hosts;
            }
            KEENETIC_HOTSPOT_INFLIGHT.store(false, Ordering::Release);
        });
    }
    cached
}

/// Async LAN device discovery: on Keenetic fetches `/rci/show/ip/hotspot` and merges with
/// `/tmp/dhcp.leases` and `/proc/net/arp`; on other platforms uses local leases/ARP.
pub async fn discover_lan_devices_async() -> Vec<LanDevice> {
    let base = discover_lan_devices_local();
    if platform::is_keenetic() {
        // Also populate RCI version cache opportunistically if still empty.
        let version_empty = KEENETIC_VERSION_CACHE
            .get_or_init(|| Mutex::new(None))
            .lock()
            .ok()
            .is_none_or(|g| g.is_none());
        if version_empty {
            let _ = refresh_keenetic_version_cache().await;
        }
        let hosts = platform_keenetic::fetch_rci_hotspot_devices().await;
        let lock = KEENETIC_HOTSPOT_CACHE.get_or_init(|| Mutex::new((None, Vec::new())));
        if let Ok(mut guard) = lock.lock() {
            guard.0 = Some(Instant::now());
            guard.1 = hosts.clone();
        }
        return merge_keenetic_hotspot_devices(base, &hosts);
    }
    base
}

fn discover_lan_devices_local() -> Vec<LanDevice> {
    let mut by_ip: HashMap<String, LanDevice> = HashMap::new();
    let default_iface = platform::detect_default_lan_iface();

    if Path::new("/tmp/dhcp.leases").exists()
        && let Ok(leases) = std::fs::read_to_string("/tmp/dhcp.leases")
    {
        for line in leases.lines() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 4 {
                let expires = parts[0].parse::<i64>().unwrap_or(0);
                let mac = parts[1].to_ascii_uppercase();
                let ip = parts[2].to_string();
                let host = if parts[3] == "*" {
                    String::new()
                } else {
                    parts[3].to_string()
                };
                let vendor = lookup_mac_vendor(&mac);
                by_ip.insert(
                    ip.clone(),
                    LanDevice {
                        ip,
                        mac,
                        hostname: host,
                        vendor,
                        interface: default_iface.clone(),
                        reachable: true,
                        lease_expires: expires,
                        ..Default::default()
                    },
                );
            }
        }
    }

    if Path::new("/proc/net/arp").exists()
        && let Ok(arp) = std::fs::read_to_string("/proc/net/arp")
    {
        for line in arp.lines().skip(1) {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 6 {
                let ip = parts[0].to_string();
                let flags = parts[2];
                let mac = parts[3].to_ascii_uppercase();
                let dev = parts[5].to_string();
                if mac == "00:00:00:00:00:00" {
                    continue;
                }
                let reachable = flags != "0x0";
                let vendor = lookup_mac_vendor(&mac);
                by_ip
                    .entry(ip.clone())
                    .and_modify(|d| {
                        if d.mac.is_empty() {
                            d.mac = mac.clone();
                        }
                        if d.vendor.is_empty() {
                            d.vendor = vendor.clone();
                        }
                        d.interface = dev.clone();
                        d.reachable = reachable;
                    })
                    .or_insert(LanDevice {
                        ip,
                        mac,
                        hostname: String::new(),
                        vendor,
                        interface: dev,
                        reachable,
                        lease_expires: 0,
                        ..Default::default()
                    });
            }
        }
    }

    let dhcp_cfg = std::fs::read_to_string("/etc/config/dhcp").ok();
    let etc_hosts = std::fs::read_to_string("/etc/hosts").ok();
    enrich_lan_devices_from_hosts(
        &mut by_ip,
        dhcp_cfg.as_deref(),
        etc_hosts.as_deref(),
        &default_iface,
    );

    let mut list: Vec<LanDevice> = by_ip.into_values().collect();
    list.sort_by(|a, b| a.ip.cmp(&b.ip));
    list
}

fn normalize_mac_upper(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if !crate::store::is_mac_address(trimmed) {
        return None;
    }
    Some(trimmed.replace('-', ":").to_ascii_uppercase())
}

fn collect_store_configured_macs(store: &crate::store::RouterStoreData) -> Vec<String> {
    let mut macs = Vec::new();
    let mut push_raw = |raw: &str| {
        if let Some(m) = normalize_mac_upper(raw)
            && !macs.iter().any(|existing| existing == &m)
        {
            macs.push(m);
        }
    };

    for meta in store.device_registry.values() {
        push_raw(&meta.mac);
    }
    for sec in &store.sections {
        for raw in &sec.source_macs {
            push_raw(raw);
        }
        for raw in &sec.resolved_policy_macs {
            push_raw(raw);
        }
    }
    for cond in &store.conditions {
        for raw in &cond.source_macs {
            push_raw(raw);
        }
        for raw in &cond.resolved_policy_macs {
            push_raw(raw);
        }
    }
    #[cfg(feature = "parental")]
    {
        for raw in &store.guest_mode.guest_devices {
            push_raw(raw);
        }
        for raw in &store.guest_mode.trusted_devices {
            push_raw(raw);
        }
        for profile in &store.profiles {
            for raw in &profile.device_ips {
                push_raw(raw);
            }
        }
    }
    macs
}

/// Enrich discovered LAN devices with saved registry metadata and append offline
/// devices that still have MAC-based policies or registry entries.
pub fn merge_configured_offline_devices(
    devices: &mut Vec<LanDevice>,
    store: &crate::store::RouterStoreData,
) {
    let mut registry_by_mac: HashMap<String, (&str, &crate::store::DeviceMeta)> = HashMap::new();
    for (key_ip, meta) in &store.device_registry {
        if let Some(mac) = normalize_mac_upper(&meta.mac) {
            registry_by_mac
                .entry(mac)
                .or_insert((key_ip.as_str(), meta));
        }
    }

    let find_routed_section = |ip: &str, mac_upper: Option<&str>| -> String {
        for sec in &store.sections {
            if !ip.is_empty() && sec.fully_routed_ips.iter().any(|x| x.trim() == ip) {
                return sec.id.clone();
            }
            if let Some(m) = mac_upper
                && sec
                    .source_macs
                    .iter()
                    .chain(sec.resolved_policy_macs.iter())
                    .filter_map(|raw| normalize_mac_upper(raw))
                    .any(|sm| sm == m)
            {
                return sec.id.clone();
            }
        }
        String::new()
    };

    let mut present_macs: std::collections::HashSet<String> = std::collections::HashSet::new();
    for dev in devices.iter_mut() {
        let mac_upper = normalize_mac_upper(&dev.mac);
        if let Some(ref m) = mac_upper {
            dev.mac = m.clone();
            present_macs.insert(m.clone());
        }
        let meta_opt = store.device_registry.get(&dev.ip).or_else(|| {
            mac_upper
                .as_deref()
                .and_then(|m| registry_by_mac.get(m).map(|(_, meta)| *meta))
        });
        if let Some(meta) = meta_opt {
            if !meta.custom_name.is_empty() {
                dev.custom_name = meta.custom_name.clone();
            }
            if !meta.note.is_empty() {
                dev.note = meta.note.clone();
            }
            dev.static_lease = meta.static_lease;
            if dev.limit_up_bps == 0 {
                dev.limit_up_bps = meta.limit_up_bps;
            }
            if dev.limit_down_bps == 0 {
                dev.limit_down_bps = meta.limit_down_bps;
            }
        }
        if dev.routed_section.is_empty() {
            dev.routed_section = find_routed_section(&dev.ip, mac_upper.as_deref());
        }
    }

    for mac in collect_store_configured_macs(store) {
        if present_macs.contains(&mac) {
            continue;
        }
        let reg_entry = registry_by_mac.get(&mac).copied();
        let reg_ip = reg_entry
            .and_then(|(key_ip, meta)| {
                let candidate = if meta.ip.trim().is_empty() {
                    key_ip.trim()
                } else {
                    meta.ip.trim()
                };
                candidate
                    .parse::<std::net::IpAddr>()
                    .ok()
                    .map(|ip| ip.to_string())
            })
            .unwrap_or_default();
        let meta_opt = reg_entry.map(|(_, m)| m);
        let custom_name = meta_opt
            .map(|m| m.custom_name.trim().to_string())
            .unwrap_or_default();
        let note = meta_opt
            .map(|m| m.note.trim().to_string())
            .unwrap_or_default();
        let routed_section = find_routed_section(&reg_ip, Some(&mac));

        devices.push(LanDevice {
            ip: reg_ip,
            mac: mac.clone(),
            hostname: custom_name.clone(),
            custom_name,
            note,
            vendor: lookup_mac_vendor(&mac),
            interface: String::new(),
            reachable: false,
            lease_expires: 0,
            static_lease: meta_opt.is_some_and(|m| m.static_lease),
            routed_section,
            limit_up_bps: meta_opt.map_or(0, |m| m.limit_up_bps),
            limit_down_bps: meta_opt.map_or(0, |m| m.limit_down_bps),
            offline_rule: true,
            ..Default::default()
        });
        present_macs.insert(mac);
    }

    devices.sort_by(|a, b| {
        a.offline_rule
            .cmp(&b.offline_rule)
            .then_with(|| a.ip.cmp(&b.ip))
            .then_with(|| a.mac.cmp(&b.mac))
    });
}

fn parse_uci_option_value(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix('\'')
        && let Some(end) = rest.find('\'')
    {
        return rest[..end].trim().to_string();
    }
    if let Some(rest) = trimmed.strip_prefix('"')
        && let Some(end) = rest.find('"')
    {
        return rest[..end].trim().to_string();
    }
    trimmed
        .split('#')
        .next()
        .unwrap_or("")
        .trim()
        .trim_matches(['\'', '"'])
        .to_string()
}

/// Parse static DHCP host entries (`config host`) from OpenWrt `/etc/config/dhcp`.
/// Returns `(ip, macs_upper, name)` tuples.
pub(crate) fn parse_static_dhcp_hosts(raw: &str) -> Vec<(String, Vec<String>, String)> {
    let mut out = Vec::new();
    let mut in_host = false;
    let mut ip = String::new();
    let mut macs: Vec<String> = Vec::new();
    let mut name = String::new();

    let flush = |out: &mut Vec<(String, Vec<String>, String)>,
                 ip: &mut String,
                 macs: &mut Vec<String>,
                 name: &mut String| {
        if !name.is_empty() && name != "*" && (!ip.is_empty() || !macs.is_empty()) {
            out.push((
                std::mem::take(ip),
                std::mem::take(macs),
                std::mem::take(name),
            ));
        } else {
            ip.clear();
            macs.clear();
            name.clear();
        }
    };

    for raw_line in raw.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("config ") {
            if in_host {
                flush(&mut out, &mut ip, &mut macs, &mut name);
            }
            let section_type = rest.split_whitespace().next().unwrap_or("");
            in_host = section_type == "host";
            continue;
        }
        if !in_host {
            continue;
        }
        let Some(rest) = line
            .strip_prefix("option ")
            .or_else(|| line.strip_prefix("list "))
        else {
            continue;
        };
        let mut parts = rest.splitn(2, char::is_whitespace);
        let key = parts.next().unwrap_or("").trim();
        let val = parse_uci_option_value(parts.next().unwrap_or(""));
        if val.is_empty() {
            continue;
        }
        match key {
            "ip" => ip = val,
            "name" | "hostname" => {
                if name.is_empty() {
                    name = val;
                }
            }
            "mac" => {
                for tok in val.split([',', ' ', '\t']) {
                    let clean = tok.trim().to_ascii_uppercase();
                    if !clean.is_empty() && !macs.contains(&clean) {
                        macs.push(clean);
                    }
                }
            }
            _ => {}
        }
    }
    if in_host {
        flush(&mut out, &mut ip, &mut macs, &mut name);
    }
    out
}

/// Parse `<ip> <hostname>` entries from `/etc/hosts`, skipping loopback addresses/names.
pub(crate) fn parse_etc_hosts(raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for raw_line in raw.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(ip) = parts.next() else {
            continue;
        };
        let Some(host) = parts.next() else {
            continue;
        };
        if ip == "127.0.0.1"
            || ip == "::1"
            || ip.starts_with("127.")
            || host.eq_ignore_ascii_case("localhost")
            || host.eq_ignore_ascii_case("localhost.localdomain")
        {
            continue;
        }
        out.push((ip.to_string(), host.to_string()));
    }
    out
}

pub(crate) fn enrich_lan_devices_from_hosts(
    by_ip: &mut HashMap<String, LanDevice>,
    dhcp_cfg: Option<&str>,
    etc_hosts: Option<&str>,
    default_iface: &str,
) {
    if let Some(raw_dhcp) = dhcp_cfg {
        for (static_ip, static_macs, name) in parse_static_dhcp_hosts(raw_dhcp) {
            let mut matched = false;
            if !static_ip.is_empty()
                && let Some(dev) = by_ip.get_mut(&static_ip)
            {
                if dev.hostname.is_empty() {
                    dev.hostname = name.clone();
                }
                if dev.mac.is_empty()
                    && let Some(first_mac) = static_macs.first()
                {
                    dev.mac = first_mac.clone();
                    if dev.vendor.is_empty() {
                        dev.vendor = lookup_mac_vendor(&dev.mac);
                    }
                }
                matched = true;
            }
            if !static_macs.is_empty() {
                for dev in by_ip.values_mut() {
                    if !dev.mac.is_empty()
                        && static_macs.iter().any(|m| m.eq_ignore_ascii_case(&dev.mac))
                    {
                        if dev.hostname.is_empty() {
                            dev.hostname = name.clone();
                        }
                        matched = true;
                    }
                }
            }
            if !matched && !static_ip.is_empty() {
                let mac = static_macs.first().cloned().unwrap_or_default();
                let vendor = if mac.is_empty() {
                    String::new()
                } else {
                    lookup_mac_vendor(&mac)
                };
                by_ip.insert(
                    static_ip.clone(),
                    LanDevice {
                        ip: static_ip,
                        mac,
                        hostname: name,
                        vendor,
                        interface: default_iface.to_string(),
                        reachable: false,
                        lease_expires: 0,
                        ..Default::default()
                    },
                );
            }
        }
    }

    if let Some(raw_hosts) = etc_hosts {
        for (host_ip, host_name) in parse_etc_hosts(raw_hosts) {
            if let Some(dev) = by_ip.get_mut(&host_ip)
                && dev.hostname.is_empty()
            {
                dev.hostname = host_name;
            }
        }
    }
}

/// Discover LAN devices from `/tmp/dhcp.leases`, `/proc/net/arp`, and cached Keenetic RCI hotspot entries.
pub fn discover_lan_devices() -> Vec<LanDevice> {
    let base = discover_lan_devices_local();
    if platform::is_keenetic() {
        let cached = read_cached_keenetic_hotspot_devices();
        return merge_keenetic_hotspot_devices(base, &cached);
    }
    base
}

/// Fast offline OUI vendor lookup for common LAN devices.
pub fn lookup_mac_vendor(mac: &str) -> String {
    let up = mac.trim().to_ascii_uppercase();
    if up.len() < 8 || !up.is_ascii() {
        return String::new();
    }
    let prefix = &up[..8];
    // Locally administered / randomized MAC check (second hex digit is 2, 6, A, E)
    if let Some(second) = up.chars().nth(1)
        && matches!(second, '2' | '6' | 'A' | 'E')
    {
        return "Private MAC".to_string();
    }
    match prefix {
        "00:1A:11" | "3C:5A:B4" | "F4:F5:D8" | "54:60:09" => "Google",
        "00:17:F2" | "28:CF:E9" | "3C:06:30" | "A4:83:E7" | "F0:18:98" | "BC:D0:74" => "Apple",
        "00:16:32" | "24:4B:03" | "50:01:BB" | "78:47:1D" | "BC:14:85" => "Samsung",
        "28:6C:07" | "64:09:80" | "78:11:DC" | "F8:A4:5F" | "AC:F7:F3" => "Xiaomi",
        "00:E0:4C" | "52:54:00" | "70:85:C2" | "18:C0:4D" => "Realtek / PC",
        "00:1B:21" | "3C:97:0E" | "8C:8D:28" | "A4:34:D9" | "F8:63:3F" => "Intel",
        "14:CC:20" | "50:C7:BF" | "C0:25:E9" | "E8:DE:27" | "B0:BE:76" => "TP-Link",
        "50:FF:20" | "E4:18:6B" => "Keenetic",
        "4C:5E:0C" | "64:D1:54" | "B8:69:F4" | "DC:2C:6E" => "MikroTik",
        "04:D9:F5" | "10:7B:44" | "2C:56:DC" | "F0:2F:74" => "ASUS",
        "00:13:A9" | "00:1D:0D" | "70:9E:29" | "F8:46:1C" => "Sony PlayStation",
        "00:50:F2" | "28:18:78" | "7C:ED:8D" | "98:5F:D3" => "Microsoft / Xbox",
        "B8:27:EB" | "DC:A6:32" | "E4:5F:01" | "2C:CF:67" => "Raspberry Pi",
        "00:18:82" | "28:31:52" | "48:46:FB" | "88:28:B3" => "Huawei",
        _ => "LAN Client",
    }
    .to_string()
}

/// Read the Resident Set Size (RSS / Working Set) in bytes for a given process PID.
pub fn process_rss_bytes(pid: u32) -> u64 {
    if pid == 0 {
        return 0;
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(rss) = read_proc_status_rss_bytes(&format!("/proc/{pid}/status")) {
            return rss;
        }
        if let Ok(statm) = std::fs::read_to_string(format!("/proc/{pid}/statm"))
            && let Some(res_pages) = statm.split_whitespace().nth(1)
            && let Ok(pages) = res_pages.parse::<u64>()
        {
            return pages * 4096;
        }
        0
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        0
    }
}

#[cfg(target_os = "linux")]
fn read_proc_status_rss_bytes(status_path: &str) -> Option<u64> {
    let raw = std::fs::read_to_string(status_path).ok()?;
    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            let kb = parse_kb(rest);
            return Some(kb * 1024);
        }
    }
    None
}

#[cfg(target_os = "linux")]
#[derive(Default)]
struct LiteBusySampleState {
    prev_total: u64,
    prev_idle: u64,
    cache_at: Option<Instant>,
    cache_val: bool,
}

#[allow(dead_code)]
fn count_proc_stat_cpus_and_totals(stat_raw: &str) -> (usize, Option<(u64, u64)>) {
    let mut ncpu = 0usize;
    let mut agg: Option<(u64, u64)> = None;
    for (idx, line) in stat_raw.lines().enumerate() {
        let trimmed = line.trim();
        if idx == 0 && trimmed.starts_with("cpu ") {
            let vals: Vec<u64> = trimmed
                .split_whitespace()
                .skip(1)
                .filter_map(|v| v.parse::<u64>().ok())
                .collect();
            if vals.len() >= 4 {
                let idle = vals[3].saturating_add(vals.get(4).copied().unwrap_or(0));
                let total: u64 = vals.iter().copied().sum();
                agg = Some((total, idle));
            }
        } else if let Some(rest) = trimmed.strip_prefix("cpu") {
            let digits_end = rest
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len());
            if digits_end > 0 {
                ncpu += 1;
            }
        }
    }
    (ncpu.max(1), agg)
}

#[allow(dead_code)]
fn evaluate_smp_load_busy(loadavg_raw: &str, ncpu: usize) -> bool {
    let Some(first) = loadavg_raw.split_whitespace().next() else {
        return false;
    };
    let Ok(load1) = first.parse::<f64>() else {
        return false;
    };
    load1 >= 0.85 * (ncpu.max(1) as f64)
}

/// SMP-aware data-plane saturation detector (`Lite` mode) with a 5-second cache.
/// Never sleeps on the caller thread: evaluates `/proc/stat` delta (>= 75% CPU) or
/// `/proc/loadavg` 1m load (`>= 0.85 * ncpu`).
pub fn is_lite_data_plane_busy(lite_mode: bool) -> bool {
    if !lite_mode {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        static BUSY_STATE: OnceLock<Mutex<LiteBusySampleState>> = OnceLock::new();
        let lock = BUSY_STATE.get_or_init(|| Mutex::new(LiteBusySampleState::default()));
        let Ok(mut guard) = lock.lock() else {
            return false;
        };
        if let Some(at) = guard.cache_at
            && at.elapsed().as_secs() < 5
        {
            return guard.cache_val;
        }

        let mut busy = false;
        let mut ncpu = 1usize;
        if let Ok(stat_raw) = std::fs::read_to_string("/proc/stat") {
            let (cpus, agg) = count_proc_stat_cpus_and_totals(&stat_raw);
            ncpu = cpus;
            if let Some((total, idle)) = agg {
                let prev_total = guard.prev_total;
                let prev_idle = guard.prev_idle;
                let d_total = total.saturating_sub(prev_total);
                if prev_total == 0 || d_total >= 25 {
                    guard.prev_total = total;
                    guard.prev_idle = idle;
                }
                if prev_total > 0 && d_total >= 25 {
                    let d_idle = idle.saturating_sub(prev_idle);
                    let busy_pct = ((d_total.saturating_sub(d_idle)) * 100) / d_total;
                    if busy_pct >= 75 {
                        busy = true;
                    }
                }
            }
        }
        if !busy && let Ok(load_raw) = std::fs::read_to_string("/proc/loadavg") {
            busy = evaluate_smp_load_busy(&load_raw, ncpu);
        }
        guard.cache_at = Some(Instant::now());
        guard.cache_val = busy;
        busy
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Sample real system-wide CPU busy percentage (`0..=100`) from `/proc/stat` jiffies delta.
pub fn sample_cpu_load_percent() -> u8 {
    #[cfg(target_os = "linux")]
    {
        static PREV_CPU: OnceLock<Mutex<(u64, u64, u8)>> = OnceLock::new();
        let lock = PREV_CPU.get_or_init(|| Mutex::new((0, 0, 1)));
        let Ok(stat) = std::fs::read_to_string("/proc/stat") else {
            return 0;
        };
        let Some(cpu_line) = stat.lines().find(|l| l.starts_with("cpu ")) else {
            return 0;
        };
        let vals: Vec<u64> = cpu_line
            .split_whitespace()
            .skip(1)
            .filter_map(|v| v.parse::<u64>().ok())
            .collect();
        if vals.len() < 4 {
            return 0;
        }
        let idle = vals[3].saturating_add(vals.get(4).copied().unwrap_or(0));
        let total: u64 = vals.iter().copied().sum();
        let Ok(mut guard) = lock.lock() else {
            return 0;
        };
        let (prev_idle, prev_total, prev_pct) = *guard;
        if prev_total == 0 {
            *guard = (idle, total, prev_pct);
            return prev_pct;
        }
        let d_total = total.saturating_sub(prev_total);
        if d_total < 20 {
            return prev_pct;
        }
        let d_idle = idle.saturating_sub(prev_idle);
        let busy = d_total.saturating_sub(d_idle);
        let pct = ((busy * 100 + (d_total / 2)) / d_total).min(100) as u8;
        *guard = (idle, total, pct);
        pct
    }
    #[cfg(not(target_os = "linux"))]
    {
        0
    }
}

/// Collect real `dnsmasq` worker PID, RSS, uptime, and configured cache size on OpenWrt.
pub fn collect_dnsmasq_status() -> DnsmasqStatus {
    let mut cache_size = 1000u32;
    for dir in ["/var/etc", "/tmp/dnsmasq.d"] {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
                if (fname.starts_with("dnsmasq.conf") || fname.ends_with(".conf"))
                    && let Ok(raw) = std::fs::read_to_string(&path)
                {
                    for line in raw.lines() {
                        let t = line.trim();
                        if let Some(val) = t.strip_prefix("cache-size=")
                            && let Ok(parsed) = val.trim().parse::<u32>()
                        {
                            cache_size = parsed;
                        }
                    }
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        let host_uptime = std::fs::read_to_string("/proc/uptime")
            .ok()
            .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
            .unwrap_or(0.0) as u64;
        let mut best_pid = 0u32;
        let mut best_rss = 0u64;
        let mut best_uptime = 0u64;

        if let Ok(entries) = std::fs::read_dir("/proc") {
            for entry in entries.flatten() {
                let Some(pid_str) = entry.file_name().to_str().map(String::from) else {
                    continue;
                };
                let Ok(pid) = pid_str.parse::<u32>() else {
                    continue;
                };
                let Ok(comm) = std::fs::read_to_string(format!("/proc/{pid}/comm")) else {
                    continue;
                };
                if comm.trim() != "dnsmasq" {
                    continue;
                }
                // Skip ujail wrapper if its cmdline starts with `/sbin/ujail`
                if let Ok(cmdline) = std::fs::read(format!("/proc/{pid}/cmdline"))
                    && let Some(arg0) = cmdline.split(|b| *b == 0).next()
                {
                    let arg0_s = String::from_utf8_lossy(arg0);
                    if arg0_s.contains("ujail") {
                        continue;
                    }
                }
                let rss = process_rss_bytes(pid);
                let start_ticks = read_pid_starttime(pid).unwrap_or(0);
                let up = host_uptime.saturating_sub(start_ticks / 100).max(1);
                if best_pid == 0 || rss > best_rss {
                    best_pid = pid;
                    best_rss = rss;
                    best_uptime = up;
                }
            }
        }

        if best_pid > 0 {
            return DnsmasqStatus {
                running: true,
                pid: best_pid,
                memory_rss_mb: ((best_rss + 512 * 1024) / (1024 * 1024)).max(1),
                uptime_secs: best_uptime,
                cache_size,
                local_cache_enabled: cache_size > 0,
            };
        }
    }

    DnsmasqStatus {
        running: false,
        pid: 0,
        memory_rss_mb: 0,
        uptime_secs: 0,
        cache_size,
        local_cache_enabled: cache_size > 0,
    }
}

/// Count open file descriptors for `pid` (or current process when `None`).
pub fn count_open_fds(pid: Option<u32>) -> usize {
    #[cfg(target_os = "linux")]
    {
        let fd_dir = match pid {
            Some(0) => return 0,
            Some(p) => format!("/proc/{p}/fd"),
            None => "/proc/self/fd".to_string(),
        };
        std::fs::read_dir(fd_dir).map(|it| it.count()).unwrap_or(0)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        16
    }
}

fn parse_lan_ip_from_network_cfg(net_cfg: &str) -> Option<String> {
    let mut in_lan = false;
    for line in net_cfg.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("config interface") {
            let name = rest.trim().trim_matches(|c| c == '\'' || c == '"');
            in_lan = name == "lan";
        } else if in_lan
            && let Some(rest) = t
                .strip_prefix("option ipaddr")
                .or_else(|| t.strip_prefix("list ipaddr"))
        {
            let raw = rest.trim().trim_matches(|c| c == '\'' || c == '"');
            for tok in raw.split_whitespace() {
                let ip_only = tok.split('/').next().unwrap_or("").trim();
                if let Ok(std::net::IpAddr::V4(v4)) = ip_only.parse::<std::net::IpAddr>() {
                    return Some(v4.to_string());
                }
            }
        }
    }
    None
}

/// Detect router LAN IPv4 and primary outbound WAN IPv4 without process forks.
pub fn detect_router_ips() -> (String, String) {
    let wan_ip = UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect("1.1.1.1:80")?;
            s.local_addr()
        })
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "192.168.1.1".to_string());

    let mut lan_ip = std::fs::read_to_string("/etc/config/network")
        .ok()
        .and_then(|cfg| parse_lan_ip_from_network_cfg(&cfg))
        .unwrap_or_default();
    if lan_ip.is_empty() {
        lan_ip = wan_ip.clone();
    }
    (lan_ip, wan_ip)
}

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
fn parse_kb(s: &str) -> u64 {
    s.split_whitespace()
        .next()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0)
}

/// Parse Linux `/proc/meminfo` into `(mem_total_bytes, mem_avail_bytes, swap_total_bytes, swap_used_bytes)`.
/// Falls back to a conservative kernel-compatible estimate (`MemFree + reclaimable`) on Linux < 3.14
/// that lack `MemAvailable:`, returning `None` for available RAM if neither field is present.
#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
pub(crate) fn parse_proc_meminfo_bytes(raw: &str) -> (u64, Option<u64>, u64, u64) {
    let mut total_kb = 0u64;
    let mut has_mem_available = false;
    let mut avail_kb = 0u64;
    let mut has_mem_free = false;
    let mut free_kb = 0u64;
    let mut buffers_kb = 0u64;
    let mut cached_kb = 0u64;
    let mut has_file_lru = false;
    let mut active_file_kb = 0u64;
    let mut inactive_file_kb = 0u64;
    let mut sreclaimable_kb = 0u64;
    let mut shmem_kb = 0u64;
    let mut swap_total_kb = 0u64;
    let mut swap_free_kb = 0u64;

    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total_kb = parse_kb(rest);
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            has_mem_available = true;
            avail_kb = parse_kb(rest);
        } else if let Some(rest) = line.strip_prefix("MemFree:") {
            has_mem_free = true;
            free_kb = parse_kb(rest);
        } else if let Some(rest) = line.strip_prefix("Buffers:") {
            buffers_kb = parse_kb(rest);
        } else if let Some(rest) = line.strip_prefix("Cached:") {
            cached_kb = parse_kb(rest);
        } else if let Some(rest) = line.strip_prefix("Active(file):") {
            has_file_lru = true;
            active_file_kb = parse_kb(rest);
        } else if let Some(rest) = line.strip_prefix("Inactive(file):") {
            has_file_lru = true;
            inactive_file_kb = parse_kb(rest);
        } else if let Some(rest) = line.strip_prefix("SReclaimable:") {
            sreclaimable_kb = parse_kb(rest);
        } else if let Some(rest) = line.strip_prefix("Shmem:") {
            shmem_kb = parse_kb(rest);
        } else if let Some(rest) = line.strip_prefix("SwapTotal:") {
            swap_total_kb = parse_kb(rest);
        } else if let Some(rest) = line.strip_prefix("SwapFree:") {
            swap_free_kb = parse_kb(rest);
        }
    }

    let est_avail_bytes = if has_mem_available {
        Some(avail_kb.min(total_kb) * 1024)
    } else if has_mem_free {
        let reclaim_file_kb = if has_file_lru {
            active_file_kb.saturating_add(inactive_file_kb) / 2
        } else {
            cached_kb.saturating_sub(shmem_kb) / 2
        };
        let est_kb = free_kb
            .saturating_add(reclaim_file_kb)
            .saturating_add(sreclaimable_kb / 2)
            .saturating_add(buffers_kb / 2)
            .min(total_kb);
        Some(est_kb * 1024)
    } else {
        None
    };

    (
        total_kb * 1024,
        est_avail_bytes,
        swap_total_kb * 1024,
        swap_total_kb.saturating_sub(swap_free_kb) * 1024,
    )
}

/// Read `(mem_total_bytes, mem_avail_bytes)` from `/proc/meminfo`, supporting kernels < 3.14
/// that do not expose `MemAvailable:`.
pub(crate) fn read_system_memory_total_and_available_bytes() -> (u64, Option<u64>) {
    #[cfg(target_os = "linux")]
    {
        if let Ok(raw) = std::fs::read_to_string("/proc/meminfo") {
            let (total, avail, _, _) = parse_proc_meminfo_bytes(&raw);
            return (total, avail);
        }
    }
    (0, None)
}

/// Detect active non-loopback, non-tunnel LAN and WAN global IPv6 addresses plus
/// candidate routed IPv6 prefixes (`/64` derived from global WAN/LAN addresses).
pub fn detect_router_ipv6_ips() -> (String, String, Vec<String>) {
    let cache = crate::store::probe_wan6_runtime_state();
    let lan_v6 = cache.lan_ipv6.first().cloned().unwrap_or_default();
    let wan_v6 = cache.wan_ipv6.first().cloned().unwrap_or_default();
    (lan_v6, wan_v6, cache.wan6_prefixes)
}

/// Read the system hostname with fallback to detected `HostSysInfo`.
pub fn read_router_hostname() -> String {
    if let Ok(raw) = std::fs::read_to_string("/proc/sys/kernel/hostname") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    collect_host_info().hostname
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_runtime_storage_path_existing_and_missing() {
        let dir = std::env::current_dir().unwrap();
        let nested = dir.join("src").join("..");
        assert_eq!(runtime_storage_path(&nested), dir.canonicalize().unwrap());
        let missing = dir.join("missing-runtime-fixture").join("tachyon");
        assert_eq!(runtime_storage_path(&missing), missing);
    }

    #[cfg(unix)]
    #[test]
    fn test_runtime_storage_path_follows_run_symlink() {
        let root = std::env::temp_dir().join(format!("tachyon-run-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let tmp = root.join("tmp");
        std::fs::create_dir_all(tmp.join("run/tachyon")).unwrap();
        std::os::unix::fs::symlink(tmp.join("run"), root.join("run")).unwrap();
        let mounts = format!(
            "root / ext4 rw 0 0\ntmpfs {} tmpfs rw 0 0\n",
            tmp.canonicalize().unwrap().display()
        );
        let resolved = runtime_storage_path(&root.join("run/tachyon"));
        let storage = platform::detect_storage_info_from_mounts(&resolved, &mounts);
        std::fs::remove_dir_all(root).unwrap();
        assert_eq!(storage.kind, platform::StorageKind::TmpfsOnly);
    }

    #[test]
    fn test_evaluate_smp_load_busy_single_and_quad_core() {
        assert!(!evaluate_smp_load_busy("0.80 0.50 0.30 1/120 123", 1));
        assert!(evaluate_smp_load_busy("0.85 0.50 0.30 1/120 123", 1));
        assert!(!evaluate_smp_load_busy("2.50 1.20 0.90 2/240 456", 4));
        assert!(evaluate_smp_load_busy("3.40 2.00 1.00 4/240 456", 4));

        let stat_sample = "\
cpu  100 0 100 800 0 0 0 0 0 0
cpu0 50 0 50 400 0 0 0 0 0 0
cpu1 50 0 50 400 0 0 0 0 0 0
";
        let (cpus, agg) = count_proc_stat_cpus_and_totals(stat_sample);
        assert_eq!(cpus, 2);
        assert_eq!(agg, Some((1000, 800)));
    }

    #[test]
    fn test_format_keenetic_model_release_and_entware_release_parsing() {
        let ver = KeeneticVersionInfo {
            model: "Ultra (KN-1811)".to_string(),
            release: "4.2.3".to_string(),
            ndms: "0-4.2.3".to_string(),
            hw_id: "KN-1811".to_string(),
        };
        assert_eq!(
            format_keenetic_model(&ver).as_deref(),
            Some("Keenetic Ultra (KN-1811)")
        );
        assert_eq!(
            format_keenetic_release(&ver).as_deref(),
            Some("KeeneticOS 4.2.3")
        );

        let ent_raw = "DISTRIB_DESCRIPTION='Entware mipsel-3.4'\n";
        assert_eq!(
            parse_entware_release(ent_raw).as_deref(),
            Some("Entware mipsel-3.4")
        );
    }

    #[test]
    fn test_merge_keenetic_hotspot_devices_enriches_and_adds() {
        let base = vec![LanDevice {
            ip: "192.168.1.42".to_string(),
            mac: "AA:BB:CC:DD:EE:01".to_string(),
            hostname: String::new(),
            interface: "br0".to_string(),
            reachable: false,
            ..Default::default()
        }];
        let rci = vec![
            KeeneticHostEntry {
                ip: "192.168.1.42".to_string(),
                mac: "aa:bb:cc:dd:ee:01".to_string(),
                name: "Workstation".to_string(),
                interface: "Home".to_string(),
                active: true,
                ..Default::default()
            },
            KeeneticHostEntry {
                ip: "192.168.1.99".to_string(),
                mac: "50:ff:20:11:22:33".to_string(),
                name: "Keenetic Mesh".to_string(),
                interface: "Home".to_string(),
                active: true,
                ..Default::default()
            },
        ];
        let merged = merge_keenetic_hotspot_devices(base, &rci);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].ip, "192.168.1.42");
        assert_eq!(merged[0].hostname, "Workstation");
        assert!(merged[0].reachable);
        assert_eq!(merged[1].ip, "192.168.1.99");
        assert_eq!(merged[1].vendor, "Keenetic");
    }

    #[test]
    fn test_collect_host_info_includes_platform_fields() {
        let info = collect_host_info();
        assert!(!info.platform.is_empty());
        assert!(!info.firewall_backend.is_empty());
        assert!(!info.storage_kind.is_empty());
    }

    #[test]
    fn test_enrich_lan_devices_from_static_dhcp_and_etc_hosts_when_leases_empty() {
        let mut by_ip: HashMap<String, LanDevice> = HashMap::new();
        by_ip.insert(
            "192.168.3.5".to_string(),
            LanDevice {
                ip: "192.168.3.5".to_string(),
                mac: "BC:24:11:06:99:2D".to_string(),
                hostname: String::new(),
                interface: "br-lan".to_string(),
                reachable: true,
                ..Default::default()
            },
        );
        by_ip.insert(
            "192.168.3.10".to_string(),
            LanDevice {
                ip: "192.168.3.10".to_string(),
                mac: "02:C8:24:83:42:94".to_string(),
                hostname: String::new(),
                interface: "br-lan".to_string(),
                reachable: true,
                ..Default::default()
            },
        );
        by_ip.insert(
            "192.168.3.99".to_string(),
            LanDevice {
                ip: "192.168.3.99".to_string(),
                mac: "AA:BB:CC:DD:EE:FF".to_string(),
                hostname: String::new(),
                interface: "br-lan".to_string(),
                reachable: true,
                ..Default::default()
            },
        );

        let dhcp_cfg = r#"
config host
	option name 'netbird'
	option mac 'bc:24:11:06:99:2d'
	option ip '192.168.3.5'

config host
	option name 'haos'
	list mac '02:C8:24:83:42:94'

config host
	option name 'hermes'
	option mac 'bc:24:11:d4:45:02'
	option ip '192.168.3.44'
"#;
        let etc_hosts = "127.0.0.1 localhost\n192.168.3.99 nas-local nas\n";

        enrich_lan_devices_from_hosts(&mut by_ip, Some(dhcp_cfg), Some(etc_hosts), "br-lan");

        assert_eq!(by_ip.get("192.168.3.5").unwrap().hostname, "netbird");
        assert_eq!(by_ip.get("192.168.3.10").unwrap().hostname, "haos");
        assert_eq!(by_ip.get("192.168.3.44").unwrap().hostname, "hermes");
        assert_eq!(by_ip.get("192.168.3.99").unwrap().hostname, "nas-local");
    }

    #[test]
    fn test_lookup_mac_vendor_multibyte_utf8_no_panic() {
        assert_eq!(lookup_mac_vendor("д& }.bр"), "");
        assert_eq!(lookup_mac_vendor("яяяяя"), "");
        assert_eq!(lookup_mac_vendor("bc:d0:74:11:22:33"), "Apple");
    }

    #[test]
    fn test_parse_lan_ip_from_network_cfg_strips_cidr_and_supports_list() {
        let cidr_option = r#"
config interface 'wan'
	option proto 'dhcp'

config interface 'lan'
	option device 'br-lan'
	option ipaddr '192.168.88.1/24'
"#;
        assert_eq!(
            parse_lan_ip_from_network_cfg(cidr_option).as_deref(),
            Some("192.168.88.1")
        );

        let list_option = r#"
config interface 'lan'
	list ipaddr '10.10.0.1/24'
"#;
        assert_eq!(
            parse_lan_ip_from_network_cfg(list_option).as_deref(),
            Some("10.10.0.1")
        );

        let plain_option = r#"
config interface 'lan'
	option ipaddr '192.168.1.1'
"#;
        assert_eq!(
            parse_lan_ip_from_network_cfg(plain_option).as_deref(),
            Some("192.168.1.1")
        );
    }

    #[test]
    fn test_merge_configured_offline_devices_preserves_mac_rules_and_names() {
        let mut store = crate::store::RouterStoreData::empty_base();
        store.device_registry.insert(
            "192.168.1.50".to_string(),
            crate::store::DeviceMeta {
                ip: "192.168.1.50".to_string(),
                mac: "aa:bb:cc:dd:ee:01".to_string(),
                custom_name: "Living Room TV".to_string(),
                note: "OLED".to_string(),
                static_lease: true,
                limit_down_bps: 25_000_000,
                ..Default::default()
            },
        );
        store.sections.push(crate::store::RoutingSection {
            id: "sec_tv".to_string(),
            source_macs: vec![
                "AA:BB:CC:DD:EE:01".to_string(),
                "11:22:33:44:55:66".to_string(),
            ],
            ..Default::default()
        });
        store.conditions.push(crate::store::TrafficCondition {
            id: "cond_console".to_string(),
            source_macs: vec!["00:11:22:33:44:55".to_string()],
            ..Default::default()
        });

        let mut devices = vec![LanDevice {
            ip: "192.168.1.10".to_string(),
            mac: "11:22:33:44:55:66".to_string(),
            hostname: "laptop".to_string(),
            reachable: true,
            ..Default::default()
        }];

        merge_configured_offline_devices(&mut devices, &store);

        let online = devices
            .iter()
            .find(|d| d.mac == "11:22:33:44:55:66")
            .expect("online device preserved");
        assert!(!online.offline_rule);
        assert_eq!(online.routed_section, "sec_tv");

        let offline_tv = devices
            .iter()
            .find(|d| d.mac == "AA:BB:CC:DD:EE:01")
            .expect("offline TV preserved from registry/section");
        assert!(offline_tv.offline_rule);
        assert!(!offline_tv.reachable);
        assert_eq!(offline_tv.ip, "192.168.1.50");
        assert_eq!(offline_tv.custom_name, "Living Room TV");
        assert_eq!(offline_tv.routed_section, "sec_tv");
        assert_eq!(offline_tv.limit_down_bps, 25_000_000);

        let offline_cond = devices
            .iter()
            .find(|d| d.mac == "00:11:22:33:44:55")
            .expect("offline condition MAC preserved");
        assert!(offline_cond.offline_rule);
        assert!(offline_cond.ip.is_empty());
    }

    #[test]
    fn test_parse_proc_meminfo_bytes_modern_legacy_and_unknown() {
        let modern = "\
MemTotal:         512000 kB
MemFree:          100000 kB
MemAvailable:     256000 kB
SwapTotal:         64000 kB
SwapFree:          32000 kB
";
        let (tot, avail, stot, sused) = parse_proc_meminfo_bytes(modern);
        assert_eq!(tot, 512000 * 1024);
        assert_eq!(avail, Some(256000 * 1024));
        assert_eq!(stot, 64000 * 1024);
        assert_eq!(sused, 32000 * 1024);

        // Exact Keenetic Giga II / Linux 3.4.113 sample from #751 (no MemAvailable line)
        let linux_3_4 = "\
MemTotal:         254964 kB
MemFree:          121940 kB
Buffers:            2968 kB
Cached:            22164 kB
SwapCached:            0 kB
Active:            50120 kB
Inactive:          21016 kB
Active(anon):      40076 kB
Inactive(anon):     9972 kB
Active(file):      10044 kB
Inactive(file):    11044 kB
Unevictable:           0 kB
Mlocked:               0 kB
SwapTotal:             0 kB
SwapFree:              0 kB
Dirty:                 0 kB
Writeback:             0 kB
AnonPages:         46164 kB
Mapped:             7208 kB
Shmem:              3884 kB
Slab:              38948 kB
SReclaimable:       4000 kB
SUnreclaim:        34948 kB
";
        let (tot, avail, stot, sused) = parse_proc_meminfo_bytes(linux_3_4);
        assert_eq!(tot, 254964 * 1024);
        let avail_bytes = avail.expect("legacy kernel without MemAvailable must estimate free RAM");
        assert!(avail_bytes > 119 * 1024 * 1024, "avail={avail_bytes}");
        assert!(avail_bytes <= tot);
        assert_eq!((avail_bytes * 100) / tot, 53);
        assert_eq!(stot, 0);
        assert_eq!(sused, 0);

        let only_total = "MemTotal: 254964 kB\n";
        let (tot, avail, _, _) = parse_proc_meminfo_bytes(only_total);
        assert_eq!(tot, 254964 * 1024);
        assert_eq!(avail, None);
    }

    #[test]
    fn cmdline_contains_arg_filters_cli_subcommands() {
        assert!(cmdline_contains_arg(
            b"/usr/bin/tachyon-core\0run\0-c\0/etc/tachyon/tachyon.yaml\0",
            "run"
        ));
        assert!(!cmdline_contains_arg(
            b"/usr/bin/tachyon-core\0desync\0probe\0www.youtube.com\0",
            "run"
        ));
        assert!(!cmdline_contains_arg(
            b"/usr/bin/tachyon-core\0subscription\0fetch\0https://example.org/run\0",
            "run"
        ));
    }
}
