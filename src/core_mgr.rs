//! `tachyon-core` process lifecycle manager, Clash API & `/tachyon/*` client,
//! Autonomous Watchdog + Reconciler loop, subscription fetcher, and parallel RTT prober.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64_STD;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::process::{Child, Command};
use tokio::sync::Mutex;
use tokio::time::Instant as TokioInstant;

use crate::config_gen;
use crate::crypto_gen;
use crate::net_stack;
use crate::store::{
    AppState, MAX_NODE_LATENCIES, MAX_THROUGHPUT_POINTS, ParsedProxyNode, PortableAtomicU64,
    ThroughputSample, unix_now_secs,
};
#[cfg(feature = "switch-history")]
use crate::switch_history::{
    Groups as SwitchGroups, Recorder as SwitchRecorder, Source as SwitchSource,
};
use crate::sys_info;
use crate::transaction;

const TELEMETRY_ACTIVE_WINDOW_SECS: u64 = 15;

struct U64LossyZero(u64);

impl<'de> serde::Deserialize<'de> for U64LossyZero {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct LossyVisitor;
        impl<'de> serde::de::Visitor<'de> for LossyVisitor {
            type Value = U64LossyZero;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("any JSON value representing optional u64")
            }
            fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
                Ok(U64LossyZero(v))
            }
            fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
                Ok(U64LossyZero(u64::try_from(v).unwrap_or(0)))
            }
            fn visit_f64<E>(self, _v: f64) -> Result<Self::Value, E> {
                Ok(U64LossyZero(0))
            }
            fn visit_bool<E>(self, _v: bool) -> Result<Self::Value, E> {
                Ok(U64LossyZero(0))
            }
            fn visit_str<E>(self, _v: &str) -> Result<Self::Value, E> {
                Ok(U64LossyZero(0))
            }
            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(U64LossyZero(0))
            }
            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(U64LossyZero(0))
            }
            fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
            where
                D: serde::Deserializer<'de>,
            {
                serde::Deserialize::deserialize(deserializer)
            }
            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: serde::de::SeqAccess<'de>,
            {
                while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                Ok(U64LossyZero(0))
            }
            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: serde::de::MapAccess<'de>,
            {
                while map
                    .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                    .is_some()
                {}
                Ok(U64LossyZero(0))
            }
        }
        deserializer.deserialize_any(LossyVisitor)
    }
}

struct ConnectionsArrayCounter(usize);

impl<'de> serde::Deserialize<'de> for ConnectionsArrayCounter {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct CountVisitor;
        impl<'de> serde::de::Visitor<'de> for CountVisitor {
            type Value = ConnectionsArrayCounter;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("any JSON value representing optional connections array")
            }
            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: serde::de::SeqAccess<'de>,
            {
                let mut count = 0usize;
                while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {
                    count += 1;
                }
                Ok(ConnectionsArrayCounter(count))
            }
            fn visit_u64<E>(self, _v: u64) -> Result<Self::Value, E> {
                Ok(ConnectionsArrayCounter(0))
            }
            fn visit_i64<E>(self, _v: i64) -> Result<Self::Value, E> {
                Ok(ConnectionsArrayCounter(0))
            }
            fn visit_f64<E>(self, _v: f64) -> Result<Self::Value, E> {
                Ok(ConnectionsArrayCounter(0))
            }
            fn visit_bool<E>(self, _v: bool) -> Result<Self::Value, E> {
                Ok(ConnectionsArrayCounter(0))
            }
            fn visit_str<E>(self, _v: &str) -> Result<Self::Value, E> {
                Ok(ConnectionsArrayCounter(0))
            }
            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(ConnectionsArrayCounter(0))
            }
            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(ConnectionsArrayCounter(0))
            }
            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: serde::de::MapAccess<'de>,
            {
                while map
                    .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                    .is_some()
                {}
                Ok(ConnectionsArrayCounter(0))
            }
        }
        deserializer.deserialize_any(CountVisitor)
    }
}

struct ConnectionsSummaryEnvelope {
    upload_total: u64,
    download_total: u64,
    active_connections: usize,
}

impl<'de> serde::Deserialize<'de> for ConnectionsSummaryEnvelope {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct SummaryVisitor;
        impl<'de> serde::de::Visitor<'de> for SummaryVisitor {
            type Value = ConnectionsSummaryEnvelope;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("JSON value from /connections")
            }
            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: serde::de::MapAccess<'de>,
            {
                let mut out = ConnectionsSummaryEnvelope {
                    upload_total: 0,
                    download_total: 0,
                    active_connections: 0,
                };
                while let Some(key) = map.next_key::<std::borrow::Cow<'de, str>>()? {
                    match key.as_ref() {
                        "uploadTotal" => {
                            out.upload_total = map.next_value::<U64LossyZero>()?.0;
                        }
                        "downloadTotal" => {
                            out.download_total = map.next_value::<U64LossyZero>()?.0;
                        }
                        "connections" => {
                            out.active_connections = map.next_value::<ConnectionsArrayCounter>()?.0;
                        }
                        _ => {
                            let _ = map.next_value::<serde::de::IgnoredAny>()?;
                        }
                    }
                }
                Ok(out)
            }
            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: serde::de::SeqAccess<'de>,
            {
                while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                Ok(ConnectionsSummaryEnvelope {
                    upload_total: 0,
                    download_total: 0,
                    active_connections: 0,
                })
            }
            fn visit_u64<E>(self, _v: u64) -> Result<Self::Value, E> {
                Ok(ConnectionsSummaryEnvelope {
                    upload_total: 0,
                    download_total: 0,
                    active_connections: 0,
                })
            }
            fn visit_i64<E>(self, _v: i64) -> Result<Self::Value, E> {
                Ok(ConnectionsSummaryEnvelope {
                    upload_total: 0,
                    download_total: 0,
                    active_connections: 0,
                })
            }
            fn visit_f64<E>(self, _v: f64) -> Result<Self::Value, E> {
                Ok(ConnectionsSummaryEnvelope {
                    upload_total: 0,
                    download_total: 0,
                    active_connections: 0,
                })
            }
            fn visit_bool<E>(self, _v: bool) -> Result<Self::Value, E> {
                Ok(ConnectionsSummaryEnvelope {
                    upload_total: 0,
                    download_total: 0,
                    active_connections: 0,
                })
            }
            fn visit_str<E>(self, _v: &str) -> Result<Self::Value, E> {
                Ok(ConnectionsSummaryEnvelope {
                    upload_total: 0,
                    download_total: 0,
                    active_connections: 0,
                })
            }
            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(ConnectionsSummaryEnvelope {
                    upload_total: 0,
                    download_total: 0,
                    active_connections: 0,
                })
            }
            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(ConnectionsSummaryEnvelope {
                    upload_total: 0,
                    download_total: 0,
                    active_connections: 0,
                })
            }
        }
        deserializer.deserialize_any(SummaryVisitor)
    }
}

/// Stream-parse Clash `/connections` JSON into `(uploadTotal, downloadTotal, connections.len())`
/// without allocating a full `serde_json::Value` DOM or individual connection records.
pub(crate) fn try_parse_connections_summary_json(
    raw: &str,
) -> serde_json::Result<(u64, u64, usize)> {
    let parsed: ConnectionsSummaryEnvelope = serde_json::from_str(raw)?;
    Ok((
        parsed.upload_total,
        parsed.download_total,
        parsed.active_connections,
    ))
}

/// Fault-tolerant `/connections` summary helper returning `(0, 0, 0)` on malformed or empty bodies.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn parse_connections_summary_json(raw: &str) -> (u64, u64, usize) {
    try_parse_connections_summary_json(raw).unwrap_or((0, 0, 0))
}

#[derive(Debug, Clone, Copy)]
struct TrafficSampleBaseline {
    pid: Option<u32>,
    total_up: u64,
    total_down: u64,
    sampled_at: TokioInstant,
}

fn compute_rate_bps(prev_bytes: u64, curr_bytes: u64, elapsed: Duration) -> u64 {
    if curr_bytes < prev_bytes {
        return 0;
    }
    let nanos = elapsed.as_nanos();
    if nanos < Duration::from_millis(50).as_nanos() {
        return 0;
    }
    let delta_bytes = u128::from(curr_bytes - prev_bytes);
    let bps = delta_bytes.saturating_mul(1_000_000_000) / nanos;
    u64::try_from(bps).unwrap_or(u64::MAX)
}

fn telemetry_poll_interval() -> tokio::time::Interval {
    telemetry_poll_interval_with(Duration::from_secs(3))
}

fn telemetry_poll_interval_with(period: Duration) -> tokio::time::Interval {
    let mut interval = tokio::time::interval(period);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    interval
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SubscriptionRefreshStats {
    pub updated_sources: usize,
    pub accepted: usize,
    pub skipped: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConnectionsSample {
    Stopped,
    PollOk {
        total_up: u64,
        total_down: u64,
        active_conns: usize,
        up_bps: u64,
        down_bps: u64,
    },
    PollErr,
    IdleSkipped,
    BusySkipped {
        preserve_recent_bps: bool,
    },
}

pub struct CoreManager {
    pub state: Arc<AppState>,
    proc: Mutex<Option<(Child, Instant)>>,
    pub(crate) reload_lock: Mutex<()>,
    sub_refresh_lock: Mutex<()>,
    sub_last_attempt: Mutex<HashMap<String, i64>>,
    prev_totals: Mutex<Option<TrafficSampleBaseline>>,
    last_net_stack_fingerprint: Mutex<Option<String>>,
    intentional_stop: AtomicBool,
    auto_rollback_in_flight: AtomicBool,
    last_ipv6_resync_ts: PortableAtomicU64,
    boot_recovery_attempts: AtomicU32,
    last_boot_recovery_ts: PortableAtomicU64,
    pub watchdog: Mutex<crate::watchdog::WatchdogState>,
    #[cfg(feature = "monitoring-full")]
    pub(crate) selector_op_lock: Mutex<()>,
    #[cfg(feature = "switch-history")]
    switch_history: std::sync::OnceLock<Arc<SwitchRecorder>>,
    log_writer: std::sync::Mutex<Option<(PathBuf, Arc<std::sync::Mutex<CoreLogRotatingWriter>>)>>,
}

static CLASH_CRED_EPOCH: crate::store::PortableAtomicU64 = crate::store::PortableAtomicU64::new(0);

fn should_force_restart_after_hot_reload(
    prev_core_digest: &str,
    post_core_digest: Option<&str>,
    prev_desired_digest: &str,
    next_desired_digest: &str,
) -> bool {
    let Some(post) = post_core_digest.filter(|s| !s.is_empty()) else {
        return false;
    };
    !prev_core_digest.is_empty()
        && post == prev_core_digest
        && !prev_desired_digest.is_empty()
        && !next_desired_digest.is_empty()
        && prev_desired_digest != next_desired_digest
}

pub(crate) fn clash_request_read_timeout(method: &str, path: &str, body: Option<&str>) -> Duration {
    if path.contains("/delay") {
        let query_ms = path
            .split_once('?')
            .and_then(|(_, q)| {
                q.split('&').find_map(|kv| {
                    let (k, v) = kv.split_once('=')?;
                    if k == "timeout" {
                        v.parse::<u64>().ok()
                    } else {
                        None
                    }
                })
            })
            .or_else(|| {
                body.and_then(|b| serde_json::from_str::<Value>(b).ok())
                    .and_then(|v| v.get("timeout").and_then(Value::as_u64))
            })
            .unwrap_or(if path.contains("delay-batch") {
                5000
            } else {
                8000
            });
        if path.contains("/group/") || path.contains("delay-batch") {
            Duration::from_millis(
                query_ms
                    .saturating_mul(4)
                    .max(query_ms.saturating_add(12_000))
                    .clamp(15_000, 45_000),
            )
        } else {
            Duration::from_millis(query_ms.saturating_add(6000).clamp(5000, 35_000))
        }
    } else if path.starts_with("/tachyon/address-check") {
        let timeout_ms = body
            .and_then(|b| serde_json::from_str::<Value>(b).ok())
            .and_then(|v| v.get("timeout_ms").and_then(Value::as_u64))
            .unwrap_or(2500);
        Duration::from_millis(
            timeout_ms
                .saturating_mul(4)
                .max(30_000)
                .clamp(15_000, 60_000),
        )
    } else if path.starts_with("/tachyon/reload-plan")
        || path.starts_with("/tachyon/v1/reload-plan")
        || (method == "PUT" && path.starts_with("/configs"))
    {
        Duration::from_secs(20)
    } else if path.starts_with("/tailscale/") && path.contains("/ping") {
        let query_ms = path
            .split_once('?')
            .and_then(|(_, q)| {
                q.split('&').find_map(|kv| {
                    let (k, v) = kv.split_once('=')?;
                    if k == "timeout" {
                        v.parse::<u64>().ok()
                    } else {
                        None
                    }
                })
            })
            .unwrap_or(5000);
        Duration::from_millis(query_ms.saturating_add(4000).clamp(5000, 30_000))
    } else {
        Duration::from_secs(2)
    }
}

impl CoreManager {
    pub fn invalidate_clash_cred_cache() {
        CLASH_CRED_EPOCH.fetch_add(1, Ordering::AcqRel);
    }

    pub fn clash_cred_epoch() -> u64 {
        CLASH_CRED_EPOCH.load(Ordering::Acquire)
    }

    #[cfg(feature = "smart-detect")]
    pub fn is_telemetry_active(&self) -> bool {
        self.state
            .is_telemetry_active(crate::store::unix_now_u64(), TELEMETRY_ACTIVE_WINDOW_SECS)
    }

    #[cfg(feature = "smart-detect")]
    pub async fn is_data_plane_busy(&self) -> bool {
        let lite_mode = { self.state.data.read().await.settings.lite_mode };
        sys_info::is_lite_data_plane_busy(lite_mode)
    }

    pub fn new(state: Arc<AppState>) -> Arc<Self> {
        Arc::new(Self {
            state,
            proc: Mutex::new(None),
            reload_lock: Mutex::new(()),
            sub_refresh_lock: Mutex::new(()),
            sub_last_attempt: Mutex::new(HashMap::new()),
            prev_totals: Mutex::new(None),
            last_net_stack_fingerprint: Mutex::new(None),
            intentional_stop: AtomicBool::new(false),
            auto_rollback_in_flight: AtomicBool::new(false),
            last_ipv6_resync_ts: PortableAtomicU64::new(0),
            boot_recovery_attempts: AtomicU32::new(0),
            last_boot_recovery_ts: PortableAtomicU64::new(0),
            watchdog: Mutex::new(crate::watchdog::WatchdogState::default()),
            #[cfg(feature = "monitoring-full")]
            selector_op_lock: Mutex::new(()),
            #[cfg(feature = "switch-history")]
            switch_history: std::sync::OnceLock::new(),
            log_writer: std::sync::Mutex::new(None),
        })
    }

    pub(crate) fn shared_log_writer_for(
        &self,
        log_path: PathBuf,
    ) -> Arc<std::sync::Mutex<CoreLogRotatingWriter>> {
        let mut guard = match self.log_writer.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some((ref existing_path, ref existing_writer)) = *guard
            && existing_path == &log_path
        {
            return Arc::clone(existing_writer);
        }
        let writer = Arc::new(std::sync::Mutex::new(CoreLogRotatingWriter::new(
            log_path.clone(),
        )));
        *guard = Some((log_path, Arc::clone(&writer)));
        writer
    }

    pub fn manual_stop_marker_path(&self) -> PathBuf {
        Self::manual_stop_marker_path_for(&self.state)
    }

    pub fn manual_stop_marker_path_for(state: &AppState) -> PathBuf {
        #[cfg(test)]
        {
            state.path.with_file_name(".manual_stop")
        }
        #[cfg(not(test))]
        {
            let _ = state;
            crate::store::runtime_state_dir().join("manual_stop")
        }
    }

    pub fn is_manual_stop_active(state: &AppState) -> bool {
        Self::manual_stop_marker_path_for(state).exists()
    }

    pub fn set_manual_stop(&self, stopped: bool) {
        self.intentional_stop.store(stopped, Ordering::SeqCst);
        let marker = self.manual_stop_marker_path();
        if stopped {
            if let Some(parent) = marker.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&marker, b"1\n");
        } else {
            let _ = std::fs::remove_file(&marker);
        }
    }

    pub fn is_manually_stopped(&self) -> bool {
        let marker_exists = self.manual_stop_marker_path().exists();
        if marker_exists {
            self.intentional_stop.store(true, Ordering::SeqCst);
            return true;
        }
        false
    }

    pub async fn is_watchdog_effectively_running(&self) -> bool {
        let enabled = { self.state.data.read().await.settings.enable_watchdog };
        enabled && !self.is_manually_stopped()
    }

    pub(crate) fn rotate_core_log_on_start(log_dir: &Path) -> PathBuf {
        let _ = std::fs::create_dir_all(log_dir);
        let log_path = log_dir.join("tachyon-core.log");
        let prev_path = log_dir.join("tachyon-core.log.prev");
        if std::fs::metadata(&log_path).is_ok_and(|m| m.len() > 0) {
            let _ = std::fs::rename(&log_path, &prev_path);
        }
        let header = format!(
            "--- tachyon-core started (unix={}) ---\n",
            crate::store::unix_now_u64()
        );
        let _ = std::fs::write(&log_path, header.as_bytes());
        log_path
    }

    const MAX_CORE_LOG_BYTES: u64 = 512 * 1024;
}

pub(crate) struct CoreLogRotatingWriter {
    path: PathBuf,
    file: Option<std::fs::File>,
    #[cfg(unix)]
    open_dev_ino: Option<(u64, u64)>,
    written_bytes: u64,
    #[cfg(test)]
    open_count: usize,
}

impl CoreLogRotatingWriter {
    pub(crate) fn new(path: PathBuf) -> Self {
        let written_bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
        Self {
            path,
            file: None,
            #[cfg(unix)]
            open_dev_ino: None,
            written_bytes,
            #[cfg(test)]
            open_count: 0,
        }
    }

    pub(crate) fn append_line(&mut self, line: &str) {
        use std::io::Write as _;

        if self.file.is_some() {
            match std::fs::metadata(&self.path) {
                Ok(meta) => {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::MetadataExt as _;
                        let cur_id = (meta.dev(), meta.ino());
                        if self.open_dev_ino != Some(cur_id) {
                            self.file = None;
                            self.open_dev_ino = None;
                            self.written_bytes = meta.len();
                        } else if meta.len() != self.written_bytes {
                            // Detect external truncation or concurrent external appends on same inode.
                            self.written_bytes = meta.len();
                        }
                    }
                    #[cfg(not(unix))]
                    {
                        if meta.len() != self.written_bytes {
                            self.written_bytes = meta.len();
                        }
                    }
                }
                Err(_) => {
                    // External unlink or external rename removed path; drop stale fd.
                    self.file = None;
                    #[cfg(unix)]
                    {
                        self.open_dev_ino = None;
                    }
                    self.written_bytes = 0;
                }
            }
        }

        if self.written_bytes >= CoreManager::MAX_CORE_LOG_BYTES {
            self.file = None;
            #[cfg(unix)]
            {
                self.open_dev_ino = None;
            }
            let prev_path = self.path.with_file_name("tachyon-core.log.prev");
            let _ = std::fs::rename(&self.path, &prev_path);
            self.written_bytes = 0;
        }

        if self.file.is_none() {
            match std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.path)
            {
                Ok(f) => {
                    if let Ok(meta) = f.metadata() {
                        self.written_bytes = meta.len();
                        #[cfg(unix)]
                        {
                            use std::os::unix::fs::MetadataExt as _;
                            self.open_dev_ino = Some((meta.dev(), meta.ino()));
                        }
                    }
                    #[cfg(test)]
                    {
                        self.open_count += 1;
                    }
                    self.file = Some(f);
                }
                Err(_) => return,
            }
        }

        let mut payload = Vec::with_capacity(line.len() + 1);
        payload.extend_from_slice(line.as_bytes());
        payload.push(b'\n');

        if let Some(ref mut f) = self.file {
            if f.write_all(&payload).is_ok() {
                self.written_bytes = self.written_bytes.saturating_add(payload.len() as u64);
                return;
            }
            // Drop broken handle (e.g. EIO/ENOSPC/stale fd) and attempt one clean reopen recovery.
            self.file = None;
            #[cfg(unix)]
            {
                self.open_dev_ino = None;
            }
            self.written_bytes = 0;
        }

        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
        {
            #[cfg(test)]
            {
                self.open_count += 1;
            }
            if f.write_all(&payload).is_ok() {
                if let Ok(meta) = f.metadata() {
                    self.written_bytes = meta.len();
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::MetadataExt as _;
                        self.open_dev_ino = Some((meta.dev(), meta.ino()));
                    }
                } else {
                    self.written_bytes = payload.len() as u64;
                }
                self.file = Some(f);
            }
        }
    }
}

impl CoreManager {
    #[cfg_attr(not(test), allow(dead_code))]
    async fn drain_core_log_stream_to_file<R>(
        stream: R,
        st: Arc<AppState>,
        log_file_path: Option<PathBuf>,
    ) where
        R: tokio::io::AsyncRead + Unpin,
    {
        let writer =
            log_file_path.map(|p| Arc::new(std::sync::Mutex::new(CoreLogRotatingWriter::new(p))));
        Self::drain_core_log_stream_to_writer(stream, st, writer).await;
    }

    async fn drain_core_log_stream_to_writer<R>(
        stream: R,
        st: Arc<AppState>,
        log_writer: Option<Arc<std::sync::Mutex<CoreLogRotatingWriter>>>,
    ) where
        R: tokio::io::AsyncRead + Unpin,
    {
        const MAX_LINE_BYTES: usize = 16 * 1024;
        let mut reader = BufReader::with_capacity(8192, stream);
        let mut line_buf: Vec<u8> = Vec::with_capacity(512);
        let mut discarding = false;
        loop {
            let avail = match reader.fill_buf().await {
                Ok([]) => break,
                Ok(b) => b,
                Err(_) => break,
            };
            let (consume_len, saw_nl) = if let Some(nl_pos) = avail.iter().position(|&b| b == b'\n')
            {
                (nl_pos + 1, true)
            } else {
                (avail.len(), false)
            };
            if !discarding {
                let raw_slice = &avail[..consume_len.saturating_sub(usize::from(saw_nl))];
                let take_bytes = raw_slice.strip_suffix(b"\r").unwrap_or(raw_slice);
                let room = MAX_LINE_BYTES.saturating_sub(line_buf.len());
                if take_bytes.len() <= room {
                    line_buf.extend_from_slice(take_bytes);
                } else {
                    line_buf.extend_from_slice(&take_bytes[..room]);
                    discarding = true;
                }
            }
            reader.consume(consume_len);
            if saw_nl {
                if !line_buf.is_empty() {
                    let msg = String::from_utf8_lossy(&line_buf);
                    let clean = if discarding {
                        format!("{msg} [truncated]")
                    } else {
                        msg.into_owned()
                    };
                    if let Some(ref w) = log_writer
                        && let Ok(mut guard) = w.lock()
                    {
                        guard.append_line(&clean);
                    }
                    st.live.write().await.push_log(&clean);
                    line_buf.clear();
                }
                discarding = false;
            }
        }
        if !line_buf.is_empty() {
            let msg = String::from_utf8_lossy(&line_buf);
            if let Some(ref w) = log_writer
                && let Ok(mut guard) = w.lock()
            {
                guard.append_line(&msg);
            }
            st.live.write().await.push_log(&msg);
        }
    }

    async fn read_pipe_bounded<R: tokio::io::AsyncRead + Unpin>(
        mut r: R,
        limit: usize,
    ) -> std::io::Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            let n = r.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            if out.len().saturating_add(n) > limit {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("process output exceeds {limit} byte limit"),
                ));
            }
            out.extend_from_slice(&buf[..n]);
        }
        Ok(out)
    }

    async fn run_command_stdin_output_with_timeout(
        cmd: &mut Command,
        stdin_bytes: Option<&[u8]>,
        timeout: Duration,
    ) -> std::io::Result<std::process::Output> {
        const MAX_STDOUT_BYTES: usize = 16 * 1024 * 1024;
        const MAX_STDERR_BYTES: usize = 1024 * 1024;
        cmd.stdin(if stdin_bytes.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
        let mut child = cmd.spawn()?;
        if let Some(input) = stdin_bytes
            && let Some(mut stdin_pipe) = child.stdin.take()
        {
            let data = input.to_vec();
            tokio::spawn(async move {
                let _ = stdin_pipe.write_all(&data).await;
                let _ = stdin_pipe.shutdown().await;
            });
        }
        let stdout_pipe = child.stdout.take();
        let stderr_pipe = child.stderr.take();
        let fut = async {
            let out_fut = async {
                match stdout_pipe {
                    Some(r) => Self::read_pipe_bounded(r, MAX_STDOUT_BYTES).await,
                    None => Ok(Vec::new()),
                }
            };
            let err_fut = async {
                match stderr_pipe {
                    Some(r) => Self::read_pipe_bounded(r, MAX_STDERR_BYTES).await,
                    None => Ok(Vec::new()),
                }
            };
            let (out_bytes, err_bytes) = tokio::try_join!(out_fut, err_fut)?;
            let status = child.wait().await?;
            Ok::<std::process::Output, std::io::Error>(std::process::Output {
                status,
                stdout: out_bytes,
                stderr: err_bytes,
            })
        };
        match tokio::time::timeout(timeout, fut).await {
            Ok(Ok(out)) => Ok(out),
            Ok(Err(e)) => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                Err(e)
            }
            Err(_) => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    format!("command timed out after {}ms", timeout.as_millis()),
                ))
            }
        }
    }

    async fn run_command_output_with_timeout(
        cmd: &mut Command,
        timeout: Duration,
    ) -> std::io::Result<std::process::Output> {
        Self::run_command_stdin_output_with_timeout(cmd, None, timeout).await
    }

    async fn run_curl_args(
        args: &[String],
        timeout: Duration,
    ) -> std::io::Result<std::process::Output> {
        let mut cmd = Command::new("curl");
        cmd.args(args);
        Self::run_command_output_with_timeout(&mut cmd, timeout).await
    }

    pub async fn resolve_bin_path(&self) -> String {
        let configured = {
            let d = self.state.data.read().await;
            d.settings.core_bin_path.trim().to_string()
        };
        if !configured.is_empty() && Path::new(&configured).exists() {
            return configured;
        }
        #[cfg(test)]
        if !configured.is_empty()
            && configured
                .to_ascii_lowercase()
                .contains("missing-tachyon-core")
        {
            return configured;
        }
        let bin_name = if cfg!(windows) {
            "tachyon-core.exe"
        } else {
            "tachyon-core"
        };
        let platform_bin = crate::platform::paths()
            .bin_dir
            .join(bin_name)
            .to_string_lossy()
            .into_owned();
        for candidate in [
            platform_bin,
            format!("/usr/bin/{bin_name}"),
            format!("data/bin/{bin_name}"),
            format!("../tachyon-core/target/release/{bin_name}"),
            bin_name.to_string(),
        ] {
            if Path::new(&candidate).exists() {
                return candidate;
            }
        }
        configured
    }

    pub fn normalize_unknown_field_reason(reason: &str) -> String {
        let mut out = reason.replace(": unknown field ", ": json: unknown field ");
        while out.contains(": json: json: unknown field ") {
            out = out.replace(": json: json: unknown field ", ": json: unknown field ");
        }
        for section in ["log", "ntp", "route", "dns"] {
            let needle = format!("{section}: ");
            let mut rebuilt = String::with_capacity(out.len());
            let mut rest = out.as_str();
            while let Some(pos) = rest.find(&needle) {
                let is_boundary = pos == 0 || rest[..pos].ends_with(": ");
                rebuilt.push_str(&rest[..pos]);
                let after = &rest[pos + needle.len()..];
                if is_boundary && let Some(uk_pos) = after.find(": json: unknown field ") {
                    let field_part = &after[..uk_pos];
                    if !field_part.is_empty()
                        && field_part
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
                    {
                        rebuilt.push_str(section);
                        rebuilt.push('.');
                        rebuilt.push_str(field_part);
                        rebuilt.push_str(": json: unknown field ");
                        rest = &after[uk_pos + ": json: unknown field ".len()..];
                        continue;
                    }
                }
                rebuilt.push_str(&needle);
                rest = after;
            }
            rebuilt.push_str(rest);
            out = rebuilt;
        }
        out
    }

    pub fn bytes_have_valid_trs_magic(bytes: &[u8]) -> bool {
        bytes.len() >= 16
            && (bytes.starts_with(b"TRS")
                || bytes.starts_with(b"TSRS")
                || bytes.starts_with(b"TCRS"))
    }

    pub fn file_has_valid_trs_magic(path: &Path) -> bool {
        let Ok(mut f) = std::fs::File::open(path) else {
            return false;
        };
        let Ok(meta) = f.metadata() else {
            return false;
        };
        if meta.len() < 16 {
            return false;
        }
        use std::io::Read as _;
        let mut hdr = [0u8; 4];
        if f.read_exact(&mut hdr).is_err() {
            return false;
        }
        hdr.starts_with(b"TRS") || hdr == *b"TSRS" || hdr == *b"TCRS"
    }

    pub(crate) fn resolve_lists_download_proxy_url(
        state: &AppState,
        d: &crate::store::RouterStoreData,
    ) -> Option<String> {
        if !d.settings.download_lists_via_proxy {
            return None;
        }
        let cfg_p = Self::effective_core_config_path_for(state, &d.settings);
        let cfg_str = cfg_p.to_string_lossy();
        if let Some(p) = read_inbound_port_from_config(&cfg_str, "download-lists-mixed-in") {
            return Some(format!("http://127.0.0.1:{p}"));
        }
        let target = d.settings.download_lists_via_proxy_section.trim();
        let find_sec_port = |pred: &dyn Fn(&crate::store::RoutingSection) -> bool| -> Option<u16> {
            d.sections
                .iter()
                .find(|s| s.enabled && s.mixed_proxy_enabled && s.mixed_proxy_port > 0 && pred(s))
                .map(|s| s.mixed_proxy_port)
        };
        if !target.is_empty()
            && let Some(p) = find_sec_port(&|s| s.id == target).or_else(|| {
                find_sec_port(&|s| {
                    s.id.trim().eq_ignore_ascii_case(target)
                        || s.label.trim().eq_ignore_ascii_case(target)
                })
            })
        {
            return Some(format!("http://127.0.0.1:{p}"));
        }
        if let Some(p) = read_service_mixed_port_from_config(&cfg_str) {
            return Some(format!("http://127.0.0.1:{p}"));
        }
        find_sec_port(&|s| {
            let c = s.connection_type.trim().to_ascii_lowercase();
            !matches!(
                c.as_str(),
                "direct" | "bypass" | "hosts" | "block" | "reject" | "dns"
            )
        })
        .map(|p| format!("http://127.0.0.1:{p}"))
    }

    pub(crate) fn resolve_fallback_local_proxy_url(
        state: &AppState,
        d: &crate::store::RouterStoreData,
    ) -> Option<String> {
        let cfg_p = Self::effective_core_config_path_for(state, &d.settings);
        let cfg_str = cfg_p.to_string_lossy();
        for tag in [
            "download-lists-mixed-in",
            "diag-proxy-in",
            "service-mixed-in",
        ] {
            if let Some(p) = read_inbound_port_from_config(&cfg_str, tag) {
                return Some(format!("http://127.0.0.1:{p}"));
            }
        }
        d.sections
            .iter()
            .find(|s| {
                s.enabled
                    && s.mixed_proxy_enabled
                    && s.mixed_proxy_port > 0
                    && !matches!(
                        s.connection_type.trim().to_ascii_lowercase().as_str(),
                        "direct" | "bypass" | "hosts" | "block" | "reject" | "dns"
                    )
            })
            .map(|s| format!("http://127.0.0.1:{}", s.mixed_proxy_port))
    }

    fn write_empty_ruleset_stub(tag: &str, path_hint: Option<&str>) -> PathBuf {
        let tmp_rs_dir = std::env::temp_dir().join("tachyon-rulesets");
        let _ = std::fs::create_dir_all(&tmp_rs_dir);
        let raw_name = path_hint
            .and_then(|p| Path::new(p).file_name().and_then(|n| n.to_str()))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(tag);
        let clean_name: String = raw_name
            .trim_end_matches(".trs")
            .trim_end_matches(".srs")
            .trim_end_matches(".json")
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let fallback_json = tmp_rs_dir.join(format!("{clean_name}.empty.json"));
        let _ = std::fs::write(&fallback_json, br#"{"version":3,"rules":[]}"#);
        fallback_json
    }

    pub fn sanitize_candidate_local_rulesets(candidate_cfg: &mut Value) {
        let persistent_dir = std::env::var("TACHYON_PERSISTENT_RULESETS_DIR")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| crate::platform::paths().rulesets_dir.clone());

        let Some(rule_sets) = candidate_cfg
            .pointer_mut("/route/rule_set")
            .and_then(Value::as_array_mut)
        else {
            return;
        };
        for rs in rule_sets {
            let Some(obj) = rs.as_object_mut() else {
                continue;
            };
            if obj.get("type").and_then(Value::as_str) != Some("local") {
                continue;
            }
            let tag = obj
                .get("tag")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let is_adguard = tag.starts_with("adguard-");
            if !tag.starts_with("trs-") && !tag.starts_with("builtin-") && !is_adguard {
                continue;
            }
            let Some(rs_path_str) = obj.get("path").and_then(Value::as_str).map(str::to_string)
            else {
                continue;
            };
            if !rs_path_str.ends_with(".trs") {
                continue;
            }
            let rs_path = Path::new(&rs_path_str);
            if Self::file_has_valid_trs_magic(rs_path) {
                continue;
            }
            #[cfg(feature = "adguard-hosts")]
            if is_adguard {
                let _ = std::fs::remove_file(rs_path);
                let json_path = rs_path.with_extension("json");
                if crate::adguard_hosts::ruleset_file_has_entries(&json_path) {
                    obj.insert("format".into(), json!("source"));
                    obj.insert("path".into(), json!(json_path.to_string_lossy()));
                } else {
                    let fallback_json = Self::write_empty_ruleset_stub(&tag, Some(&rs_path_str));
                    obj.insert("format".into(), json!("source"));
                    obj.insert("path".into(), json!(fallback_json.to_string_lossy()));
                }
                continue;
            }
            #[cfg(not(feature = "adguard-hosts"))]
            if is_adguard {
                let _ = std::fs::remove_file(rs_path);
                let fallback_json = Self::write_empty_ruleset_stub(&tag, Some(&rs_path_str));
                obj.insert("format".into(), json!("source"));
                obj.insert("path".into(), json!(fallback_json.to_string_lossy()));
                continue;
            }
            let fname = rs_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("ruleset.trs");
            let etc_file = persistent_dir.join(fname);
            if Self::file_has_valid_trs_magic(&etc_file)
                && let Ok(bytes) = std::fs::read(&etc_file)
            {
                if let Some(parent) = rs_path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if std::fs::write(rs_path, &bytes).is_ok() {
                    continue;
                }
            }
            // Never write an SRS stub to a .trs path: remove corrupt file and switch
            // the candidate check entry to an empty JSON source rule-set.
            let _ = std::fs::remove_file(rs_path);
            let fallback_json = Self::write_empty_ruleset_stub(&tag, Some(&rs_path_str));
            obj.insert("format".into(), json!("source"));
            obj.insert("path".into(), json!(fallback_json.to_string_lossy()));
        }
    }

    fn check_custom_local_ruleset(obj: &serde_json::Map<String, Value>) -> Result<(), String> {
        let tag = obj.get("tag").and_then(Value::as_str).unwrap_or("");
        let path_str = obj.get("path").and_then(Value::as_str).unwrap_or("").trim();
        if path_str.is_empty() {
            return Err(format!("custom local rule_set '{tag}' has an empty path"));
        }
        let format = obj
            .get("format")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if !matches!(
            format,
            "source" | "binary" | "trs" | "tsr" | "adblock" | "hosts"
        ) {
            return Err(format!(
                "custom local rule_set '{tag}' ({path_str}) has unsupported format '{format}'"
            ));
        }
        let path = Path::new(path_str);
        let meta = std::fs::metadata(path).map_err(|e| {
            format!("custom local rule_set '{tag}' file not readable at '{path_str}': {e}")
        })?;
        if !meta.is_file() {
            return Err(format!(
                "custom local rule_set '{tag}' path '{path_str}' is not a regular file"
            ));
        }
        if matches!(format, "adblock" | "hosts") {
            let _ = std::fs::read_to_string(path).map_err(|e| {
                format!("custom local rule_set '{tag}' at '{path_str}' is not valid UTF-8: {e}")
            })?;
        }
        if format == "source" {
            let raw = std::fs::read_to_string(path).map_err(|e| {
                format!("failed to read custom local rule_set '{tag}' at '{path_str}': {e}")
            })?;
            let parsed: Value = serde_json::from_str(&raw).map_err(|e| {
                format!("custom local rule_set '{tag}' at '{path_str}' is invalid JSON: {e}")
            })?;
            let Some(root) = parsed.as_object() else {
                return Err(format!(
                    "custom local rule_set '{tag}' at '{path_str}' must be a JSON object"
                ));
            };
            if !root.get("rules").is_some_and(Value::is_array) {
                return Err(format!(
                    "custom local rule_set '{tag}' at '{path_str}' is missing a 'rules' array"
                ));
            }
        }
        Ok(())
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn validate_custom_local_rulesets(candidate_cfg: &Value) -> anyhow::Result<()> {
        let Some(rule_sets) = candidate_cfg
            .pointer("/route/rule_set")
            .and_then(Value::as_array)
        else {
            return Ok(());
        };
        for rs in rule_sets {
            let Some(obj) = rs.as_object() else {
                continue;
            };
            if obj.get("type").and_then(Value::as_str) != Some("local") {
                continue;
            }
            let tag = obj.get("tag").and_then(Value::as_str).unwrap_or("");
            if !tag.starts_with("custom-local-") {
                continue;
            }
            Self::check_custom_local_ruleset(obj).map_err(anyhow::Error::msg)?;
        }
        Ok(())
    }

    /// Replace unreadable or malformed `custom-local-*` rule-sets with empty stubs and record errors
    /// instead of aborting `tachyon-core` startup.
    pub fn sanitize_broken_custom_local_rulesets(
        candidate_cfg: &mut Value,
        quarantined: &mut BTreeMap<String, String>,
    ) -> usize {
        let mut broken: Vec<(String, Option<String>, String)> = Vec::new();
        if let Some(rule_sets) = candidate_cfg
            .pointer("/route/rule_set")
            .and_then(Value::as_array)
        {
            for rs in rule_sets {
                let Some(obj) = rs.as_object() else {
                    continue;
                };
                if obj.get("type").and_then(Value::as_str) != Some("local") {
                    continue;
                }
                let tag = obj
                    .get("tag")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if !tag.starts_with("custom-local-") {
                    continue;
                }
                if let Err(err) = Self::check_custom_local_ruleset(obj) {
                    let path_hint = obj
                        .get("path")
                        .and_then(Value::as_str)
                        .map(ToString::to_string);
                    broken.push((tag, path_hint, err));
                }
            }
        }
        if broken.is_empty() {
            return 0;
        }
        let mut tag_to_section: HashMap<String, String> = HashMap::new();
        if let Some(rules) = candidate_cfg
            .pointer("/route/rules")
            .and_then(Value::as_array)
        {
            for rule in rules {
                let Some(out_tag) = rule.get("outbound").and_then(Value::as_str) else {
                    continue;
                };
                let Some(sec_id) = Self::extract_section_id_from_tag(out_tag) else {
                    continue;
                };
                if let Some(rs_arr) = rule.get("rule_set").and_then(Value::as_array) {
                    for rs_tag in rs_arr.iter().filter_map(Value::as_str) {
                        tag_to_section
                            .entry(rs_tag.to_string())
                            .or_insert_with(|| sec_id.clone());
                    }
                }
            }
        }
        let broken_tags: HashMap<String, (Option<String>, String)> = broken
            .iter()
            .map(|(tag, path_hint, err)| (tag.clone(), (path_hint.clone(), err.clone())))
            .collect();
        if let Some(rule_sets) = candidate_cfg
            .pointer_mut("/route/rule_set")
            .and_then(Value::as_array_mut)
        {
            for rs in rule_sets {
                let Some(obj) = rs.as_object_mut() else {
                    continue;
                };
                let tag = obj
                    .get("tag")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if let Some((path_hint, _)) = broken_tags.get(&tag) {
                    let fallback_json = Self::write_empty_ruleset_stub(&tag, path_hint.as_deref());
                    obj.insert("format".into(), json!("source"));
                    obj.insert("path".into(), json!(fallback_json.to_string_lossy()));
                }
            }
        }
        for (tag, _, err) in &broken {
            let key = tag_to_section
                .get(tag)
                .cloned()
                .unwrap_or_else(|| "_rules".to_string());
            let msg = format!(
                "Локальный список правил '{tag}' повреждён или недоступен (подменена пустая заглушка): {err}"
            );
            quarantined
                .entry(key)
                .and_modify(|prev| {
                    if !prev.contains(tag.as_str()) {
                        prev.push_str("; ");
                        prev.push_str(&msg);
                    }
                })
                .or_insert(msg);
        }
        broken.len()
    }

    pub fn effective_core_config_path_for(
        state: &AppState,
        settings: &crate::store::GlobalSettings,
    ) -> PathBuf {
        let p = crate::platform::paths();
        let configured = settings.core_config_path.trim();
        let default_legacy_path = p.core_config_dir.join("config.json");
        let is_default_legacy = configured.is_empty()
            || configured == "/etc/tachyon-core/config.json"
            || Path::new(configured) == default_legacy_path
            || Path::new(configured) == state.path;
        if crate::store::is_yaml_store_path(&state.path) && is_default_legacy {
            // Single-file contract: core runs directly off the unified `tachyon.yaml`.
            return state.path.clone();
        }
        let state_dir = state.path.parent().unwrap_or_else(|| Path::new("data"));
        let is_tmp_staging = state_dir.to_string_lossy().starts_with("/tmp/tachyon-rs")
            && (p.init_script.exists() || Path::new("/etc/init.d/tachyon").exists());
        if is_tmp_staging {
            return state_dir.join("tachyon-core-config.json");
        }
        if configured.is_empty() {
            default_legacy_path
        } else {
            PathBuf::from(configured)
        }
    }

    pub fn candidate_runtime_core_config_paths(configured: &str) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = Vec::with_capacity(4);
        let push_unique = |list: &mut Vec<PathBuf>, p: PathBuf| {
            if !p.as_os_str().is_empty() && !list.contains(&p) {
                list.push(p);
            }
        };
        push_unique(
            &mut out,
            crate::platform::paths().data_dir.join("tachyon.yaml"),
        );
        let trimmed = configured.trim();
        if !trimmed.is_empty() {
            push_unique(&mut out, PathBuf::from(trimmed));
        }
        push_unique(
            &mut out,
            crate::platform::paths().core_config_dir.join("config.json"),
        );
        push_unique(&mut out, PathBuf::from("/etc/tachyon-core/config.json"));
        out
    }

    pub(crate) fn write_core_runtime_config_if_changed(
        path: &Path,
        ir_cfg: &Value,
    ) -> anyhow::Result<bool> {
        if crate::store::is_yaml_store_path(path) {
            let v1 = crate::yaml_codec::migrate_legacy_json_to_tachyon_v1(ir_cfg);
            let dp_map = v1.as_object().cloned().unwrap_or_default();
            let yaml = if let Ok(existing) = std::fs::read_to_string(path)
                && !existing.trim().is_empty()
                && let Ok(parsed_existing) = crate::yaml_codec::parse_yaml(&existing)
                && parsed_existing
                    .as_object()
                    .is_some_and(|m| m.keys().any(|k| crate::yaml_codec::is_control_plane_key(k)))
            {
                let removals: Vec<&str> = crate::yaml_codec::DATA_PLANE_TOP_KEYS
                    .iter()
                    .copied()
                    .filter(|k| !dp_map.contains_key(*k))
                    .collect();
                crate::yaml_codec::patch_yaml_sections(&existing, &dp_map, &removals)
                    .unwrap_or_else(|_| crate::yaml_codec::to_yaml_string(&v1))
            } else {
                crate::yaml_codec::to_yaml_string(&v1)
            };
            let written =
                crypto_gen::write_bytes_with_mode_if_changed(path, yaml.as_bytes(), 0o600)?;
            #[cfg(unix)]
            if written {
                crate::platform::sync_parent_dir(path);
            }
            Ok(written)
        } else {
            crypto_gen::write_json_if_changed(path, ir_cfg)
        }
    }

    pub fn core_config_ipv6_matches(
        cfg_path: &Path,
        store_snapshot: &crate::store::RouterStoreData,
        ipv6_state: crate::store::EffectiveIpv6State,
    ) -> bool {
        let Ok(raw) = std::fs::read_to_string(cfg_path) else {
            return true;
        };
        let runtime: Value = if raw.trim_start().starts_with('{') {
            let Ok(v) = serde_json::from_str(&raw) else {
                return true;
            };
            v
        } else {
            let Ok(v) = crate::yaml_codec::parse_yaml(&raw) else {
                return true;
            };
            v
        };
        let want_fakeip6 = ipv6_state.is_active() && store_snapshot.settings.fakeip_enabled;
        if let Some(fakeip) = runtime.pointer("/dns/fakeip")
            && fakeip.is_object()
        {
            let has_fakeip6 = fakeip
                .get("cidr6")
                .or_else(|| fakeip.get("inet6_range"))
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty());
            return has_fakeip6 == want_fakeip6;
        }
        let Some(dns_servers) = runtime.pointer("/dns/servers").and_then(Value::as_array) else {
            return true;
        };
        for srv in dns_servers {
            if srv.get("type").and_then(Value::as_str) == Some("fakeip") {
                let has_fakeip6 = srv
                    .get("inet6_range")
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.trim().is_empty());
                if has_fakeip6 != want_fakeip6 {
                    return false;
                }
            }
        }
        true
    }

    pub fn section_errors_path() -> PathBuf {
        crate::store::runtime_state_dir().join("section-errors.json")
    }

    pub fn write_section_errors_to(path: &Path, errors: &BTreeMap<String, String>) {
        if errors.is_empty() {
            let _ = std::fs::remove_file(path);
            return;
        }
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let mut map = serde_json::Map::new();
        for (k, v) in errors {
            map.insert(k.clone(), json!(v));
        }
        let _ = crypto_gen::write_json_if_changed(path, &Value::Object(map));
    }

    pub fn read_section_errors_from(path: &Path) -> BTreeMap<String, String> {
        let Ok(raw) = std::fs::read_to_string(path) else {
            return BTreeMap::new();
        };
        let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) else {
            return BTreeMap::new();
        };
        map.into_iter()
            .filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_string())))
            .collect()
    }

    pub fn write_section_errors(errors: &BTreeMap<String, String>) {
        Self::write_section_errors_to(&Self::section_errors_path(), errors);
    }

    pub fn read_section_errors() -> BTreeMap<String, String> {
        Self::read_section_errors_from(&Self::section_errors_path())
    }

    pub fn format_fault_reason(raw: &str) -> String {
        let trimmed = raw.trim();
        let single: String = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
        let short: String = single.chars().take(240).collect();
        let lower = single.to_ascii_lowercase();
        if lower.contains("unknown field") {
            format!("неподдерживаемое поле настройки ({short})")
        } else if lower.contains("address already in use")
            || lower.contains("listen tcp")
            || lower.contains("listen udp")
            || lower.contains("bind:")
        {
            format!("порт занят или недоступен ({short})")
        } else if lower.contains("certificate") || lower.contains("private key") {
            format!("ошибка TLS-сертификата или ключа ({short})")
        } else if lower.contains("outbound not found")
            || lower.contains("endpoint not found")
            || lower.contains("detour")
        {
            format!("ссылка на несуществующий узел или outbound ({short})")
        } else if lower.contains("rule_set") || lower.contains("rule-set") {
            format!("ошибка списка правил маршрутизации ({short})")
        } else {
            short
        }
    }

    fn extract_section_id_from_tag(tag: &str) -> Option<String> {
        let t = tag.trim();
        if let Some(rest) = t.strip_prefix("sec-") {
            if let Some(id) = rest
                .strip_suffix("-out")
                .or_else(|| rest.strip_suffix("-mix"))
                && !id.is_empty()
            {
                return Some(id.to_string());
            }
            if !rest.is_empty() {
                return Some(rest.to_string());
            }
        }
        for prefix in ["bal-", "urltest-", "pri-", "sel-", "desync-"] {
            if let Some(rest) = t.strip_prefix(prefix) {
                let id = rest.strip_suffix("-out").unwrap_or(rest);
                if !id.is_empty() {
                    return Some(id.to_string());
                }
            }
        }
        None
    }

    fn extract_bracket_index(reason: &str, key: &str) -> Option<usize> {
        let pattern = format!("{key}[");
        let idx = reason.find(&pattern)?;
        let rest = &reason[idx + pattern.len()..];
        let trimmed = rest.trim_start();
        let digits: String = trimmed.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() {
            return None;
        }
        let after = trimmed.get(digits.len()..)?.trim_start();
        if after.starts_with(']') || after.starts_with(':') {
            digits.parse::<usize>().ok()
        } else {
            None
        }
    }

    fn rule_obj_has_matcher_besides(
        obj: &serde_json::Map<String, Value>,
        removed_key: &str,
    ) -> bool {
        obj.keys().any(|k| {
            k != removed_key
                && !matches!(
                    k.as_str(),
                    "action"
                        | "inbound"
                        | "auth_user"
                        | "outbound"
                        | "server"
                        | "to"
                        | "type"
                        | "mode"
                        | "invert"
                        | "reject_unresolved_direct"
                        | "override_address"
                        | "override_port"
                        | "udp_timeout"
                        | "rewrite_ttl"
                        | "disable_cache"
                        | "strategy"
                        | "rcode"
                )
        })
    }

    fn extract_unknown_field_name(norm: &str) -> Option<String> {
        for needle in ["unknown field \"", "unknown field `"] {
            if let Some(pos) = norm.find(needle) {
                let rest = &norm[pos + needle.len()..];
                let delim = needle.chars().last().unwrap_or('"');
                if let Some(end) = rest.find(delim) {
                    let field = rest[..end].trim();
                    if !field.is_empty() {
                        return Some(field.to_string());
                    }
                }
            }
        }
        None
    }

    fn strip_optional_unknown_fields(cfg_val: &mut Value, reason: &str) -> bool {
        let norm = Self::normalize_unknown_field_reason(reason);
        let mut changed = false;
        if norm.to_ascii_lowercase().contains("not implemented yet")
            && norm.contains("dns.servers")
            && let Some(idx) = Self::extract_bracket_index(&norm, "servers")
        {
            let removed_tag = cfg_val
                .pointer_mut("/dns/servers")
                .and_then(Value::as_array_mut)
                .and_then(|arr| {
                    if idx < arr.len() {
                        let tag = arr[idx]
                            .get("tag")
                            .or_else(|| arr[idx].get("id"))
                            .and_then(Value::as_str)
                            .map(ToString::to_string);
                        arr.remove(idx);
                        tag
                    } else {
                        None
                    }
                });
            if let Some(tag) = removed_tag {
                if let Some(srvs) = cfg_val
                    .pointer_mut("/dns/servers")
                    .and_then(Value::as_array_mut)
                {
                    for srv in srvs {
                        if let Some(members) = srv.get_mut("servers").and_then(Value::as_array_mut)
                        {
                            members.retain(|m| m.as_str() != Some(tag.as_str()));
                        }
                    }
                }
                if let Some(rules) = cfg_val
                    .pointer_mut("/dns/rules")
                    .and_then(Value::as_array_mut)
                {
                    rules.retain(|r| r.get("server").and_then(Value::as_str) != Some(tag.as_str()));
                }
                return true;
            }
        }
        for field in ["tcp_profile", "tcp_fragment"] {
            if norm.contains(&format!("json: unknown field \"{field}\""))
                || norm.contains(&format!("unknown field `{field}`"))
            {
                for array_key in ["outbounds", "endpoints"] {
                    if let Some(arr) = cfg_val.get_mut(array_key).and_then(Value::as_array_mut) {
                        for item in arr {
                            if let Some(map) = item.as_object_mut()
                                && map.remove(field).is_some()
                            {
                                changed = true;
                            }
                        }
                    }
                }
            }
        }
        if !changed
            && let Some(field) = Self::extract_unknown_field_name(&norm)
            && !matches!(
                field.as_str(),
                "type" | "tag" | "outbounds" | "servers" | "rules" | "inbounds" | "route" | "dns"
            )
        {
            if field == "reject_unresolved_direct" {
                if let Some(rules) = cfg_val
                    .pointer_mut("/route/rules")
                    .and_then(Value::as_array_mut)
                {
                    for item in rules {
                        if let Some(map) = item.as_object_mut()
                            && map.remove("reject_unresolved_direct").is_some()
                        {
                            changed = true;
                        }
                    }
                }
                if changed {
                    return true;
                }
            }
            if matches!(field.as_str(), "ip_is_local" | "source_ip_is_local") {
                if let Some(rules) = cfg_val
                    .pointer_mut("/route/rules")
                    .and_then(Value::as_array_mut)
                {
                    let before_len = rules.len();
                    rules.retain_mut(|item| {
                        let Some(map) = item.as_object_mut() else {
                            return true;
                        };
                        if map.contains_key(&field) {
                            changed = true;
                            if Self::rule_obj_has_matcher_besides(map, &field) {
                                map.remove(&field);
                                true
                            } else {
                                false
                            }
                        } else {
                            true
                        }
                    });
                    if rules.len() != before_len {
                        changed = true;
                    }
                }
                if changed {
                    return true;
                }
            }
            for array_key in ["outbounds", "endpoints", "inbounds"] {
                if let Some(idx) = Self::extract_bracket_index(&norm, array_key)
                    && let Some(map) = cfg_val
                        .pointer_mut(&format!("/{array_key}/{idx}"))
                        .and_then(Value::as_object_mut)
                    && map.remove(&field).is_some()
                {
                    return true;
                }
            }
            if norm.contains("dns.servers")
                && let Some(idx) = Self::extract_bracket_index(&norm, "servers")
                && let Some(map) = cfg_val
                    .pointer_mut(&format!("/dns/servers/{idx}"))
                    .and_then(Value::as_object_mut)
                && map.remove(&field).is_some()
            {
                return true;
            }
            if norm.contains("route.rules")
                && let Some(idx) = Self::extract_bracket_index(&norm, "rules")
                && let Some(map) = cfg_val
                    .pointer_mut(&format!("/route/rules/{idx}"))
                    .and_then(Value::as_object_mut)
                && map.contains_key(&field)
                && Self::rule_obj_has_matcher_besides(map, &field)
                && map.remove(&field).is_some()
            {
                return true;
            }
            if norm.contains("dns.rules")
                && let Some(idx) = Self::extract_bracket_index(&norm, "rules")
                && let Some(map) = cfg_val
                    .pointer_mut(&format!("/dns/rules/{idx}"))
                    .and_then(Value::as_object_mut)
                && map.contains_key(&field)
                && Self::rule_obj_has_matcher_besides(map, &field)
                && map.remove(&field).is_some()
            {
                return true;
            }
        }
        changed
    }

    fn resolve_section_id_for_tag(
        tag: &str,
        cfg: &Value,
        store: &crate::store::RouterStoreData,
    ) -> Option<String> {
        if let Some(sec_id) = Self::extract_section_id_from_tag(tag)
            && (store.sections.iter().any(|s| s.id == sec_id) || tag.starts_with("sec-"))
        {
            return Some(sec_id);
        }
        if let Some(obs) = cfg.get("outbounds").and_then(Value::as_array) {
            for ob in obs {
                let Some(group_tag) = ob.get("tag").and_then(Value::as_str) else {
                    continue;
                };
                if ob
                    .get("outbounds")
                    .and_then(Value::as_array)
                    .is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some(tag)))
                    && let Some(sec_id) = Self::extract_section_id_from_tag(group_tag)
                {
                    return Some(sec_id);
                }
            }
        }
        if let Some(rules) = cfg.pointer("/route/rules").and_then(Value::as_array) {
            for rule in rules {
                if (rule.get("outbound").and_then(Value::as_str) == Some(tag)
                    || rule
                        .get("inbound")
                        .and_then(Value::as_array)
                        .is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some(tag))))
                    && let Some(out_tag) = rule.get("outbound").and_then(Value::as_str)
                    && let Some(sec_id) = Self::extract_section_id_from_tag(out_tag)
                {
                    return Some(sec_id);
                }
            }
        }
        for src in &store.outbound_sources {
            let prefix = format!("src-{}-", src.id);
            if (tag == format!("src-{}", src.id) || tag.starts_with(&prefix))
                && let Some(sec) = store
                    .sections
                    .iter()
                    .find(|s| s.outbound_source_refs.iter().any(|id| id == &src.id))
            {
                return Some(sec.id.clone());
            }
        }
        Self::extract_section_id_from_tag(tag)
    }

    fn section_label(store: &crate::store::RouterStoreData, sec_id: &str) -> String {
        store
            .sections
            .iter()
            .find(|s| s.id == sec_id)
            .map(|s| {
                let n = s.label.trim();
                if n.is_empty() {
                    format!("Секция '{}'", s.id)
                } else {
                    format!("Секция '{n}' ({})", s.id)
                }
            })
            .unwrap_or_else(|| format!("Секция '{sec_id}'"))
    }

    /// Map a `tachyon-core` validation or runtime error back to an entity key for UI diagnostics.
    pub fn attribute_error_to_store_entity(
        reason: &str,
        cfg: &Value,
        store: &crate::store::RouterStoreData,
    ) -> (String, String) {
        let norm = Self::normalize_unknown_field_reason(reason);
        let lower = norm.to_ascii_lowercase();

        if lower.contains("config: dns")
            || lower.contains("dns.servers")
            || lower.contains("dns.rules")
        {
            return ("_dns".to_string(), "Настройки DNS".to_string());
        }
        if let Some(idx) = Self::extract_bracket_index(&norm, "outbounds")
            .or_else(|| Self::extract_bracket_index(&norm, "outbound"))
            && let Some(tag) = cfg
                .pointer(&format!("/outbounds/{idx}/tag"))
                .and_then(Value::as_str)
        {
            if let Some(sec_id) = Self::resolve_section_id_for_tag(tag, cfg, store) {
                return (sec_id.clone(), Self::section_label(store, &sec_id));
            }
            return (format!("outbound:{tag}"), format!("Исходящий узел '{tag}'"));
        }
        if let Some(idx) = Self::extract_bracket_index(&norm, "endpoints")
            .or_else(|| Self::extract_bracket_index(&norm, "endpoint"))
            && let Some(tag) = cfg
                .pointer(&format!("/endpoints/{idx}/tag"))
                .and_then(Value::as_str)
        {
            if let Some(sec_id) = Self::resolve_section_id_for_tag(tag, cfg, store) {
                return (sec_id.clone(), Self::section_label(store, &sec_id));
            }
            return (format!("server:{tag}"), format!("Endpoint '{tag}'"));
        }
        if let Some(idx) = Self::extract_bracket_index(&norm, "inbounds")
            .or_else(|| Self::extract_bracket_index(&norm, "inbound"))
            && let Some(tag) = cfg
                .pointer(&format!("/inbounds/{idx}/tag"))
                .and_then(Value::as_str)
        {
            if matches!(tag, "tproxy-in" | "tun-in" | "mixed-in" | "dns-in") {
                return (
                    "_settings".to_string(),
                    format!("Базовые сетевые настройки ({tag})"),
                );
            }
            if let Some(sec_id) = Self::resolve_section_id_for_tag(tag, cfg, store) {
                return (sec_id.clone(), Self::section_label(store, &sec_id));
            }
            return ("_servers".to_string(), format!("Входящий сервер '{tag}'"));
        }
        if Self::extract_bracket_index(&norm, "rule_set").is_some()
            || lower.contains("rule_set")
            || lower.contains("rule-set")
        {
            return (
                "_rules".to_string(),
                "Списки правил маршрутизации".to_string(),
            );
        }
        if let Some(idx) = Self::extract_bracket_index(&norm, "route.rules")
            .or_else(|| Self::extract_bracket_index(&norm, "rules"))
        {
            if let Some(out_tag) = cfg
                .pointer(&format!("/route/rules/{idx}/outbound"))
                .and_then(Value::as_str)
                && let Some(sec_id) = Self::resolve_section_id_for_tag(out_tag, cfg, store)
            {
                return (sec_id.clone(), Self::section_label(store, &sec_id));
            }
            return ("_rules".to_string(), "Правила маршрутизации".to_string());
        }
        for ptr in ["/outbounds", "/endpoints", "/inbounds"] {
            if let Some(items) = cfg.pointer(ptr).and_then(Value::as_array) {
                for item in items {
                    let Some(tag) = item.get("tag").and_then(Value::as_str) else {
                        continue;
                    };
                    if matches!(tag, "direct" | "block" | "tproxy-in" | "tun-in" | "dns-in") {
                        continue;
                    }
                    if norm.contains(tag) {
                        if let Some(sec_id) = Self::resolve_section_id_for_tag(tag, cfg, store) {
                            return (sec_id.clone(), Self::section_label(store, &sec_id));
                        }
                        return ("_settings".to_string(), format!("Элемент '{tag}'"));
                    }
                }
            }
        }
        if lower.contains("experimental") || lower.contains("clash_api") || lower.contains("cache")
        {
            return (
                "_settings".to_string(),
                "Системные настройки ядра".to_string(),
            );
        }
        if lower.contains("route") {
            return ("_rules".to_string(), "Правила маршрутизации".to_string());
        }
        (
            "_core_runtime".to_string(),
            "Запуск ядра tachyon-core".to_string(),
        )
    }

    fn strip_outbound_tag_and_repair_refs(cfg: &mut Value, target_tag: &str) -> bool {
        if target_tag.is_empty() || matches!(target_tag, "direct" | "block") {
            return false;
        }
        let mut changed = false;
        let mut removed_tags: HashSet<String> = HashSet::new();
        let mut pending: Vec<String> = vec![target_tag.to_string()];

        while let Some(cur_tag) = pending.pop() {
            if matches!(cur_tag.as_str(), "direct" | "block")
                || !removed_tags.insert(cur_tag.clone())
            {
                continue;
            }
            if let Some(obs) = cfg.get_mut("outbounds").and_then(Value::as_array_mut) {
                let before = obs.len();
                obs.retain(|o| o.get("tag").and_then(Value::as_str) != Some(cur_tag.as_str()));
                if obs.len() != before {
                    changed = true;
                }
            }
            if let Some(eps) = cfg.get_mut("endpoints").and_then(Value::as_array_mut) {
                let before = eps.len();
                eps.retain(|e| e.get("tag").and_then(Value::as_str) != Some(cur_tag.as_str()));
                if eps.len() != before {
                    changed = true;
                }
            }
            let mut emptied_groups: Vec<String> = Vec::new();
            if let Some(obs) = cfg.get_mut("outbounds").and_then(Value::as_array_mut) {
                for ob in obs.iter_mut() {
                    let Some(map) = ob.as_object_mut() else {
                        continue;
                    };
                    let (first_remaining, became_empty, arr_changed) = {
                        let Some(arr) = map.get_mut("outbounds").and_then(Value::as_array_mut)
                        else {
                            continue;
                        };
                        let before = arr.len();
                        arr.retain(|v| v.as_str() != Some(cur_tag.as_str()));
                        let first = arr.first().and_then(Value::as_str).map(str::to_string);
                        (first, arr.is_empty(), arr.len() != before)
                    };
                    if arr_changed {
                        changed = true;
                    }
                    if map.get("default").and_then(Value::as_str) == Some(cur_tag.as_str()) {
                        if let Some(first) = first_remaining {
                            map.insert("default".into(), json!(first));
                        } else {
                            map.remove("default");
                        }
                    }
                    if became_empty && let Some(gtag) = map.get("tag").and_then(Value::as_str) {
                        emptied_groups.push(gtag.to_string());
                    }
                }
                if !emptied_groups.is_empty() {
                    obs.retain(|o| {
                        o.get("tag")
                            .and_then(Value::as_str)
                            .is_none_or(|t| !emptied_groups.iter().any(|g| g == t))
                    });
                    changed = true;
                }
            }
            pending.extend(emptied_groups);
        }

        if let Some(dns_servers) = cfg
            .pointer_mut("/dns/servers")
            .and_then(Value::as_array_mut)
        {
            for srv in dns_servers.iter_mut() {
                if let Some(map) = srv.as_object_mut()
                    && map
                        .get("detour")
                        .and_then(Value::as_str)
                        .is_some_and(|d| removed_tags.contains(d))
                {
                    map.insert("detour".into(), json!("direct"));
                    changed = true;
                }
            }
        }
        if let Some(rules) = cfg
            .pointer_mut("/route/rules")
            .and_then(Value::as_array_mut)
        {
            let before = rules.len();
            rules.retain(|r| {
                r.get("outbound")
                    .and_then(Value::as_str)
                    .is_none_or(|o| !removed_tags.contains(o))
            });
            if rules.len() != before {
                changed = true;
            }
        }
        changed
    }

    fn apply_safe_udp_dns_block(cfg: &mut Value) -> bool {
        let desired = json!({
            "servers": [
                {
                    "type": "udp",
                    "tag": "dns-bootstrap",
                    "server": "77.88.8.8",
                    "server_port": 53,
                    "detour": "direct"
                },
                {
                    "type": "udp",
                    "tag": "dns-remote-1",
                    "server": "1.1.1.1",
                    "server_port": 53,
                    "detour": "direct"
                },
                {
                    "type": "group",
                    "tag": "dns-remote",
                    "mode": "stable",
                    "error_ttl": "30s",
                    "timeout": "8s",
                    "servers": ["dns-remote-1", "dns-bootstrap"]
                }
            ],
            "rules": [],
            "final": "dns-remote",
            "strategy": "prefer_ipv4",
            "reverse_mapping": true
        });
        let changed = cfg.get("dns") != Some(&desired);
        if let Some(map) = cfg.as_object_mut() {
            map.insert("dns".into(), desired);
            if let Some(route_map) = map.get_mut("route").and_then(Value::as_object_mut) {
                route_map.insert("default_domain_resolver".into(), json!("dns-remote"));
            }
        }
        changed
    }

    fn strip_broken_entity_from_cfg(cfg: &mut Value, reason: &str) -> bool {
        let norm = Self::normalize_unknown_field_reason(reason);
        let lower = norm.to_ascii_lowercase();

        if lower.contains("config: dns")
            || lower.contains("dns.servers")
            || lower.contains("dns.rules")
        {
            if lower.contains("dns.rules")
                && let Some(idx) = Self::extract_bracket_index(&norm, "rules")
                && let Some(rules) = cfg.pointer_mut("/dns/rules").and_then(Value::as_array_mut)
                && idx < rules.len()
            {
                rules.remove(idx);
                return true;
            }
            return Self::apply_safe_udp_dns_block(cfg);
        }

        if let Some(idx) = Self::extract_bracket_index(&norm, "outbounds")
            .or_else(|| Self::extract_bracket_index(&norm, "outbound"))
            && let Some(tag) = cfg
                .pointer(&format!("/outbounds/{idx}/tag"))
                .and_then(Value::as_str)
                .map(ToString::to_string)
            && Self::strip_outbound_tag_and_repair_refs(cfg, &tag)
        {
            return true;
        }

        if let Some(idx) = Self::extract_bracket_index(&norm, "endpoints")
            .or_else(|| Self::extract_bracket_index(&norm, "endpoint"))
            && let Some(tag) = cfg
                .pointer(&format!("/endpoints/{idx}/tag"))
                .and_then(Value::as_str)
                .map(ToString::to_string)
            && Self::strip_outbound_tag_and_repair_refs(cfg, &tag)
        {
            return true;
        }

        if let Some(idx) = Self::extract_bracket_index(&norm, "inbounds")
            .or_else(|| Self::extract_bracket_index(&norm, "inbound"))
            && let Some(tag) = cfg
                .pointer(&format!("/inbounds/{idx}/tag"))
                .and_then(Value::as_str)
                .map(ToString::to_string)
            && !matches!(tag.as_str(), "tproxy-in" | "tun-in" | "mixed-in" | "dns-in")
            && let Some(inbs) = cfg.get_mut("inbounds").and_then(Value::as_array_mut)
        {
            inbs.remove(idx);
            if let Some(rules) = cfg
                .pointer_mut("/route/rules")
                .and_then(Value::as_array_mut)
            {
                rules.retain(|r| {
                    !r.get("inbound")
                        .and_then(Value::as_array)
                        .is_some_and(|arr| arr.iter().all(|v| v.as_str() == Some(tag.as_str())))
                });
            }
            return true;
        }

        if let Some(idx) = Self::extract_bracket_index(&norm, "rule_set")
            && let Some(rs_tag) = cfg
                .pointer(&format!("/route/rule_set/{idx}/tag"))
                .and_then(Value::as_str)
                .map(ToString::to_string)
            && let Some(rs_obj) = cfg
                .pointer_mut(&format!("/route/rule_set/{idx}"))
                .and_then(Value::as_object_mut)
        {
            let fallback_json = Self::write_empty_ruleset_stub(&rs_tag, None);
            rs_obj.remove("url");
            rs_obj.remove("download_detour");
            rs_obj.remove("http_client");
            rs_obj.remove("update_interval");
            rs_obj.remove("delta_update");
            rs_obj.remove("initial_path");
            rs_obj.remove("mmap");
            rs_obj.remove("cache_interval");
            rs_obj.remove("cache_file");
            rs_obj.remove("mode");
            rs_obj.insert("type".into(), json!("local"));
            rs_obj.insert("format".into(), json!("source"));
            rs_obj.insert("path".into(), json!(fallback_json.to_string_lossy()));
            return true;
        }

        if let Some(idx) = Self::extract_bracket_index(&norm, "route.rules")
            .or_else(|| Self::extract_bracket_index(&norm, "rules"))
            && let Some(rules) = cfg
                .pointer_mut("/route/rules")
                .and_then(Value::as_array_mut)
            && idx < rules.len()
        {
            rules.remove(idx);
            return true;
        }

        let found_tag = ["/outbounds", "/endpoints"]
            .iter()
            .filter_map(|ptr| cfg.pointer(ptr).and_then(Value::as_array))
            .flatten()
            .filter_map(|item| item.get("tag").and_then(Value::as_str))
            .filter(|tag| !matches!(*tag, "direct" | "block") && norm.contains(*tag))
            .max_by_key(|tag| tag.len())
            .map(ToString::to_string);
        if let Some(tag) = found_tag
            && Self::strip_outbound_tag_and_repair_refs(cfg, &tag)
        {
            return true;
        }
        false
    }

    fn section_still_has_active_route(cfg: &Value, sec_id: &str) -> bool {
        let candidate_tags = [
            format!("sec-{sec_id}-out"),
            format!("sel-{sec_id}"),
            format!("sec-{sec_id}"),
        ];
        let exact_bal = format!("bal-{sec_id}");
        let bal_prefix = format!("bal-{sec_id}-");
        let matches_section_tag = |tag: &str| {
            candidate_tags.iter().any(|c| c == tag)
                || tag == exact_bal
                || tag.starts_with(&bal_prefix)
        };
        let has_group = cfg
            .get("outbounds")
            .and_then(Value::as_array)
            .is_some_and(|obs| {
                obs.iter().any(|ob| {
                    let tag = ob.get("tag").and_then(Value::as_str).unwrap_or("");
                    matches_section_tag(tag)
                        && ob
                            .get("outbounds")
                            .and_then(Value::as_array)
                            .is_some_and(|m| !m.is_empty())
                })
            });
        let has_rule = cfg
            .pointer("/route/rules")
            .and_then(Value::as_array)
            .is_some_and(|rules| {
                rules.iter().any(|r| {
                    r.get("outbound")
                        .and_then(Value::as_str)
                        .is_some_and(matches_section_tag)
                })
            })
            || cfg
                .pointer("/route/final")
                .and_then(Value::as_str)
                .is_some_and(matches_section_tag);
        has_group && has_rule
    }

    fn apply_quarantine_failure_step(
        store_snapshot: &crate::store::RouterStoreData,
        cfg: &mut Value,
        quarantined: &mut BTreeMap<String, String>,
        reason: &str,
    ) -> bool {
        if Self::strip_optional_unknown_fields(cfg, reason) {
            return true;
        }
        let (key, label) = Self::attribute_error_to_store_entity(reason, cfg, store_snapshot);
        let pretty = Self::format_fault_reason(reason);
        let entry_msg = format!("{label} не загружена: {pretty}");
        let stripped = Self::strip_broken_entity_from_cfg(cfg, reason);
        let sec_survived = stripped
            && !key.starts_with('_')
            && !key.starts_with("outbound:")
            && !key.starts_with("server:")
            && Self::section_still_has_active_route(cfg, &key);
        if sec_survived {
            eprintln!(
                "[tachyon] {label}: пропущен проблемный узел ({pretty}); секция остаётся активной"
            );
            return true;
        }
        quarantined
            .entry(key)
            .and_modify(|prev| {
                if !prev.contains(pretty.as_str()) {
                    prev.push_str("; ");
                    prev.push_str(&entry_msg);
                }
            })
            .or_insert(entry_msg);
        stripped
    }

    fn finalize_safe_minimal_fallback(
        store_snapshot: &crate::store::RouterStoreData,
        failed_cfg: &Value,
        quarantined: &mut BTreeMap<String, String>,
        last_err: Option<String>,
    ) -> Value {
        let reason = last_err.unwrap_or_else(|| "конфигурация не прошла проверку".to_string());
        let (attr_key, attr_label) =
            Self::attribute_error_to_store_entity(&reason, failed_cfg, store_snapshot);
        let pretty = Self::format_fault_reason(&reason);
        quarantined.entry(attr_key).or_insert_with(|| {
            format!("{attr_label}: {pretty}. Активирован безопасный минимальный режим.")
        });
        quarantined.entry("_core_runtime".to_string()).or_insert_with(|| {
            format!(
                "Основная конфигурация не прошла проверку ядра ({pretty}). Запущен минимальный режим (DNS + direct), чтобы сохранить сеть."
            )
        });
        config_gen::compile_safe_minimal_core_config_with_wan6(
            store_snapshot,
            crate::store::detect_wan6_runtime_available(),
        )
    }

    pub fn quarantine_with_checker<F>(
        store_snapshot: &crate::store::RouterStoreData,
        initial_cfg: Value,
        mut quarantined: BTreeMap<String, String>,
        mut checker: F,
    ) -> (Value, BTreeMap<String, String>)
    where
        F: FnMut(&Value) -> Result<(), String>,
    {
        let mut cfg = initial_cfg;
        Self::sanitize_candidate_local_rulesets(&mut cfg);
        Self::sanitize_broken_custom_local_rulesets(&mut cfg, &mut quarantined);

        let mut last_err: Option<String> = None;
        for _ in 0..16 {
            match checker(&cfg) {
                Ok(()) => return (cfg, quarantined),
                Err(reason) => {
                    let can_continue = Self::apply_quarantine_failure_step(
                        store_snapshot,
                        &mut cfg,
                        &mut quarantined,
                        &reason,
                    );
                    last_err = Some(reason);
                    if !can_continue {
                        break;
                    }
                }
            }
        }

        if checker(&cfg).is_ok() {
            return (cfg, quarantined);
        }

        let safe_cfg =
            Self::finalize_safe_minimal_fallback(store_snapshot, &cfg, &mut quarantined, last_err);
        (safe_cfg, quarantined)
    }

    async fn run_core_check_with_ext_and_overlay(
        bin_path: &str,
        candidate_cfg: &Value,
        use_yaml: bool,
        overlay_path: Option<&str>,
    ) -> Result<(), String> {
        let overlay = overlay_path
            .map(str::trim)
            .filter(|p| !p.is_empty() && Path::new(p).exists());
        if use_yaml {
            let v1 = crate::yaml_codec::migrate_legacy_json_to_tachyon_v1(candidate_cfg);
            let yaml = crate::yaml_codec::to_yaml_string(&v1);
            let mut stdin_cmd = Command::new(bin_path);
            let mut args = vec!["check", "-c", "-"];
            if let Some(ov) = overlay {
                args.push("--overlay");
                args.push(ov);
            }
            stdin_cmd.args(&args);
            match Self::run_command_stdin_output_with_timeout(
                &mut stdin_cmd,
                Some(yaml.as_bytes()),
                Duration::from_secs(15),
            )
            .await
            {
                Ok(out) if out.status.success() => return Ok(()),
                Ok(out) => {
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    let stdout = String::from_utf8_lossy(&out.stdout);
                    let combined = format!("{}{}", stderr.trim(), stdout.trim());
                    // Fallback to temp file only if an older binary does not recognize `-c -`
                    let unsupported_stdin = combined.contains("read -:");
                    if !unsupported_stdin {
                        return Err(combined);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
                    return Err("tachyon-core check timed out after 15s".to_string());
                }
                Err(e) => return Err(format!("failed to invoke tachyon-core check: {e}")),
            }
        }

        static CHECK_CANDIDATE_SEQ: PortableAtomicU64 = PortableAtomicU64::new(0);
        struct CandidateFileGuard(PathBuf);
        impl Drop for CandidateFileGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }

        let seq = CHECK_CANDIDATE_SEQ.fetch_add(1, Ordering::Relaxed);
        let ext = if use_yaml { "yaml" } else { "json" };
        let check_dir = crate::store::runtime_state_dir().join("core-check");
        if let Ok(meta) = std::fs::symlink_metadata(&check_dir)
            && (meta.file_type().is_symlink() || !meta.is_dir())
        {
            return Err("core check runtime dir is a symlink or non-directory".to_string());
        }
        std::fs::create_dir_all(&check_dir)
            .map_err(|e| format!("failed to prepare check runtime dir: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&check_dir, std::fs::Permissions::from_mode(0o700));
        }
        let guard = CandidateFileGuard(check_dir.join(format!(
            "tachyon-core-candidate-{}-{seq}.{ext}",
            std::process::id()
        )));
        Self::write_core_runtime_config_if_changed(&guard.0, candidate_cfg)
            .map_err(|e| format!("failed to write check candidate: {e}"))?;
        let mut cmd = Command::new(bin_path);
        let cfg_arg = guard.0.to_string_lossy().into_owned();
        let mut args = vec!["check", "-c", cfg_arg.as_str()];
        if let Some(ov) = overlay {
            args.push("--overlay");
            args.push(ov);
        }
        cmd.args(&args);
        match Self::run_command_output_with_timeout(&mut cmd, Duration::from_secs(15)).await {
            Ok(out) if out.status.success() => Ok(()),
            Ok(out) => {
                let stderr = String::from_utf8_lossy(&out.stderr);
                let stdout = String::from_utf8_lossy(&out.stdout);
                Err(format!("{}{}", stderr.trim(), stdout.trim()))
            }
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
                Err("tachyon-core check timed out after 15s".to_string())
            }
            Err(e) => Err(format!("failed to invoke tachyon-core check: {e}")),
        }
    }

    pub(crate) async fn run_core_check_on_value(
        bin_path: &str,
        candidate_cfg: &Value,
    ) -> Result<(), String> {
        Self::run_core_check_with_ext_and_overlay(bin_path, candidate_cfg, false, None).await
    }

    pub(crate) async fn run_core_check_on_yaml_value(
        bin_path: &str,
        candidate_cfg: &Value,
    ) -> Result<(), String> {
        Self::run_core_check_with_ext_and_overlay(bin_path, candidate_cfg, true, None).await
    }

    #[inline(never)]
    async fn compile_or_safe_minimal_with_wan6(
        &self,
        store_snapshot: &crate::store::RouterStoreData,
        wan6_available: Option<bool>,
    ) -> (Value, BTreeMap<String, String>) {
        #[cfg(feature = "adguard-hosts")]
        crate::adguard_hosts::ensure_adguard_trs_compiled_in(
            &crate::store::runtime_state_dir(),
            self,
        )
        .await;
        let effective_wan6 =
            wan6_available.unwrap_or_else(crate::store::detect_wan6_runtime_available);
        let mut seed_errors = BTreeMap::new();
        match config_gen::compile_core_config_with_wan6(store_snapshot, effective_wan6) {
            Ok(v) => (v, seed_errors),
            Err(e) => {
                let pretty = Self::format_fault_reason(&format!("{e:#}"));
                let msg = format!(
                    "Ошибка компиляции конфигурации ({pretty}). Активирован минимальный режим (DNS + direct)."
                );
                self.state
                    .live
                    .write()
                    .await
                    .push_event("warn", "core_mgr", &msg);
                seed_errors.insert("_core_runtime".to_string(), msg);
                (
                    config_gen::compile_safe_minimal_core_config_with_wan6(
                        store_snapshot,
                        effective_wan6,
                    ),
                    seed_errors,
                )
            }
        }
    }

    pub(crate) fn read_total_ram_kb() -> Option<u64> {
        let content = std::fs::read_to_string("/proc/meminfo").ok()?;
        for line in content.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                let kb = rest.split_whitespace().next()?.parse::<u64>().ok()?;
                if kb > 0 {
                    return Some(kb);
                }
            }
        }
        None
    }

    /// Resolve effective `TACHYON_MEMLIMIT_MB` (MiB): explicit setting wins; otherwise auto-cap routers (< 640 MiB).
    pub(crate) fn effective_core_memory_limit_mb(
        configured_mb: u32,
        total_ram_kb: Option<u64>,
    ) -> u32 {
        if configured_mb > 0 {
            return configured_mb;
        }
        match total_ram_kb {
            Some(kb) if kb > 0 && kb < 320 * 1024 => ((kb / 1024) / 2).clamp(64, 160) as u32,
            Some(kb) if kb < 640 * 1024 => ((kb / 1024) * 28 / 100).clamp(112, 144) as u32,
            _ => 0,
        }
    }

    /// Resolve `TACHYON_WORKERS` override: force `1` on `light` builds or <=64 MiB RAM devices.
    pub(crate) fn effective_core_workers(
        is_light_edition: bool,
        total_ram_kb: Option<u64>,
    ) -> Option<u8> {
        if is_light_edition {
            return Some(1);
        }
        if let Some(kb) = total_ram_kb
            && kb > 0
            && kb <= 72 * 1024
        {
            return Some(1);
        }
        None
    }

    fn configure_core_spawn_command(cmd: &mut Command, daemon_mode: bool, memory_limit_mb: u32) {
        cmd.stdin(Stdio::null());
        let total_ram_kb = Self::read_total_ram_kb();
        let effective_limit_mb =
            Self::effective_core_memory_limit_mb(memory_limit_mb, total_ram_kb);
        if effective_limit_mb > 0 {
            cmd.env("TACHYON_MEMLIMIT_MB", effective_limit_mb.to_string());
        }
        let is_light = cfg!(feature = "light") || crate::store::TACHYON_EDITION == "light";
        if std::env::var_os("TACHYON_WORKERS").is_none()
            && let Some(workers) = Self::effective_core_workers(is_light, total_ram_kb)
        {
            cmd.env("TACHYON_WORKERS", workers.to_string());
        }
        if std::env::var_os("TACHYON_SOFT_START").is_none() {
            cmd.env("TACHYON_SOFT_START", "1");
        }
        if daemon_mode {
            cmd.stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);
        } else {
            // Standalone CLI `start`/`reload` must never kill or SIGPIPE tachyon-core on exit.
            cmd.stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(false);
            #[cfg(unix)]
            cmd.process_group(0);
        }
    }

    async fn spawn_and_verify_core(
        bin_path: &str,
        cfg_path: &Path,
        memory_limit_mb: u32,
        overlay_path: Option<&str>,
    ) -> Result<Child, String> {
        let mut cmd = Command::new(bin_path);
        let cfg_str = cfg_path.to_string_lossy().into_owned();
        let mut args = vec!["run", "-c", cfg_str.as_str()];
        if let Some(ov) = overlay_path
            .map(str::trim)
            .filter(|p| !p.is_empty() && Path::new(p).exists())
        {
            args.push("--overlay");
            args.push(ov);
        }
        cmd.args(&args);
        Self::configure_core_spawn_command(
            &mut cmd,
            crate::ubus_bridge::is_daemon_mode(),
            memory_limit_mb,
        );

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("tachyon-core spawn failed: {e:#}"))?;

        for _ in 0..16 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if let Ok(Some(status)) = child.try_wait() {
                let mut early_err = String::new();
                if let Some(stderr) = child.stderr.take() {
                    let mut buf = Vec::with_capacity(1024);
                    let _ = tokio::time::timeout(
                        Duration::from_millis(200),
                        stderr.take(1024).read_to_end(&mut buf),
                    )
                    .await;
                    let s = String::from_utf8_lossy(&buf).trim().to_string();
                    if !s.is_empty() {
                        early_err = format!(": {s}");
                    }
                }
                return Err(format!(
                    "tachyon-core exited immediately with {status}{early_err}"
                ));
            }
        }
        Ok(child)
    }

    pub(crate) fn ensure_no_safe_minimal_downgrade(
        quarantined: &BTreeMap<String, String>,
        reject_safe_minimal: bool,
    ) -> anyhow::Result<()> {
        if reject_safe_minimal && let Some(detail) = quarantined.get("_core_runtime") {
            anyhow::bail!("config downgraded to safe_minimal during reload: {detail}");
        }
        Ok(())
    }

    /// Prepare a runnable `tachyon-core` config, isolating invalid entities instead of failing startup.
    #[inline(never)]
    async fn prepare_and_write_validated_core_config(
        &self,
        store_snapshot: &crate::store::RouterStoreData,
        initial_cfg: Value,
        seed_errors: BTreeMap<String, String>,
        reject_safe_minimal: bool,
        reject_on_check_timeout: bool,
    ) -> anyhow::Result<(PathBuf, Value, BTreeMap<String, String>)> {
        let state_dir = self
            .state
            .path
            .parent()
            .unwrap_or_else(|| Path::new("data"));
        let p_layout = crate::platform::paths();
        let is_tmp_staging = state_dir.to_string_lossy().starts_with("/tmp/tachyon-rs")
            && (p_layout.init_script.exists() || Path::new("/etc/init.d/tachyon").exists());

        let target_cfg_path =
            Self::effective_core_config_path_for(&self.state, &store_snapshot.settings);
        let use_yaml_candidate = crate::store::is_yaml_store_path(&target_cfg_path);
        let bin_path = self.resolve_bin_path().await;
        let run_binary_check = cfg!(target_os = "linux") && Path::new(&bin_path).exists();

        let (prepared_cfg, quarantined) = if run_binary_check {
            let mut cfg = initial_cfg;
            let mut quarantined = seed_errors;
            Self::sanitize_candidate_local_rulesets(&mut cfg);
            Self::sanitize_broken_custom_local_rulesets(&mut cfg, &mut quarantined);

            let mut last_err: Option<String> = None;
            let mut passed = false;
            let check_started = Instant::now();
            const QUARANTINE_CHECK_BUDGET: Duration = Duration::from_secs(25);
            for attempt in 0..16 {
                if attempt > 0 && check_started.elapsed() >= QUARANTINE_CHECK_BUDGET {
                    break;
                }
                let overlay_opt = (!store_snapshot.settings.core_overlay_path.trim().is_empty())
                    .then_some(store_snapshot.settings.core_overlay_path.as_str());
                let check_res = Self::run_core_check_with_ext_and_overlay(
                    &bin_path,
                    &cfg,
                    use_yaml_candidate,
                    overlay_opt,
                )
                .await;
                match check_res {
                    Ok(()) => {
                        passed = true;
                        break;
                    }
                    Err(reason) => {
                        let can_continue = Self::apply_quarantine_failure_step(
                            store_snapshot,
                            &mut cfg,
                            &mut quarantined,
                            &reason,
                        );
                        last_err = Some(reason);
                        if !can_continue {
                            break;
                        }
                    }
                }
            }
            if !passed {
                if reject_on_check_timeout
                    && last_err.as_deref().is_some_and(|e| e.contains("timed out"))
                {
                    let detail = last_err
                        .as_deref()
                        .unwrap_or("tachyon-core check timed out");
                    anyhow::bail!("config downgraded to safe_minimal during reload: {detail}");
                }
                cfg = Self::finalize_safe_minimal_fallback(
                    store_snapshot,
                    &cfg,
                    &mut quarantined,
                    last_err,
                );
            }
            (cfg, quarantined)
        } else {
            Self::quarantine_with_checker(store_snapshot, initial_cfg, seed_errors, |_| Ok(()))
        };

        Self::ensure_no_safe_minimal_downgrade(&quarantined, reject_safe_minimal)?;
        Self::write_section_errors(&quarantined);
        if !quarantined.is_empty() {
            let mut live = self.state.live.write().await;
            for (k, msg) in &quarantined {
                live.push_event(
                    "warn",
                    "core_mgr",
                    &format!("Изолирована проблемная настройка [{k}]: {msg}"),
                );
            }
        }

        if is_tmp_staging {
            let staging_cfg = if crate::store::is_yaml_store_path(&self.state.path) {
                self.state.path.clone()
            } else {
                state_dir.join("tachyon-core-config.json")
            };
            Self::write_core_runtime_config_if_changed(&staging_cfg, &prepared_cfg)?;
            if staging_cfg == self.state.path {
                self.state.refresh_disk_fingerprint();
            }
            return Ok((staging_cfg, prepared_cfg, quarantined));
        }

        let written_path = if Self::write_core_runtime_config_if_changed(
            &target_cfg_path,
            &prepared_cfg,
        )
        .is_ok()
        {
            target_cfg_path
        } else {
            let fallback = if crate::store::is_yaml_store_path(&self.state.path) {
                self.state.path.clone()
            } else {
                state_dir.join("tachyon-core-config.json")
            };
            Self::write_core_runtime_config_if_changed(&fallback, &prepared_cfg)?;
            fallback
        };
        if written_path == self.state.path {
            self.state.refresh_disk_fingerprint();
        }
        Ok((written_path, prepared_cfg, quarantined))
    }

    fn is_allowed_cache_path(path: &Path) -> bool {
        if path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return false;
        }
        let p_layout = crate::platform::paths();
        let allowed_roots = [
            "/tmp",
            "/var",
            "/etc/tachyon",
            "/etc/tachyon-core",
            "/usr/share/tachyon",
            "/usr/share/tachyon-core",
            "/opt",
            "/mnt",
            "/overlay",
        ];
        let has_posix_root = path.to_str().is_some_and(|s| s.starts_with('/'));
        let in_allowed_root = (path.is_absolute() || has_posix_root)
            && (allowed_roots.iter().any(|r| path.starts_with(r))
                || path.starts_with(&p_layout.data_dir)
                || path.starts_with(&p_layout.core_config_dir)
                || path.starts_with(&p_layout.share_dir)
                || path.starts_with(&p_layout.runtime_tmpfs_dir));
        #[cfg(test)]
        {
            in_allowed_root || path.starts_with(std::env::temp_dir())
        }
        #[cfg(not(test))]
        {
            in_allowed_root
        }
    }

    fn ensure_runtime_cache_dir(cache_path: &str) {
        let trimmed = cache_path.trim();
        if trimmed.is_empty() {
            return;
        }
        let dst = Path::new(trimmed);
        if !Self::is_allowed_cache_path(dst) {
            eprintln!("[tachyon] ignoring disallowed cache_path: {trimmed}");
            return;
        }
        if let Some(parent) = dst.parent()
            && !parent.as_os_str().is_empty()
        {
            let _ = std::fs::create_dir_all(parent);
        }
        if !dst.exists() {
            let p_layout = crate::platform::paths();
            let seed_candidates = [
                p_layout.core_config_dir.join("cache.db"),
                p_layout.share_dir.join("cache.db"),
                PathBuf::from("/etc/tachyon-core/cache.db"),
                PathBuf::from("/usr/share/tachyon-core/cache.db"),
            ];
            for src in &seed_candidates {
                if src.exists() {
                    let _ = std::fs::copy(src, dst);
                    break;
                }
            }
        }
    }

    #[cfg(not(feature = "server-inbounds"))]
    async fn ensure_server_tls_certs(&self, _store_snapshot: &crate::store::RouterStoreData) {}

    #[cfg(feature = "server-inbounds")]
    async fn ensure_server_tls_certs(&self, store_snapshot: &crate::store::RouterStoreData) {
        let bin_path = self.resolve_bin_path().await;
        for srv in &store_snapshot.servers {
            if !srv.enabled || !config_gen::server_requires_tls(srv) {
                continue;
            }
            let (cert_path, key_path) = config_gen::server_tls_cert_key_paths(srv);
            let cert_ok = std::fs::metadata(&cert_path)
                .map(|m| m.is_file() && m.len() > 0)
                .unwrap_or(false);
            let key_ok = std::fs::metadata(&key_path)
                .map(|m| m.is_file() && m.len() > 0)
                .unwrap_or(false);
            if cert_ok && key_ok {
                continue;
            }
            let sni = if !srv.tls_server_name.trim().is_empty() {
                srv.tls_server_name.trim()
            } else if !srv.public_host.trim().is_empty() {
                srv.public_host.trim()
            } else {
                "tachyon.internal"
            };
            match crypto_gen::generate_tls_keypair_files(
                Some(bin_path.as_str()),
                sni,
                Path::new(&cert_path),
                Path::new(&key_path),
            )
            .await
            {
                Ok(()) => {
                    self.state.live.write().await.push_event(
                        "info",
                        "core_mgr",
                        &format!(
                            "Generated TLS certificate pair for server '{}' ({})",
                            srv.id, cert_path
                        ),
                    );
                }
                Err(e) => {
                    eprintln!(
                        "[tachyon] ensure_server_tls_certs failed for '{}': {e:#}",
                        srv.id
                    );
                    self.state.live.write().await.push_event(
                        "warn",
                        "core_mgr",
                        &format!(
                            "Failed to generate TLS certificate pair for server '{}' ({cert_path}): {e:#}",
                            srv.id
                        ),
                    );
                }
            }
        }
    }

    /// Compile `/etc/tachyon-core/config.json`, apply network stack, and start `/usr/bin/tachyon-core`.
    pub async fn start(&self) -> anyhow::Result<()> {
        self.start_boxed().await
    }

    /// Cold-restart `/usr/bin/tachyon-core`, stopping the running process (fresh PID) and starting a new one.
    pub async fn restart(&self) -> anyhow::Result<()> {
        self.start_boxed().await
    }

    #[inline(never)]
    fn start_boxed(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send + '_>> {
        Box::pin(self.start_inner())
    }

    async fn start_inner(&self) -> anyhow::Result<()> {
        let guard = self.reload_lock.lock().await;
        self.set_manual_stop(false);
        // Adopt an externally changed selector selection while the old Core is
        // still alive, otherwise the restart regenerates the config from the
        // stale stored tag and reverts it.
        if self.state.live.read().await.core_running {
            boxed_fut(|| self.sync_active_selectors_from_runtime()).await;
        }
        #[cfg(feature = "monitoring-full")]
        boxed_fut(|| self.reconcile_temp_overrides_before_compile()).await;
        let store_snapshot = Box::new(self.state.data.read().await.clone());
        let veto = boxed_fut(|| net_stack::hold_kill_switch(&store_snapshot)).await;
        boxed_fut(|| self.stop_locked()).await;

        let cleanup_failed_start = |veto_active: bool, msg: String| {
            let state = Arc::clone(&self.state);
            Box::pin(async move {
                net_stack::teardown_network_stack_with_mode(veto_active).await;
                let mut live = state.live.write().await;
                live.core_running = false;
                live.core_pid = None;
                live.core_identity = None;
                live.nft_table_active = false;
                live.push_event("error", "core_mgr", &msg);
            })
        };

        let startup_wan6 = crate::store::probe_wan6_runtime_state();
        let startup_ipv6_state = crate::store::resolve_effective_ipv6_state(
            &store_snapshot.settings,
            startup_wan6.wan6_available,
        );
        Self::ensure_runtime_cache_dir(&store_snapshot.settings.cache_path);
        boxed_fut(|| self.ensure_server_tls_certs(&store_snapshot)).await;
        let _ =
            boxed_fut(|| crate::updater::sync_missing_remote_plain_lists(self, &store_snapshot))
                .await;
        let (cfg_val, seed_errors) = boxed_fut(|| {
            self.compile_or_safe_minimal_with_wan6(
                &store_snapshot,
                Some(startup_wan6.wan6_available),
            )
        })
        .await;
        let (cfg_path, mut prepared_cfg, mut quarantined) = match boxed_fut(|| {
            self.prepare_and_write_validated_core_config(
                &store_snapshot,
                cfg_val,
                seed_errors,
                false,
                false,
            )
        })
        .await
        {
            Ok(v) => v,
            Err(e) => {
                cleanup_failed_start(veto.is_some(), format!("config validation failed: {e:#}"))
                    .await;
                return Err(e);
            }
        };
        let mut reload_guard_opt = Some(guard);
        let mut safe_minimal_active = quarantined.contains_key("_core_runtime");
        if safe_minimal_active
            && self.state.live.read().await.lkg_observing
            && !self.auto_rollback_in_flight.load(Ordering::Acquire)
        {
            drop(reload_guard_opt.take());
            match boxed_fut(|| self.auto_rollback_to_working_config(
                "Конфиг приведён к минимальному режиму при старте; выполнен автооткат на рабочий конфиг",
                None,
            ))
            .await
            {
                Ok(true) => return Ok(()),
                Ok(false) => {
                    self.state.live.write().await.push_event(
                        "warn",
                        "core_mgr",
                        "Конфиг приведён к минимальному режиму при старте, автооткат не применился; продолжается запуск в безопасном режиме",
                    );
                }
                Err(rb_err) => {
                    self.state.live.write().await.push_event(
                        "warn",
                        "core_mgr",
                        &format!(
                            "Ошибка автоотката из безопасного режима ({rb_err:#}); продолжается запуск в безопасном режиме"
                        ),
                    );
                }
            }
            reload_guard_opt = Some(self.reload_lock.lock().await);
        }
        Self::invalidate_clash_cred_cache();

        let bin_path = self.resolve_bin_path().await;
        if !Path::new(&bin_path).exists() {
            let err = anyhow::anyhow!("tachyon-core binary not found at '{bin_path}'");
            cleanup_failed_start(veto.is_some(), err.to_string()).await;
            return Err(err);
        }

        let core_log_dir = if cfg!(target_os = "linux") {
            PathBuf::from("/tmp/tachyon-core")
        } else {
            self.state
                .path
                .parent()
                .unwrap_or_else(|| Path::new("data"))
                .join("logs")
        };
        let core_log_path = Self::rotate_core_log_on_start(&core_log_dir);
        let mem_limit = store_snapshot.settings.memory_limit_mb;
        let overlay_path = (!store_snapshot.settings.core_overlay_path.trim().is_empty())
            .then_some(store_snapshot.settings.core_overlay_path.as_str());
        let mut child = match boxed_fut(|| {
            Self::spawn_and_verify_core(&bin_path, &cfg_path, mem_limit, overlay_path)
        })
        .await
        {
            Ok(c) => c,
            Err(first_err) if !quarantined.contains_key("_core_runtime") => {
                let mut retried_child = None;
                let mut patched_cfg = prepared_cfg.clone();
                let mut last_runtime_err = first_err.clone();
                for _attempt in 0..4 {
                    if !Self::apply_quarantine_failure_step(
                        &store_snapshot,
                        &mut patched_cfg,
                        &mut quarantined,
                        &last_runtime_err,
                    ) {
                        break;
                    }
                    let _ = Self::write_core_runtime_config_if_changed(&cfg_path, &patched_cfg);
                    if cfg_path == self.state.path {
                        self.state.refresh_disk_fingerprint();
                    }
                    Self::write_section_errors(&quarantined);
                    match boxed_fut(|| {
                        Self::spawn_and_verify_core(&bin_path, &cfg_path, mem_limit, overlay_path)
                    })
                    .await
                    {
                        Ok(c) => {
                            prepared_cfg = patched_cfg;
                            retried_child = Some(c);
                            break;
                        }
                        Err(next_err) => {
                            last_runtime_err = next_err;
                        }
                    }
                }
                if let Some(c) = retried_child {
                    c
                } else {
                    safe_minimal_active = true;
                    let (key, label) = Self::attribute_error_to_store_entity(
                        &last_runtime_err,
                        &prepared_cfg,
                        &store_snapshot,
                    );
                    let pretty = Self::format_fault_reason(&last_runtime_err);
                    quarantined.entry(key).or_insert_with(|| {
                        format!("{label}: сбой запуска ({pretty}). Включён безопасный режим.")
                    });
                    quarantined
                        .entry("_core_runtime".to_string())
                        .or_insert_with(|| {
                            format!(
                                "Ядро завершилось при запуске ({pretty}). Выполнен перезапуск в безопасном минимальном режиме (DNS + direct)."
                            )
                        });
                    Self::write_section_errors(&quarantined);
                    if self.state.live.read().await.lkg_observing
                        && !self.auto_rollback_in_flight.load(Ordering::Acquire)
                    {
                        drop(reload_guard_opt.take());
                        let early_reason = format!(
                            "Ранний сбой запуска tachyon-core ({pretty}); выполнен автооткат"
                        );
                        match boxed_fut(|| {
                            self.auto_rollback_to_working_config(&early_reason, None)
                        })
                        .await
                        {
                            Ok(true) => return Ok(()),
                            Ok(false) => {
                                self.state.live.write().await.push_event(
                                    "warn",
                                    "core_mgr",
                                    &format!(
                                        "Ранний сбой запуска tachyon-core ({pretty}); автооткат не применился, запуск в безопасном минимальном режиме"
                                    ),
                                );
                            }
                            Err(rb_err) => {
                                self.state.live.write().await.push_event(
                                    "warn",
                                    "core_mgr",
                                    &format!(
                                        "Ранний сбой запуска tachyon-core ({pretty}); ошибка автоотката ({rb_err:#}), запуск в безопасном минимальном режиме"
                                    ),
                                );
                            }
                        }
                        reload_guard_opt = Some(self.reload_lock.lock().await);
                    }
                    self.state.live.write().await.push_event(
                        "warn",
                        "core_mgr",
                        &format!(
                            "Ранний сбой запуска tachyon-core ({pretty}); повторный запуск в безопасном минимальном режиме"
                        ),
                    );
                    let safe_cfg = config_gen::compile_safe_minimal_core_config_with_wan6(
                        &store_snapshot,
                        startup_wan6.wan6_available,
                    );
                    if let Err(e) = Self::write_core_runtime_config_if_changed(&cfg_path, &safe_cfg)
                    {
                        cleanup_failed_start(
                            veto.is_some(),
                            format!("failed to write safe fallback config: {e:#}"),
                        )
                        .await;
                        return Err(e);
                    }
                    if cfg_path == self.state.path {
                        self.state.refresh_disk_fingerprint();
                    }
                    match boxed_fut(|| {
                        Self::spawn_and_verify_core(&bin_path, &cfg_path, mem_limit, overlay_path)
                    })
                    .await
                    {
                        Ok(c) => c,
                        Err(second_err) => {
                            cleanup_failed_start(veto.is_some(), second_err.clone()).await;
                            anyhow::bail!("{second_err}");
                        }
                    }
                }
            }
            Err(msg) => {
                cleanup_failed_start(veto.is_some(), msg.clone()).await;
                anyhow::bail!("{msg}");
            }
        };
        let _keep_reload_guard = reload_guard_opt;
        let pid = child.id().unwrap_or(0);
        let identity = sys_info::capture_process_identity(pid);

        let shared_log_writer = self.shared_log_writer_for(core_log_path);
        if let Some(stdout) = child.stdout.take() {
            let st = Arc::clone(&self.state);
            tokio::spawn(Self::drain_core_log_stream_to_writer(
                stdout,
                st,
                Some(Arc::clone(&shared_log_writer)),
            ));
        }
        if let Some(stderr) = child.stderr.take() {
            let st = Arc::clone(&self.state);
            tokio::spawn(Self::drain_core_log_stream_to_writer(
                stderr,
                st,
                Some(shared_log_writer),
            ));
        }

        *self.proc.lock().await = Some((child, Instant::now()));
        let net_res = if safe_minimal_active {
            boxed_fut(|| net_stack::apply_network_stack_safe_minimal(&store_snapshot)).await
        } else {
            boxed_fut(|| net_stack::apply_network_stack(&store_snapshot)).await
        };
        let post_net_wan6 = crate::store::probe_wan6_runtime_state();
        let applied_net_fp = if net_res.is_ok() {
            let fp = Self::compute_net_stack_fingerprint(
                &store_snapshot,
                safe_minimal_active,
                post_net_wan6.wan6_available,
            );
            *self.last_net_stack_fingerprint.lock().await = Some(fp.clone());
            Some(fp)
        } else {
            *self.last_net_stack_fingerprint.lock().await = None;
            None
        };
        let _ = boxed_fut(|| self.refresh_core_version()).await;
        let nft_ok = net_stack::check_nft_table_active().await;

        {
            let mut live = self.state.live.write().await;
            live.core_running = true;
            live.core_pid = Some(pid);
            live.core_identity = identity;
            live.nft_table_active = nft_ok;
            live.safe_minimal_active = safe_minimal_active;
            live.push_event(
                "info",
                "core_mgr",
                &format!("Started tachyon-core (PID {pid})"),
            );
            if let Err(ref e) = net_res {
                eprintln!("[tachyon] apply_network_stack failed: {e:#}");
                live.push_event(
                    "error",
                    "net_stack",
                    &format!("apply_network_stack failed: {e:#}"),
                );
            }
        }
        boxed_fut(|| self.restore_saved_selectors(&store_snapshot)).await;
        self.record_watchdog_applied_config(
            &store_snapshot,
            &prepared_cfg,
            &quarantined,
            startup_wan6.wan6_available,
        )
        .await;
        let post_ipv6_state = crate::store::resolve_effective_ipv6_state(
            &store_snapshot.settings,
            post_net_wan6.wan6_available,
        );
        let cfg_ipv6_matches =
            Self::core_config_ipv6_matches(&cfg_path, &store_snapshot, post_ipv6_state);
        if Self::should_resync_startup_ipv6(startup_ipv6_state, post_ipv6_state, cfg_ipv6_matches)
            && !self.is_manually_stopped()
        {
            self.state.live.write().await.push_event(
                "info",
                "core_mgr",
                &format!(
                    "IPv6 effective state changed during startup ({} -> {}); resynchronizing runtime",
                    startup_ipv6_state.as_str(),
                    post_ipv6_state.as_str(),
                ),
            );
            let (re_cfg_val, re_seed_errors) = boxed_fut(|| {
                self.compile_or_safe_minimal_with_wan6(
                    &store_snapshot,
                    Some(post_net_wan6.wan6_available),
                )
            })
            .await;
            if let Ok((re_cfg_path, re_prepared_cfg, re_quarantined)) = boxed_fut(|| {
                self.prepare_and_write_validated_core_config(
                    &store_snapshot,
                    re_cfg_val,
                    re_seed_errors,
                    false,
                    false,
                )
            })
            .await
            {
                let re_safe_minimal = re_quarantined.contains_key("_core_runtime");
                self.state.live.write().await.safe_minimal_active = re_safe_minimal;
                let desired_fp = Self::compute_net_stack_fingerprint(
                    &store_snapshot,
                    re_safe_minimal,
                    post_net_wan6.wan6_available,
                );
                if applied_net_fp.as_deref() != Some(desired_fp.as_str()) {
                    let re_net_res = if re_safe_minimal {
                        boxed_fut(|| net_stack::apply_network_stack_safe_minimal(&store_snapshot))
                            .await
                    } else {
                        boxed_fut(|| net_stack::apply_network_stack(&store_snapshot)).await
                    };
                    if re_net_res.is_ok() {
                        *self.last_net_stack_fingerprint.lock().await = Some(desired_fp);
                    }
                }
                let payload = json!({ "path": re_cfg_path, "payload": "" }).to_string();
                if boxed_fut(|| self.clash_request("PUT", "/configs?force=true", Some(&payload)))
                    .await
                    .is_ok()
                {
                    boxed_fut(|| self.restore_saved_selectors(&store_snapshot)).await;
                    self.record_watchdog_applied_config(
                        &store_snapshot,
                        &re_prepared_cfg,
                        &re_quarantined,
                        post_net_wan6.wan6_available,
                    )
                    .await;
                }
            }
        }
        Ok(())
    }

    pub(crate) fn should_resync_startup_ipv6(
        startup_ipv6_state: crate::store::EffectiveIpv6State,
        post_ipv6_state: crate::store::EffectiveIpv6State,
        cfg_matches: bool,
    ) -> bool {
        post_ipv6_state != startup_ipv6_state && !cfg_matches
    }

    fn compute_net_stack_fingerprint(
        store: &crate::store::RouterStoreData,
        safe_minimal_active: bool,
        wan6_available: bool,
    ) -> String {
        let mut hasher = Sha256::new();
        hasher.update(store.settings.proxy_mode.as_bytes());
        hasher.update([u8::from(safe_minimal_active), u8::from(wan6_available)]);
        hasher.update([
            u8::from(store.settings.tcp_bbr),
            u8::from(store.settings.smart_queue),
            u8::from(store.settings.dont_touch_dhcp),
            u8::from(store.settings.enable_yacd),
        ]);
        hasher.update(store.settings.tcp_profile.as_bytes());
        hasher.update(store.settings.sqm_interface.as_bytes());
        hasher.update(store.settings.sqm_upload_kbps.to_le_bytes());
        hasher.update(store.settings.sqm_download_kbps.to_le_bytes());
        let ruleset = net_stack::compile_nftables_ruleset_with_wan6(store, wan6_available, &[]);
        hasher.update(ruleset.as_bytes());
        format!("{:x}", hasher.finalize())
    }

    async fn record_watchdog_applied_config(
        &self,
        store_snapshot: &crate::store::RouterStoreData,
        prepared_cfg: &Value,
        _quarantined: &BTreeMap<String, String>,
        wan6_available: bool,
    ) {
        if _quarantined.contains_key("_core_runtime") {
            return;
        }
        let effective_cfg_path =
            Self::effective_core_config_path_for(&self.state, &store_snapshot.settings);
        let prepared_digest = if crate::store::is_yaml_store_path(&effective_cfg_path) {
            let v1 = crate::yaml_codec::migrate_legacy_json_to_tachyon_v1(prepared_cfg);
            crate::watchdog::compute_config_digest(&v1)
        } else {
            crate::watchdog::compute_config_digest(prepared_cfg)
        };
        let mut raw_desired_digest =
            crate::watchdog::compute_desired_digest_with_wan6(store_snapshot, wan6_available);
        if raw_desired_digest.is_empty() {
            raw_desired_digest = prepared_digest.clone();
        }
        if !raw_desired_digest.is_empty() {
            let store_gen = self.state.store_generation();
            {
                let mut wd = self.watchdog.lock().await;
                wd.record_applied_config_with_prepared(raw_desired_digest.clone(), prepared_digest);
                wd.cached_store_generation = store_gen;
                wd.cached_wan6_available = wan6_available;
                wd.cached_desired_digest = raw_desired_digest.clone();
            }
            let mut live = self.state.live.write().await;
            live.desired_config_digest = raw_desired_digest;
            live.config_drift = false;
        }
    }

    fn service_autostart_enabled_for(
        platform: crate::platform::PlatformKind,
        init_script: &Path,
        rc_d_dir: &Path,
    ) -> bool {
        if platform.is_entware() {
            let Ok(meta) = std::fs::metadata(init_script) else {
                return false;
            };
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                meta.is_file() && meta.permissions().mode() & 0o111 != 0
            }
            #[cfg(not(unix))]
            {
                meta.is_file()
            }
        } else {
            std::fs::read_dir(rc_d_dir).ok().is_some_and(|rd| {
                rd.flatten().any(|e| {
                    let name = e.file_name();
                    let s = name.to_string_lossy();
                    s.starts_with('S') && s.ends_with("tachyon") && !s.ends_with("tachyon-core")
                })
            })
        }
    }

    fn service_autostart_enabled() -> bool {
        if cfg!(not(target_os = "linux")) {
            return false;
        }
        Self::service_autostart_enabled_for(
            crate::platform::detect_platform(),
            &crate::platform::paths().init_script,
            Path::new("/etc/rc.d"),
        )
    }

    #[cfg(target_os = "linux")]
    fn is_pid_running_non_zombie(pid: u32) -> bool {
        let status_path = format!("/proc/{pid}/status");
        let Ok(status) = std::fs::read_to_string(&status_path) else {
            return false;
        };
        !status.lines().any(|line| {
            line.strip_prefix("State:")
                .map(str::trim_start)
                .is_some_and(|st| st.starts_with('Z') || st.starts_with('X'))
        })
    }

    #[cfg(target_os = "linux")]
    fn verify_external_tachyon_core_pid(
        pid: u32,
        expected_identity: Option<&sys_info::ProcessIdentity>,
    ) -> bool {
        if !Self::is_pid_running_non_zombie(pid) {
            return false;
        }
        if let Some(id) = expected_identity
            && id.pid == pid
        {
            return sys_info::verify_process_identity(id);
        }
        std::fs::read_to_string(format!("/proc/{pid}/comm"))
            .ok()
            .is_some_and(|comm| comm.trim() == "tachyon-core")
    }

    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn should_sigkill_verified_pid<F: FnOnce(u32) -> bool>(pid: u32, verify: F) -> bool {
        verify(pid)
    }

    pub async fn stop(&self) -> anyhow::Result<()> {
        Box::pin(self.stop_inner(true)).await
    }

    pub async fn stop_for_shutdown(&self) -> anyhow::Result<()> {
        Box::pin(self.stop_inner(false)).await
    }

    async fn stop_inner(&self, mark_manual_stop: bool) -> anyhow::Result<()> {
        let _guard = self.reload_lock.lock().await;
        #[cfg(feature = "warp-auto")]
        crate::warp_auto::cancel_all_active_scans();
        if mark_manual_stop {
            self.set_manual_stop(true);
        }
        let store_snapshot = Box::new(self.state.data.read().await.clone());
        let keep_fail_closed = if !Self::service_autostart_enabled() {
            net_stack::remove_kill_switch().await;
            false
        } else if mark_manual_stop || net_stack::direct_fallback_veto(&store_snapshot).is_some() {
            net_stack::hold_kill_switch(&store_snapshot).await.is_some()
        } else {
            net_stack::remove_kill_switch().await;
            false
        };
        self.stop_locked().await;
        net_stack::teardown_network_stack_with_mode(keep_fail_closed).await;
        let mut live = self.state.live.write().await;
        live.core_running = false;
        live.core_pid = None;
        live.core_identity = None;
        live.nft_table_active = false;
        live.safe_minimal_active = false;
        Ok(())
    }

    pub async fn force_kill_spawned_child_fast(&self) {
        if let Ok(mut guard) =
            tokio::time::timeout(Duration::from_millis(120), self.proc.lock()).await
            && let Some((mut child, _)) = guard.take()
        {
            let _ = child.start_kill();
            let _ = tokio::time::timeout(Duration::from_millis(200), child.wait()).await;
        }
    }

    async fn stop_locked(&self) {
        if let Some((mut child, _)) = self.proc.lock().await.take() {
            #[cfg(unix)]
            if let Some(child_pid) = child.id() {
                let _ = tokio::time::timeout(
                    Duration::from_secs(1),
                    Command::new("kill")
                        .args(["-TERM", &child_pid.to_string()])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .kill_on_drop(true)
                        .status(),
                )
                .await;
                if !matches!(
                    tokio::time::timeout(Duration::from_millis(700), child.wait()).await,
                    Ok(Ok(_))
                ) {
                    let _ = child.kill().await;
                    let _ = tokio::time::timeout(Duration::from_millis(600), child.wait()).await;
                }
            } else {
                let _ = child.kill().await;
                let _ = tokio::time::timeout(Duration::from_millis(600), child.wait()).await;
            }
            #[cfg(not(unix))]
            {
                let _ = child.kill().await;
                let _ = tokio::time::timeout(Duration::from_millis(600), child.wait()).await;
            }
        }
        #[cfg(target_os = "linux")]
        {
            // Also terminate any externally started or orphaned `tachyon-core` process
            // (e.g., adopted on daemon startup or stale pre-upgrade `(deleted)` binary)
            // so the new binary/config can bind `:1602`, `:53`, and `:9090` cleanly.
            let mut killed_pids = std::collections::HashSet::new();
            for _ in 0..4 {
                let target_info = {
                    let live = self.state.live.read().await;
                    live.core_pid
                        .filter(|p| {
                            !killed_pids.contains(p)
                                && Self::verify_external_tachyon_core_pid(
                                    *p,
                                    live.core_identity.as_ref(),
                                )
                        })
                        .map(|p| (p, live.core_identity.clone()))
                        .or_else(|| {
                            sys_info::find_running_process_by_name("tachyon-core")
                                .map(|(p, _)| p)
                                .filter(|p| {
                                    !killed_pids.contains(p) && Self::is_pid_running_non_zombie(*p)
                                })
                                .map(|p| (p, None))
                        })
                };
                let Some((ext_pid, target_identity)) = target_info else {
                    break;
                };
                killed_pids.insert(ext_pid);
                let _ = tokio::time::timeout(
                    Duration::from_secs(1),
                    Command::new("kill")
                        .args(["-TERM", &ext_pid.to_string()])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .kill_on_drop(true)
                        .status(),
                )
                .await;
                let mut exited = false;
                for _ in 0..7 {
                    if !Self::is_pid_running_non_zombie(ext_pid) {
                        exited = true;
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                if !exited
                    && Self::should_sigkill_verified_pid(ext_pid, |p| {
                        Self::verify_external_tachyon_core_pid(p, target_identity.as_ref())
                    })
                {
                    let _ = tokio::time::timeout(
                        Duration::from_secs(1),
                        Command::new("kill")
                            .args(["-KILL", &ext_pid.to_string()])
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .kill_on_drop(true)
                            .status(),
                    )
                    .await;
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
        }
        *self.prev_totals.lock().await = None;
        *self.last_net_stack_fingerprint.lock().await = None;
        Self::invalidate_clash_cred_cache();
        let _ = std::fs::remove_file(
            crate::store::runtime_state_dir()
                .join("ui-state")
                .join("clash-connections.json"),
        );
        let mut live = self.state.live.write().await;
        live.core_running = false;
        live.core_pid = None;
        live.core_identity = None;
        live.safe_minimal_active = false;
        live.core_uptime_secs = 0;
        live.core_rss_bytes = 0;
        live.total_up_bps = 0;
        live.total_down_bps = 0;
        live.total_up_bytes = 0;
        live.total_down_bytes = 0;
        live.active_connections = 0;
        live.dns_healthy = false;
        for dev in &mut live.lan_devices {
            dev.upload_bps = 0;
            dev.download_bps = 0;
            dev.active_sessions = 0;
        }
    }

    #[inline(never)]
    fn apply_or_reload_inner_boxed(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send + '_>> {
        Box::pin(self.apply_or_reload_inner())
    }

    async fn apply_or_reload_inner(&self) -> anyhow::Result<()> {
        let reload_guard = self.reload_lock.lock().await;
        let (is_running, core_pid) = {
            let live = self.state.live.read().await;
            (live.core_running, live.core_pid)
        };
        let exe_deleted = core_pid.is_some_and(|p| {
            std::fs::read_link(format!("/proc/{p}/exe"))
                .ok()
                .is_some_and(|dest| dest.to_string_lossy().ends_with(" (deleted)"))
        });
        if !is_running || exe_deleted {
            // Release reload_lock before calling start(), which acquires reload_lock itself.
            drop(reload_guard);
            return self.start_boxed().await;
        }
        // An external `PUT /proxies/sel-*` touches only the Core runtime: adopt
        // its current selection before recompiling so apply does not revert it.
        boxed_fut(|| self.sync_active_selectors_from_runtime()).await;
        #[cfg(feature = "monitoring-full")]
        boxed_fut(|| self.reconcile_temp_overrides_before_compile()).await;
        let store_snapshot = Box::new(self.state.data.read().await.clone());
        let reload_wan6 = crate::store::probe_wan6_runtime_state();
        boxed_fut(|| self.ensure_server_tls_certs(&store_snapshot)).await;
        let _ =
            boxed_fut(|| crate::updater::sync_missing_remote_plain_lists(self, &store_snapshot))
                .await;
        let (cfg_val, seed_errors) = boxed_fut(|| {
            self.compile_or_safe_minimal_with_wan6(
                &store_snapshot,
                Some(reload_wan6.wan6_available),
            )
        })
        .await;
        let reject_safe_minimal = self.state.live.read().await.lkg_observing
            && !self.auto_rollback_in_flight.load(Ordering::Acquire);
        let (cfg_path_buf, prepared_cfg, quarantined) = boxed_fut(|| {
            self.prepare_and_write_validated_core_config(
                &store_snapshot,
                cfg_val,
                seed_errors,
                reject_safe_minimal,
                true,
            )
        })
        .await?;
        let safe_minimal_active = quarantined.contains_key("_core_runtime");
        if safe_minimal_active && reject_safe_minimal {
            let detail = quarantined
                .get("_core_runtime")
                .map(String::as_str)
                .unwrap_or("unknown validation error");
            anyhow::bail!("config downgraded to safe_minimal during reload: {detail}");
        }
        Self::invalidate_clash_cred_cache();
        self.state.live.write().await.safe_minimal_active = safe_minimal_active;
        let cfg_path = cfg_path_buf.to_string_lossy().to_string();
        let desired_net_fp = Self::compute_net_stack_fingerprint(
            &store_snapshot,
            safe_minimal_active,
            reload_wan6.wan6_available,
        );
        let prev_net_fp = { self.last_net_stack_fingerprint.lock().await.clone() };
        let nft_already_ok = if prev_net_fp.as_deref() == Some(desired_net_fp.as_str()) {
            store_snapshot.settings.proxy_mode == "socks"
                || net_stack::check_nft_table_active().await
        } else {
            false
        };
        if !nft_already_ok {
            let net_res = if safe_minimal_active {
                boxed_fut(|| net_stack::apply_network_stack_safe_minimal(&store_snapshot)).await
            } else {
                boxed_fut(|| net_stack::apply_network_stack(&store_snapshot)).await
            };
            if let Err(e) = net_res {
                *self.last_net_stack_fingerprint.lock().await = None;
                eprintln!("[tachyon] apply_network_stack failed during reload: {e:#}");
                self.state.live.write().await.push_event(
                    "error",
                    "net_stack",
                    &format!("apply_network_stack failed: {e:#}"),
                );
            } else {
                *self.last_net_stack_fingerprint.lock().await = Some(desired_net_fp);
                self.state.live.write().await.nft_table_active =
                    net_stack::check_nft_table_active().await;
            }
        } else {
            self.state.live.write().await.nft_table_active = true;
        }
        let (prev_applied_digest, prev_desired_digest) = {
            let live = self.state.live.read().await;
            (
                live.applied_config_digest.clone(),
                live.desired_config_digest.clone(),
            )
        };
        let next_desired_digest = crate::watchdog::compute_config_digest(&prepared_cfg);
        let body = if crate::store::is_yaml_store_path(&cfg_path_buf) {
            let v1 = match crate::yaml_codec::compile_legacy_ir_to_tachyon_v1_with_overlay(
                &prepared_cfg,
                &store_snapshot.settings.core_overlay_path,
            ) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("[tachyon] overlay apply skipped during reload: {e:#}");
                    crate::yaml_codec::migrate_legacy_json_to_tachyon_v1(&prepared_cfg)
                }
            };
            let yaml_payload = crate::yaml_codec::to_yaml_string(&v1);
            json!({ "path": cfg_path, "payload": yaml_payload }).to_string()
        } else {
            let effective_payload_cfg = {
                let mut merged = prepared_cfg.clone();
                if let Err(e) = crate::yaml_codec::apply_overlay_file_to_value(
                    &mut merged,
                    &store_snapshot.settings.core_overlay_path,
                ) {
                    eprintln!("[tachyon] overlay apply skipped during reload: {e:#}");
                }
                merged
            };
            if !store_snapshot.settings.core_overlay_path.trim().is_empty() {
                json!({ "path": cfg_path, "config": effective_payload_cfg }).to_string()
            } else {
                json!({ "path": cfg_path }).to_string()
            }
        };
        match boxed_fut(|| self.plan_core_reload(&body)).await {
            Ok(plan) => {
                let plan_mode = plan.get("mode").and_then(Value::as_str).unwrap_or("");
                if plan_mode == "noop" {
                    self.record_watchdog_applied_config(
                        &store_snapshot,
                        &prepared_cfg,
                        &quarantined,
                        reload_wan6.wan6_available,
                    )
                    .await;
                    drop(reload_guard);
                    return Ok(());
                }
                if plan_mode == "restart_required" {
                    self.state.live.write().await.push_event(
                        "info",
                        "core_mgr",
                        "Reload plan requires core restart; performing clean restart",
                    );
                    drop(reload_guard);
                    return self.start_boxed().await;
                }
            }
            Err(e) if !e.to_string().contains("returned HTTP ") => {
                self.state.live.write().await.push_event(
                    "warn",
                    "core_mgr",
                    &format!(
                        "Hot-reload preflight unreachable ({e}); falling back to cold restart"
                    ),
                );
                // Release reload_lock before falling back to start() to avoid self-deadlock.
                drop(reload_guard);
                return self.start_boxed().await;
            }
            Err(_) => {}
        }
        if let Err(e) =
            boxed_fut(|| self.clash_request("PUT", "/configs?force=true", Some(&body))).await
        {
            self.state.live.write().await.push_event(
                "warn",
                "core_mgr",
                &format!("Hot-reload rejected by core ({e}); falling back to cold restart"),
            );
            // Release reload_lock before falling back to start() to avoid self-deadlock.
            drop(reload_guard);
            return self.start_boxed().await;
        }
        let post_applied_digest = self
            .get_core_health()
            .await
            .ok()
            .and_then(|h| {
                h.pointer("/config_state/digest")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .filter(|s| !s.is_empty());
        if should_force_restart_after_hot_reload(
            &prev_applied_digest,
            post_applied_digest.as_deref(),
            &prev_desired_digest,
            &next_desired_digest,
        ) {
            self.state.live.write().await.push_event(
                "warn",
                "core_mgr",
                "Core config digest unchanged after hot-reload; falling back to cold restart",
            );
            drop(reload_guard);
            return self.start_boxed().await;
        }
        boxed_fut(|| self.restore_saved_selectors(&store_snapshot)).await;
        self.record_watchdog_applied_config(
            &store_snapshot,
            &prepared_cfg,
            &quarantined,
            reload_wan6.wan6_available,
        )
        .await;
        if let Some(applied) = post_applied_digest {
            {
                let mut wd = self.watchdog.lock().await;
                wd.last_applied_core_digest = applied.clone();
            }
            let mut live = self.state.live.write().await;
            live.applied_config_digest = applied;
        }
        drop(reload_guard);
        Ok(())
    }

    /// Hot-reload `tachyon-core` via `PUT /configs` on Clash API, or restart if not running.
    /// Automatically rolls back to the last working config if validation/startup fails during an observation window.
    pub async fn apply_or_reload(&self) -> anyhow::Result<()> {
        let was_running = { self.state.live.read().await.core_running };
        let res = self.apply_or_reload_inner_boxed().await;
        if let Err(ref err) = res {
            let err_text = err.to_string();
            let missing_binary = err_text.contains("tachyon-core binary not found");
            let config_rejected = err_text.contains("tachyon-core check failed")
                || err_text.contains("tachyon-core check timed out")
                || err_text.contains("config compile failed")
                || err_text.contains("safe_minimal");
            let observing = { self.state.live.read().await.lkg_observing };
            if observing
                && !self.is_manually_stopped()
                && !missing_binary
                && (config_rejected || was_running)
            {
                let reason = format!("Ошибка применения конфига: {err}");
                if let Ok(true) =
                    Box::pin(self.auto_rollback_to_working_config(&reason, None)).await
                {
                    return Err(anyhow::anyhow!(
                        "Конфиг отклонён ядром ({err}); выполнен автоматический откат на последний рабочий конфиг"
                    ));
                }
            }
        }
        res
    }

    /// Automatically revert to the newest working revision (or LKG / previous revision snapshot)
    /// and mark the failing revision as `"failed"`.
    #[inline(never)]
    pub async fn auto_rollback_to_working_config(
        &self,
        reason: &str,
        hist_dir: Option<PathBuf>,
    ) -> anyhow::Result<bool> {
        struct AutoRollbackGuard<'a>(&'a AtomicBool);
        impl Drop for AutoRollbackGuard<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::SeqCst);
            }
        }

        if self.auto_rollback_in_flight.swap(true, Ordering::SeqCst) {
            anyhow::bail!("Автооткат уже выполняется");
        }
        let _guard = AutoRollbackGuard(&self.auto_rollback_in_flight);

        let failed_rev_id = { self.state.live.read().await.active_revision_id.clone() };
        let failed_opt = if failed_rev_id.trim().is_empty() {
            None
        } else {
            Some(failed_rev_id.as_str())
        };
        #[cfg(feature = "config-history")]
        let dir_buf = hist_dir
            .clone()
            .unwrap_or_else(crate::config_history::history_dir);

        #[cfg(feature = "config-history")]
        let _ =
            crate::config_history::mark_revision_status_in(&dir_buf, failed_opt, "failed", reason);

        let candidate_opt: Option<Box<crate::store::RouterStoreData>> = {
            let cur_guard = self.state.data.read().await;
            #[cfg(feature = "config-history")]
            {
                if let Some((_, store)) =
                    crate::config_history::load_last_working_store_in(&dir_buf, Some(&cur_guard))
                {
                    Some(store)
                } else if let Ok(mut lkg) = transaction::load_known_good_boxed(&self.state.lkg_path)
                {
                    crate::config_history::preserve_live_cached_nodes(&mut lkg, Some(&cur_guard));
                    Some(lkg)
                } else if !failed_rev_id.trim().is_empty() {
                    crate::config_history::load_revision_store_in(
                        &dir_buf,
                        &failed_rev_id,
                        "before",
                        Some(&cur_guard),
                    )
                    .ok()
                } else {
                    None
                }
            }
            #[cfg(not(feature = "config-history"))]
            {
                let _ = (&hist_dir, failed_opt, reason);
                if let Ok(mut lkg) = transaction::load_known_good_boxed(&self.state.lkg_path) {
                    for src in &mut lkg.outbound_sources {
                        if let Some(cur_src) =
                            cur_guard.outbound_sources.iter().find(|s| s.id == src.id)
                            && !cur_src.cached_nodes.is_empty()
                        {
                            src.cached_nodes = cur_src.cached_nodes.clone();
                        }
                    }
                    Some(lkg)
                } else {
                    None
                }
            }
        };

        let Some(working_store) = candidate_opt else {
            anyhow::bail!("Рабочий конфиг для автоматического отката не найден");
        };

        transaction::commit_transaction_boxed_in_history_dir(
            &self.state,
            working_store,
            "auto_rollback",
            hist_dir,
        )
        .await?;

        {
            let committed = self.state.data.read().await;
            crate::ubus_bridge::sync_from_store_to_json_and_cache(&committed);
        }

        let rb_rev_id = {
            let mut live = self.state.live.write().await;
            live.lkg_observing = false;
            live.lkg_remaining_secs = 0;
            live.last_auto_rollback_reason = reason.to_string();
            live.last_auto_rollback_ts = unix_now_secs();
            live.push_event(
                "warn",
                "auto_rollback",
                &format!("Выполнен автооткат на последний рабочий конфиг: {reason}"),
            );
            live.active_revision_id.clone()
        };

        if !self.is_manually_stopped() {
            Box::pin(self.apply_or_reload_inner()).await?;
        }

        #[cfg(feature = "config-history")]
        if !rb_rev_id.trim().is_empty() && rb_rev_id != failed_rev_id {
            let _ = crate::config_history::mark_revision_status_in(
                &dir_buf,
                Some(rb_rev_id.as_str()),
                "working",
                "Восстановлен последний рабочий конфиг",
            );
        }
        #[cfg(not(feature = "config-history"))]
        let _ = (&rb_rev_id, &failed_rev_id);

        Ok(true)
    }

    pub async fn refresh_core_version(&self) -> String {
        self.refresh_core_version_with_timeout(Duration::from_secs(5))
            .await
    }

    pub async fn detect_core_edition(&self) -> String {
        let bin = self.resolve_bin_path().await;
        let mut cmd = Command::new(&bin);
        cmd.args(["version", "--json"]);
        let mut detected: Option<String> = None;
        if let Ok(out) =
            Self::run_command_output_with_timeout(&mut cmd, Duration::from_secs(3)).await
            && out.status.success()
            && let Ok(val) = serde_json::from_slice::<Value>(&out.stdout)
            && let Some(raw_ed) = val.get("edition").and_then(Value::as_str)
        {
            let norm = raw_ed.trim().to_ascii_lowercase();
            if norm == "light" || norm == "full" {
                detected = Some(norm);
            }
        }
        let ed = detected.unwrap_or_else(|| {
            for path in [
                crate::store::runtime_state_dir().join("tachyon-core-edition"),
                PathBuf::from("/etc/tachyon/tachyon-core-edition"),
            ] {
                if let Ok(raw) = std::fs::read_to_string(&path) {
                    let norm = raw.trim().to_ascii_lowercase();
                    if norm == "light" || norm == "full" {
                        return norm;
                    }
                }
            }
            "full".to_string()
        });
        let ed_path = crate::store::runtime_state_dir().join("tachyon-core-edition");
        let _ = crypto_gen::write_file_if_changed(ed_path, format!("{ed}\n").as_bytes());
        self.state.live.write().await.core_edition = ed.clone();
        ed
    }

    async fn refresh_core_version_with_timeout(&self, timeout: Duration) -> String {
        let bin = self.resolve_bin_path().await;
        let mut cmd = Command::new(&bin);
        cmd.arg("version");
        if let Ok(out) = Self::run_command_output_with_timeout(&mut cmd, timeout).await
            && out.status.success()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Some(ver) = extract_semver_token(&text) {
                let ver_path = crate::store::runtime_state_dir().join("tachyon-core-version");
                let _ = crypto_gen::write_file_if_changed(ver_path, format!("{ver}\n").as_bytes());
                self.state.live.write().await.core_version = ver.clone();
                let _ = self.detect_core_edition().await;
                return ver;
            }
        }
        let _ = self.detect_core_edition().await;
        self.state.live.read().await.core_version.clone()
    }

    #[cfg(feature = "monitoring-full")]
    async fn reconcile_temp_overrides_before_compile(&self) {
        boxed_fut(|| async {
            if !crate::temp_overrides::temp_overrides_path_for_state(&self.state).exists() {
                return;
            }
            let core_running = { self.state.live.read().await.core_running };
            if core_running {
                let _ = crate::temp_overrides::process_watchdog_sweep(
                    self,
                    crate::store::unix_now_secs(),
                )
                .await;
                return;
            }
            let _op_guard = self.selector_op_lock.lock().await;
            if !crate::temp_overrides::temp_overrides_path_for_state(&self.state).exists() {
                return;
            }
            let state_dir = crate::temp_overrides::temp_overrides_dir_for_state(&self.state);
            let mut d = self.state.data.write().await;
            let (changed, _) = crate::temp_overrides::reconcile_store_before_restore_in(
                &state_dir,
                &mut d,
                crate::store::unix_now_secs(),
            );
            if changed {
                let _ = self.state.save_locked(&d);
            }
        })
        .await;
    }

    async fn restore_saved_selectors(&self, store_snapshot: &crate::store::RouterStoreData) {
        boxed_fut(|| async {
            #[cfg(feature = "monitoring-full")]
            let _op_guard = self.selector_op_lock.lock().await;
            #[cfg(feature = "monitoring-full")]
            let effective_store_owned: Option<Box<crate::store::RouterStoreData>> =
                if crate::temp_overrides::temp_overrides_path_for_state(&self.state).exists() {
                    let state_dir =
                        crate::temp_overrides::temp_overrides_dir_for_state(&self.state);
                    let mut reconciled = Box::new(store_snapshot.clone());
                    let (changed, _) = crate::temp_overrides::reconcile_store_before_restore_in(
                        &state_dir,
                        &mut reconciled,
                        crate::store::unix_now_secs(),
                    );
                    if changed {
                        let mut d = self.state.data.write().await;
                        let mut live_dirty = false;
                        for r_sec in &reconciled.sections {
                            if let Some(d_sec) = d.sections.iter_mut().find(|s| s.id == r_sec.id)
                                && d_sec.active_selected_tag != r_sec.active_selected_tag
                            {
                                d_sec.active_selected_tag = r_sec.active_selected_tag.clone();
                                live_dirty = true;
                            }
                        }
                        if live_dirty {
                            let _ = self.state.save_locked(&d);
                        }
                    }
                    Some(reconciled)
                } else {
                    None
                };
            #[cfg(feature = "monitoring-full")]
            let effective_store = effective_store_owned.as_deref().unwrap_or(store_snapshot);
            #[cfg(not(feature = "monitoring-full"))]
            let effective_store = store_snapshot;

            let sel_path = crate::store::runtime_state_dir().join("selector_state.json");
            let legacy_sel = crate::platform::paths()
                .data_dir
                .join("selector_state.json");
            let mut sel_map: HashMap<String, String> = std::fs::read_to_string(&sel_path)
                .or_else(|_| std::fs::read_to_string(&legacy_sel))
                .or_else(|_| std::fs::read_to_string("/etc/tachyon/selector_state.json"))
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default();
            for sec in &effective_store.sections {
                if sec.enabled && !sec.active_selected_tag.trim().is_empty() {
                    sel_map.insert(format!("sel-{}", sec.id), sec.active_selected_tag.clone());
                    sel_map.insert(sec.id.clone(), sec.active_selected_tag.clone());
                }
            }
            #[cfg(feature = "monitoring-full")]
            let active_override_ids: std::collections::HashSet<String> = {
                let state_dir = crate::temp_overrides::temp_overrides_dir_for_state(&self.state);
                let mut ids = std::collections::HashSet::new();
                for (sec_id, target_tag) in crate::temp_overrides::active_selector_overrides_in(
                    &state_dir,
                    effective_store,
                    crate::store::unix_now_secs(),
                ) {
                    sel_map.insert(format!("sel-{sec_id}"), target_tag.clone());
                    sel_map.insert(sec_id.clone(), target_tag);
                    ids.insert(sec_id);
                }
                ids
            };
            if sel_map.is_empty() {
                return;
            }
            let mut proxies_resp = None;
            let retry_started = Instant::now();
            for attempt in 0..4u8 {
                if let Ok(v) = self.clash_request("GET", "/proxies", None).await {
                    proxies_resp = Some(v);
                    break;
                }
                if attempt >= 3 || retry_started.elapsed() >= Duration::from_millis(500) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(120)).await;
            }
            let Some(ref body) = proxies_resp else {
                return;
            };
            let mut pruned_dirty = false;
            let mut validated = Vec::with_capacity(sel_map.len());
            let mut synced_updates = Vec::new();
            let mut store_sec_updates: Vec<(String, String)> = Vec::new();
            for (group, tag) in &sel_map {
                let mut chosen = tag.clone();
                let Some(group_obj) = body
                    .get("proxies")
                    .and_then(Value::as_object)
                    .and_then(|m| m.get(group))
                else {
                    continue;
                };
                if !group_obj
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|t| t.eq_ignore_ascii_case("selector"))
                {
                    continue;
                }
                if let Some(all_arr) = group_obj.get("all").and_then(Value::as_array) {
                    let in_pool = all_arr
                        .iter()
                        .filter_map(Value::as_str)
                        .any(|cand| cand == chosen);
                    if !in_pool {
                        let wanted_canon = config_gen::strip_dynamic_server_telemetry(&chosen);
                        let telemetry_match = (!wanted_canon.is_empty())
                            .then(|| {
                                all_arr.iter().filter_map(Value::as_str).find(|cand| {
                                    config_gen::strip_dynamic_server_telemetry(cand)
                                        .eq_ignore_ascii_case(&wanted_canon)
                                })
                            })
                            .flatten()
                            .or_else(|| {
                                all_arr.iter().filter_map(Value::as_str).find(|cand| {
                                    config_gen::server_filter_name_matches(cand, &chosen, &[])
                                })
                            });
                        if let Some(matched) = telemetry_match {
                            chosen = matched.to_string();
                            pruned_dirty = true;
                        } else {
                            let default_cand = group_obj
                                .get("default")
                                .and_then(Value::as_str)
                                .filter(|def_tag| {
                                    all_arr
                                        .iter()
                                        .filter_map(Value::as_str)
                                        .any(|cand| cand == *def_tag)
                                });
                            if let Some(fallback) = default_cand
                                .or_else(|| all_arr.iter().filter_map(Value::as_str).next())
                            {
                                chosen = fallback.to_string();
                                pruned_dirty = true;
                            } else {
                                continue;
                            }
                        }
                        if let Some(sec_id) = group.strip_prefix("sel-") {
                            store_sec_updates.push((sec_id.to_string(), chosen.clone()));
                        }
                    }
                }
                if group_obj.get("now").and_then(Value::as_str) == Some(chosen.as_str()) {
                    if chosen != *tag {
                        synced_updates.push((group.clone(), chosen));
                    }
                    continue;
                }
                validated.push((group.clone(), chosen));
            }
            for (group, tag) in synced_updates {
                sel_map.insert(group, tag);
            }
            for (group, tag) in &validated {
                let encoded = crate::store::url_encode_component(group);
                let payload = json!({ "name": tag }).to_string();
                let _ = self
                    .clash_request("PUT", &format!("/proxies/{encoded}"), Some(&payload))
                    .await;
                sel_map.insert(group.clone(), tag.clone());
            }
            if !store_sec_updates.is_empty() {
                let mut d = self.state.data.write().await;
                let mut changed = false;
                for (sec_id, next_tag) in store_sec_updates {
                    #[cfg(feature = "monitoring-full")]
                    if active_override_ids.contains(&sec_id) {
                        continue;
                    }
                    if let Some(sec) = d.sections.iter_mut().find(|s| s.id == sec_id)
                        && sec.active_selected_tag != next_tag
                    {
                        sec.active_selected_tag = next_tag;
                        changed = true;
                    }
                }
                if changed {
                    let _ = self.state.save_locked(&d);
                }
            }
            if pruned_dirty && let Ok(raw) = serde_json::to_string_pretty(&sel_map) {
                let sel_path = crate::store::runtime_state_dir().join("selector_state.json");
                let _ = crypto_gen::write_file_if_changed(sel_path, raw.as_bytes());
            }
        })
        .await;
    }

    pub fn save_selector_choice(group_or_sec: &str, chosen_tag: &str) {
        let path = crate::store::runtime_state_dir().join("selector_state.json");
        let legacy_sel = crate::platform::paths()
            .data_dir
            .join("selector_state.json");
        let mut map: HashMap<String, String> = std::fs::read_to_string(&path)
            .or_else(|_| std::fs::read_to_string(&legacy_sel))
            .or_else(|_| std::fs::read_to_string("/etc/tachyon/selector_state.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        map.insert(group_or_sec.to_string(), chosen_tag.to_string());
        if let Some(base) = group_or_sec.strip_prefix("sel-") {
            map.remove(base);
            map.remove(&format!("{base}-out"));
        }
        let _ = crypto_gen::write_json_if_changed(path, &map);
    }

    /// Adopt the runtime selector state (`GET /proxies` `now`) into the store.
    /// External `PUT /proxies/sel-*` calls change only the Core runtime, so
    /// without this sync the next apply would regenerate the config with the
    /// stale stored `active_selected_tag` and revert the selection. Returns
    /// the list of `(section_id, new_tag)` pairs that changed.
    pub(crate) fn adopt_runtime_selector_state(
        d: &mut crate::store::RouterStoreData,
        proxies_resp: &Value,
    ) -> Vec<(String, String)> {
        let Some(map) = proxies_resp.get("proxies").and_then(Value::as_object) else {
            return Vec::new();
        };
        let mut selector_members: HashMap<String, Vec<String>> = HashMap::new();
        let mut all_outbound_tags: std::collections::HashSet<String> =
            std::collections::HashSet::new();
        let section_has_targets = |s: &crate::store::RoutingSection| {
            !s.outbound_source_refs.is_empty()
                || !s.outbound_group_refs.is_empty()
                || !s.balancer_refs.is_empty()
                || !s.section_refs.is_empty()
                || !s.outbound_group_ref.trim().is_empty()
        };
        if d.sections
            .iter()
            .any(|s| s.enabled && section_has_targets(s))
            && let Ok(preview) = crate::config_gen::compile_core_config_with_wan6(d, false)
            && let Some(outbounds) = preview.get("outbounds").and_then(Value::as_array)
        {
            for ob in outbounds {
                let Some(tag) = ob.get("tag").and_then(Value::as_str) else {
                    continue;
                };
                all_outbound_tags.insert(tag.to_string());
                if ob
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|t| t.eq_ignore_ascii_case("selector"))
                    && let Some(members) = ob.get("outbounds").and_then(Value::as_array)
                {
                    selector_members.insert(
                        tag.to_string(),
                        members
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect(),
                    );
                }
            }
        }
        let mut changed = Vec::new();
        for sec in d.sections.iter_mut() {
            if !sec.enabled {
                continue;
            }
            let candidates = [
                format!("sel-{}", sec.id),
                sec.id.clone(),
                format!("{}-out", sec.id),
            ];
            let found = candidates.iter().find_map(|name| {
                let now = map
                    .get(name)
                    .filter(|entry| {
                        entry
                            .get("type")
                            .and_then(Value::as_str)
                            .is_some_and(|t| t.eq_ignore_ascii_case("selector"))
                    })
                    .and_then(|entry| entry.get("now"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())?;
                Some((name.as_str(), now))
            });
            if let Some((group_tag, now)) = found
                && sec.active_selected_tag.trim() != now
            {
                if let Some(members) = selector_members.get(group_tag) {
                    if !members.is_empty() && !members.iter().any(|m| m == now) {
                        continue;
                    }
                } else if section_has_targets(sec)
                    && !all_outbound_tags.is_empty()
                    && !all_outbound_tags.contains(now)
                {
                    continue;
                }
                sec.active_selected_tag = now.to_string();
                changed.push((sec.id.clone(), now.to_string()));
            }
        }
        changed
    }

    /// Read the live selector state from the running Core and persist it into
    /// the store before recompiling (see [`Self::adopt_runtime_selector_state`]).
    async fn sync_active_selectors_from_runtime(&self) {
        #[cfg(feature = "monitoring-full")]
        let _op_guard = self.selector_op_lock.lock().await;
        // The sync must never slow down or fail an apply: if the Clash API does
        // not answer within a short budget (stuck/half-dead engine), skip it.
        let fetched = tokio::time::timeout(
            Duration::from_millis(300),
            self.clash_request("GET", "/proxies", None),
        )
        .await;
        let Ok(Ok(resp)) = fetched else {
            return;
        };
        #[cfg(feature = "monitoring-full")]
        let (changed, diverged_canceled) = {
            let mut d = self.state.data.write().await;
            let pre_tags: Vec<(String, String)> = d
                .sections
                .iter()
                .map(|s| (s.id.clone(), s.active_selected_tag.clone()))
                .collect();
            let raw_changed = Self::adopt_runtime_selector_state(&mut d, &resp);
            let state_dir = crate::temp_overrides::temp_overrides_dir_for_state(&self.state);
            let now = crate::store::unix_now_secs();
            let diverged =
                crate::temp_overrides::cancel_overridden_sections_diverged_from_runtime_in(
                    &state_dir, &resp, now,
                );
            let mut filtered = Vec::with_capacity(raw_changed.len());
            for (sec_id, tag) in raw_changed {
                if crate::temp_overrides::check_or_cancel_runtime_override_in(
                    &state_dir, &sec_id, &tag, now,
                ) {
                    if let Some((_, prev_tag)) = pre_tags.iter().find(|(id, _)| id == &sec_id)
                        && let Some(sec) = d.sections.iter_mut().find(|s| s.id == sec_id)
                    {
                        sec.active_selected_tag = prev_tag.clone();
                    }
                } else {
                    filtered.push((sec_id, tag));
                }
            }
            (filtered, diverged)
        };
        #[cfg(not(feature = "monitoring-full"))]
        let changed = {
            let mut d = self.state.data.write().await;
            Self::adopt_runtime_selector_state(&mut d, &resp)
        };
        #[cfg(feature = "monitoring-full")]
        for sec_id in diverged_canceled {
            if changed.iter().any(|(id, _)| id == &sec_id) {
                continue;
            }
            if let Some(now_tag) = resp
                .pointer(&format!("/proxies/sel-{sec_id}/now"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Self::save_selector_choice(&format!("sel-{sec_id}"), now_tag);
            }
        }
        if changed.is_empty() {
            return;
        }
        for (sec_id, tag) in &changed {
            Self::save_selector_choice(&format!("sel-{sec_id}"), tag);
        }
        let _ = self.state.save().await;
    }

    /// Fetch an HTTP(S) URL via `curl` with optional local proxy and automatic DoH fallback
    async fn resolve_url_host_via_bootstrap_dns(&self, url: &str) -> Option<String> {
        let (host, port) = parse_http_url_host_port(url)?;
        if host.parse::<std::net::IpAddr>().is_ok() {
            return None;
        }
        let (boot_servers, fakeip_v4, fakeip_v6) = {
            let d = self.state.data.read().await;
            let v4 = if d.settings.fakeip_inet4_range.trim().is_empty() {
                "198.18.0.0/15".to_string()
            } else {
                d.settings.fakeip_inet4_range.trim().to_string()
            };
            let v6 = if d.settings.fakeip_inet6_range.trim().is_empty() {
                "fc00::/18".to_string()
            } else {
                d.settings.fakeip_inet6_range.trim().to_string()
            };
            (d.settings.bootstrap_dns_servers.clone(), v4, v6)
        };
        let mut servers: Vec<std::net::SocketAddr> = Vec::new();
        for raw in
            boot_servers
                .iter()
                .map(String::as_str)
                .chain(["77.88.8.8", "1.1.1.1", "8.8.8.8"])
        {
            if let Some(addr) = normalize_bootstrap_dns_addr(raw)
                && !servers.contains(&addr)
            {
                servers.push(addr);
            }
        }

        for qtype in [1u16, 28u16] {
            let query = crate::diagnostics::build_dns_query_packet(&host, qtype)?;
            for srv in &servers {
                let bind_addr = if srv.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" };
                let Ok(sock) = tokio::net::UdpSocket::bind(bind_addr).await else {
                    continue;
                };
                if tokio::time::timeout(Duration::from_millis(800), sock.send_to(&query, *srv))
                    .await
                    .is_err()
                {
                    continue;
                }
                let mut buf = [0u8; 512];
                let Ok(Ok((n, _))) =
                    tokio::time::timeout(Duration::from_millis(900), sock.recv_from(&mut buf))
                        .await
                else {
                    continue;
                };
                let (is_fakeip, ip, rcode) = crate::diagnostics::parse_dns_fakeip_response(
                    &buf[..n],
                    &fakeip_v4,
                    &fakeip_v6,
                );
                if rcode == 0
                    && !is_fakeip
                    && !ip.is_empty()
                    && ip.parse::<std::net::IpAddr>().is_ok()
                {
                    let formatted_ip = if ip.contains(':') && !ip.starts_with('[') {
                        format!("[{ip}]")
                    } else {
                        ip
                    };
                    return Some(format!("{host}:{port}:{formatted_ip}"));
                }
            }
        }
        None
    }

    /// Fetch URL via `curl` with optional HTTP/SOCKS proxy, bootstrap non-FakeIP `--resolve`,
    /// and multi-resolver DoH fallback (`1.1.1.1`, `8.8.8.8`, `dns.google`, `common.dot.dns.yandex.net`).
    pub async fn curl_fetch_with_doh_fallback(
        &self,
        url: &str,
        include_headers: bool,
        timeout_secs: u64,
        proxy_url: Option<&str>,
    ) -> anyhow::Result<Vec<u8>> {
        self.curl_fetch_with_options(url, include_headers, timeout_secs, proxy_url, None)
            .await
    }

    pub(crate) fn strip_sub_entry_label(raw: &str) -> &str {
        let trimmed = raw.trim();
        let lower = trimmed.to_ascii_lowercase();
        if (lower.starts_with("http://") || lower.starts_with("https://"))
            && let Some((head, _label)) = trimmed.split_once(" | ")
            && !head.trim().is_empty()
        {
            return head.trim();
        }
        trimmed
    }

    /// Resolve a non-remote subscription entry into its payload: a local file
    /// path is read as the payload, any other entry (inline link list) passes
    /// through unchanged.
    fn subscription_entry_payload(entry: &str) -> std::borrow::Cow<'_, str> {
        let trimmed = entry.trim();
        if !trimmed.contains("://")
            && std::path::Path::new(trimmed).is_file()
            && let Ok(bytes) = std::fs::read(trimmed)
        {
            return std::borrow::Cow::Owned(decode_text_lossy_with_bom(&bytes));
        }
        std::borrow::Cow::Borrowed(entry)
    }

    pub(crate) fn is_remote_or_wrapper_sub_entry(raw: &str) -> bool {
        let lower = Self::strip_sub_entry_label(raw).to_ascii_lowercase();
        [
            "http://",
            "https://",
            "happ://add/",
            "happ://import/",
            "happ://sub/",
            "happ://crypt",
            "crypt/",
            "crypt2/",
            "crypt3/",
            "crypt4/",
            "crypt5/",
            "v2raytun://import/",
            "v2raytun://add/",
            "v2raytun://crypt/",
            "incy://add/",
            "incy://import/",
            "incy://crypt1/",
            "hiddify://import/",
            "hiddify://add/",
            "clash://install-config",
            "clashmeta://install-config",
            "clash-verge://install-config",
            "mihomo://install-config",
            "flclash://install-config",
            "karing://install-config",
            "sing-box://import-remote-profile",
            "v2rayng://install-config",
            "v2rayng://install-sub",
            "v2rayng://import/",
            "v2rayng://add/",
            "v2rayn://install-config",
            "v2rayn://install-sub",
            "v2rayn://import/",
            "v2rayn://add/",
            "shadowrocket://add/",
            "shadowrocket://import/",
            "streisand://import/",
            "streisand://add/",
            "nekobox://install-config",
            "nekobox://import/",
            "nekobox://add/",
            "amnezia://import/",
            "amnezia://add/",
            "ssconf://",
            "sub://",
        ]
        .iter()
        .any(|prefix| lower.starts_with(prefix))
    }

    pub(crate) fn normalize_subscription_user_agent(raw: &str) -> String {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
            return String::new();
        }
        match trimmed.to_ascii_lowercase().as_str() {
            "tachyon-core" | "tachyon" | "sing-box" | "singbox" => "tachyon-core/2.0".to_string(),
            "happ" => "Happ/4.6.2".to_string(),
            "v2rayng" => "v2rayNG/2.3.15".to_string(),
            "v2rayn" => "v2rayN/7.12".to_string(),
            "mihomo" | "clash" | "clash-meta" | "clash.meta" => "Mihomo/1.19.16".to_string(),
            "flclash" => "FlClash/v0.8.72".to_string(),
            "hiddify" | "hiddifynext" => "HiddifyNext/2.5.7".to_string(),
            "throne" => "Throne/1.4.6".to_string(),
            _ => trimmed.to_string(),
        }
    }

    pub(crate) fn resolve_subscription_hwid_args(
        src: &crate::store::OutboundSource,
    ) -> (bool, Option<String>) {
        let explicit = src.hwid.trim();
        let custom_hwid = (!explicit.is_empty()).then(|| explicit.to_string());
        let send_hwid = src.auto_hwid || custom_hwid.is_some();
        (send_hwid, custom_hwid)
    }

    pub(crate) fn resolve_subscription_user_agent(
        src: &crate::store::OutboundSource,
    ) -> Option<String> {
        let raw = if !src.auto_user_agent {
            &src.user_agent
        } else {
            &src.sub_preferred_user_agent
        };
        let normalized = Self::normalize_subscription_user_agent(raw);
        (!normalized.is_empty()).then_some(normalized)
    }

    /// Build only explicit user-configured custom headers for `tachyon-core subscription fetch -H`.
    /// Default device headers and HWID are managed natively by `tachyon-core` via `--hwid`/`--no-hwid`
    /// so it can downgrade HWID/device headers without leaking extra `X-HWID` headers.
    pub(crate) fn build_core_subscription_custom_headers(
        src: &crate::store::OutboundSource,
    ) -> Vec<(String, String)> {
        let mut headers = Vec::new();
        if !src.accept_language.trim().is_empty() {
            headers.push((
                "Accept-Language".to_string(),
                src.accept_language.trim().to_string(),
            ));
        }
        if src.custom_device_headers {
            for (name, val) in [
                ("x-device-os", src.device_os.trim()),
                ("x-ver-os", src.ver_os.trim()),
                ("x-device-model", src.device_model.trim()),
                ("x-device-locale", src.device_locale.trim()),
                ("x-app-version", src.app_version.trim()),
            ] {
                if !val.is_empty() {
                    headers.push((name.to_string(), val.to_string()));
                }
            }
        }
        headers
    }

    pub async fn curl_fetch_with_options(
        &self,
        url: &str,
        include_headers: bool,
        timeout_secs: u64,
        proxy_url: Option<&str>,
        user_agent: Option<&str>,
    ) -> anyhow::Result<Vec<u8>> {
        self.curl_fetch_with_headers(
            url,
            include_headers,
            timeout_secs,
            proxy_url,
            user_agent,
            &[],
        )
        .await
    }

    pub async fn curl_fetch_with_headers(
        &self,
        url: &str,
        include_headers: bool,
        timeout_secs: u64,
        proxy_url: Option<&str>,
        user_agent: Option<&str>,
        extra_headers: &[(String, String)],
    ) -> anyhow::Result<Vec<u8>> {
        let detailed = self
            .curl_fetch_detailed(
                url,
                include_headers,
                timeout_secs,
                proxy_url,
                None,
                user_agent,
                extra_headers,
                false,
            )
            .await
            .map_err(|e| anyhow::anyhow!("{}", e.message))?;
        if detailed.status_code >= 400 {
            anyhow::bail!(
                "curl HTTP error (status 22, HTTP {}) for {url}",
                detailed.status_code
            );
        }
        Ok(detailed.raw)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn curl_fetch_detailed(
        &self,
        url: &str,
        include_headers: bool,
        timeout_secs: u64,
        proxy_url: Option<&str>,
        fallback_proxy_url: Option<&str>,
        user_agent: Option<&str>,
        extra_headers: &[(String, String)],
        insecure: bool,
    ) -> Result<CurlFetchResult, CurlFetchError> {
        let max_t = timeout_secs.max(4).to_string();
        let ua = user_agent
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("tachyon-core/2.0");
        let build_base_args = |inc_hdr: bool, use_compressed: bool| -> Vec<String> {
            let mut a = Vec::with_capacity(18 + extra_headers.len() * 2);
            if inc_hdr {
                a.push("-i".to_string());
            }
            a.extend([
                "-sSL".to_string(),
                "--max-filesize".to_string(),
                "16777216".to_string(),
                "--connect-timeout".to_string(),
                "8".to_string(),
                "--max-time".to_string(),
                max_t.clone(),
                "-A".to_string(),
                ua.to_string(),
            ]);
            if use_compressed {
                a.push("--compressed".to_string());
            }
            if insecure {
                a.push("-k".to_string());
            }
            for (k, v) in extra_headers {
                a.push("-H".to_string());
                a.push(format!("{k}: {v}"));
            }
            a
        };

        let mut last_http_err: Option<(u16, Vec<u8>)> = None;
        let mut last_exit_code: Option<i32> = None;
        let cmd_timeout = Duration::from_secs(timeout_secs.max(4).saturating_add(4));

        let run_curl_with_compressed_fallback =
            |args_comp: Vec<String>, args_plain: Vec<String>| async move {
                let out = Self::run_curl_args(&args_comp, cmd_timeout).await;
                if let Ok(ref res) = out
                    && res.status.code() == Some(2)
                {
                    return Self::run_curl_args(&args_plain, cmd_timeout).await;
                }
                out
            };

        let evaluate_curl_out = |stdout: Vec<u8>,
                                 status: std::process::ExitStatus,
                                 last_http_err: &mut Option<(u16, Vec<u8>)>,
                                 last_exit_code: &mut Option<i32>|
         -> Option<CurlFetchResult> {
            if let Some(code) = status.code()
                && code != 0
            {
                *last_exit_code = Some(code);
            }
            if status.success() && !stdout.is_empty() {
                if include_headers {
                    let (_, _, http_code) = split_http_response_bytes(&stdout);
                    if http_code >= 400 {
                        *last_http_err = Some((http_code, stdout));
                        return None;
                    }
                    return Some(CurlFetchResult {
                        status_code: if http_code == 0 { 200 } else { http_code },
                        raw: stdout,
                    });
                }
                return Some(CurlFetchResult {
                    status_code: 200,
                    raw: stdout,
                });
            }
            None
        };

        if let Some(px) = proxy_url.filter(|s| !s.trim().is_empty()) {
            let mut args_c = build_base_args(include_headers, true);
            let mut args_p = build_base_args(include_headers, false);
            for a in [&mut args_c, &mut args_p] {
                a.push("-x".to_string());
                a.push(px.trim().to_string());
                a.push(url.to_string());
            }
            if let Ok(out) = run_curl_with_compressed_fallback(args_c, args_p).await
                && let Some(res) = evaluate_curl_out(
                    out.stdout,
                    out.status,
                    &mut last_http_err,
                    &mut last_exit_code,
                )
            {
                return Ok(res);
            }
        }

        let resolve_spec_opt = self.resolve_url_host_via_bootstrap_dns(url).await;
        let mut direct_c = build_base_args(include_headers, true);
        let mut direct_p = build_base_args(include_headers, false);
        for a in [&mut direct_c, &mut direct_p] {
            if let Some(ref spec) = resolve_spec_opt {
                a.push("--resolve".to_string());
                a.push(spec.clone());
            }
            a.push(url.to_string());
        }
        if let Ok(out) = run_curl_with_compressed_fallback(direct_c, direct_p).await
            && let Some(res) = evaluate_curl_out(
                out.stdout,
                out.status,
                &mut last_http_err,
                &mut last_exit_code,
            )
        {
            return Ok(res);
        }

        if last_http_err.is_none() {
            for (doh, pin) in [
                ("https://1.1.1.1/dns-query", None),
                ("https://8.8.8.8/dns-query", None),
                (
                    "https://dns.google/dns-query",
                    Some("dns.google:443:8.8.8.8"),
                ),
                (
                    "https://common.dot.dns.yandex.net/dns-query",
                    Some("common.dot.dns.yandex.net:443:77.88.8.8"),
                ),
            ] {
                let mut doh_c = build_base_args(include_headers, true);
                let mut doh_p = build_base_args(include_headers, false);
                for a in [&mut doh_c, &mut doh_p] {
                    if let Some(p) = pin {
                        a.push("--resolve".to_string());
                        a.push(p.to_string());
                    }
                    a.push("--doh-url".to_string());
                    a.push(doh.to_string());
                    a.push(url.to_string());
                }
                if let Ok(out) = run_curl_with_compressed_fallback(doh_c, doh_p).await
                    && let Some(res) = evaluate_curl_out(
                        out.stdout,
                        out.status,
                        &mut last_http_err,
                        &mut last_exit_code,
                    )
                {
                    return Ok(res);
                }
                if last_http_err.is_some() {
                    break;
                }
            }
        }

        if last_http_err.is_none()
            && proxy_url.is_none()
            && let Some(fb_px) = fallback_proxy_url.filter(|s| !s.trim().is_empty())
        {
            let mut px_c = build_base_args(include_headers, true);
            let mut px_p = build_base_args(include_headers, false);
            for a in [&mut px_c, &mut px_p] {
                a.push("-x".to_string());
                a.push(fb_px.trim().to_string());
                a.push(url.to_string());
            }
            if let Ok(out) = run_curl_with_compressed_fallback(px_c, px_p).await
                && let Some(res) = evaluate_curl_out(
                    out.stdout,
                    out.status,
                    &mut last_http_err,
                    &mut last_exit_code,
                )
            {
                return Ok(res);
            }
        }

        if let Some((http_code, raw)) = last_http_err {
            return Ok(CurlFetchResult {
                status_code: http_code,
                raw,
            });
        }
        let exit_desc = last_exit_code
            .map(|c| format!(" (curl exit {c})"))
            .unwrap_or_default();
        Err(CurlFetchError {
            exit_code: last_exit_code,
            message: format!("curl fetch failed{exit_desc} for {url}"),
        })
    }

    pub async fn has_spawned_child(&self) -> bool {
        self.proc.lock().await.is_some()
    }

    #[cfg(feature = "switch-history")]
    pub(crate) fn enable_switch_history(&self) {
        self.switch_history
            .get_or_init(|| Arc::new(SwitchRecorder::spawn(crate::switch_history::path())));
    }

    #[cfg(feature = "switch-history")]
    pub(crate) fn switch_history_stats(&self) -> Option<crate::switch_history::RecorderStats> {
        self.switch_history.get().map(|r| r.stats())
    }

    #[cfg(feature = "switch-history")]
    fn switch_history_core(&self) -> Option<(u32, u64)> {
        let live = self.state.live.try_read().ok()?;
        let identity = live.core_identity.as_ref()?;
        Some((identity.pid, identity.starttime_ticks))
    }

    #[cfg(feature = "switch-history")]
    async fn clash_request_raw_internal(
        &self,
        method: &str,
        path: &str,
        body: Option<&str>,
    ) -> anyhow::Result<(
        String,
        Option<(Arc<SwitchRecorder>, SwitchSource, (u32, u64))>,
        Option<Arc<SwitchGroups>>,
        Option<Instant>,
    )> {
        struct ClashConfig {
            path: String,
            mtime: u128,
            epoch: u64,
            addr: String,
            secret: String,
            groups: Arc<SwitchGroups>,
        }
        static CACHED_CLASH_CRED: std::sync::Mutex<Option<ClashConfig>> =
            std::sync::Mutex::new(None);
        let cur_epoch = CLASH_CRED_EPOCH.load(Ordering::Acquire);

        let observer = self.switch_history.get().map(Arc::clone);
        let source = match (method, path) {
            ("GET", "/proxies") => Some(SwitchSource::ClashProxies),
            ("GET", "/tachyon/failover") => Some(SwitchSource::CoreFailover),
            _ => None,
        };
        let observation = observer
            .as_ref()
            .zip(source)
            .and_then(|(observer, source)| {
                Some((Arc::clone(observer), source, self.switch_history_core()?))
            });
        let mut switch_groups = None;

        let (mut addr, mut secret, cfg_path, eff_path) = {
            let d = self.state.data.read().await;
            (
                d.settings.clash_api_addr.clone(),
                d.settings.clash_api_secret.clone(),
                d.settings.core_config_path.clone(),
                Self::effective_core_config_path_for(&self.state, &d.settings),
            )
        };
        let mut candidates = vec![eff_path];
        for p in Self::candidate_runtime_core_config_paths(&cfg_path) {
            if !candidates.contains(&p) {
                candidates.push(p);
            }
        }
        for candidate_path in &candidates {
            let candidate_cfg = candidate_path.to_string_lossy();
            if let Ok(meta) = std::fs::metadata(candidate_path) {
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                if let Ok(guard) = CACHED_CLASH_CRED.lock()
                    && let Some(cached) = guard.as_ref()
                    && cached.epoch == cur_epoch
                    && cached.path == candidate_cfg.as_ref()
                    && cached.mtime == mtime
                    && !cached.addr.is_empty()
                {
                    addr = cached.addr.clone();
                    secret = cached.secret.clone();
                    if observation.is_some() {
                        switch_groups = Some(Arc::clone(&cached.groups));
                    }
                    break;
                }
                if let Ok(raw_cfg) = std::fs::read_to_string(candidate_path)
                    && let Some(val) = crate::yaml_codec::parse_json_or_yaml(&raw_cfg)
                    && let Some((raw_ext, raw_sec)) = crate::yaml_codec::extract_clash_api(&val)
                {
                    let found_addr = if let Some(port) = raw_ext.strip_prefix("0.0.0.0:") {
                        format!("127.0.0.1:{port}")
                    } else if let Some(port) = raw_ext.strip_prefix("[::]:") {
                        format!("127.0.0.1:{port}")
                    } else if let Some(port) = raw_ext.strip_prefix(':') {
                        format!("127.0.0.1:{port}")
                    } else if !raw_ext.is_empty() {
                        raw_ext.to_string()
                    } else {
                        addr.clone()
                    };
                    let found_sec = raw_sec.to_string();
                    addr = found_addr.clone();
                    secret = found_sec.clone();
                    if let Ok(mut guard) = CACHED_CLASH_CRED.lock() {
                        let groups = Arc::new(if observer.is_some() {
                            SwitchGroups::from_config(&val)
                        } else {
                            SwitchGroups::default()
                        });
                        if observation.is_some() {
                            switch_groups = Some(Arc::clone(&groups));
                        }
                        *guard = Some(ClashConfig {
                            path: candidate_cfg.into_owned(),
                            mtime,
                            epoch: cur_epoch,
                            addr: found_addr,
                            secret: found_sec,
                            groups,
                        });
                    }
                    break;
                }
            }
        }
        let started = observation.as_ref().map(|_| Instant::now());
        let mut stream =
            tokio::time::timeout(Duration::from_secs(2), TcpStream::connect(&addr)).await??;
        let _ = stream.set_nodelay(true);
        let body_bytes = body.unwrap_or("").as_bytes();
        let auth_hdr = if secret.is_empty() {
            String::new()
        } else {
            format!("Authorization: Bearer {secret}\r\n")
        };
        let req = format!(
            "{method} {path} HTTP/1.0\r\nHost: {addr}\r\n{auth_hdr}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body_bytes.len()
        );
        stream.write_all(req.as_bytes()).await?;
        if !body_bytes.is_empty() {
            stream.write_all(body_bytes).await?;
        }
        const MAX_CLASH_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
        let mut buf = Vec::with_capacity(65536);
        let mut chunk = [0u8; 16384];
        let mut expected_total: Option<usize> = None;
        let read_fut = async {
            loop {
                let n = stream.read(&mut chunk).await?;
                if n == 0 {
                    break;
                }
                if buf.len().saturating_add(n) > MAX_CLASH_RESPONSE_BYTES {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "clash response exceeds 16 MiB limit",
                    ));
                }
                buf.extend_from_slice(&chunk[..n]);
                if expected_total.is_none()
                    && let Some(hdr_end) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                {
                    let body_start = hdr_end + 4;
                    let hdr_str = String::from_utf8_lossy(&buf[..hdr_end]);
                    let status_code = hdr_str
                        .lines()
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .and_then(|code| code.parse::<u16>().ok())
                        .unwrap_or(200);
                    if status_code == 204 || status_code == 304 || (100..200).contains(&status_code)
                    {
                        expected_total = Some(body_start);
                    } else {
                        for line in hdr_str.lines() {
                            if let Some((k, v)) = line.split_once(':')
                                && k.trim().eq_ignore_ascii_case("content-length")
                                && let Ok(cl) = v.trim().parse::<usize>()
                            {
                                let total = body_start.saturating_add(cl);
                                if total > MAX_CLASH_RESPONSE_BYTES {
                                    return Err(std::io::Error::new(
                                        std::io::ErrorKind::InvalidData,
                                        "clash response Content-Length exceeds 16 MiB limit",
                                    ));
                                }
                                expected_total = Some(total);
                                break;
                            }
                        }
                    }
                }
                if let Some(exp) = expected_total
                    && buf.len() >= exp
                {
                    break;
                }
            }
            Ok::<(), std::io::Error>(())
        };
        let read_timeout = clash_request_read_timeout(method, path, body);
        tokio::time::timeout(read_timeout, read_fut).await??;
        let raw = String::from_utf8_lossy(&buf);
        let (head_part, json_part) = raw.split_once("\r\n\r\n").unwrap_or(("", "{}"));
        let status_code = head_part
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse::<u16>().ok())
            .unwrap_or(200);
        if status_code >= 400 {
            anyhow::bail!(
                "clash api {method} {path} returned HTTP {status_code}: {}",
                json_part.trim()
            );
        }
        let trimmed = json_part.trim();
        let raw_body = if trimmed.is_empty() {
            "{}".to_string()
        } else {
            trimmed.to_string()
        };
        Ok((raw_body, observation, switch_groups, started))
    }

    #[cfg(not(feature = "switch-history"))]
    async fn clash_request_raw_internal(
        &self,
        method: &str,
        path: &str,
        body: Option<&str>,
    ) -> anyhow::Result<String> {
        struct ClashConfig {
            path: String,
            mtime: u128,
            epoch: u64,
            addr: String,
            secret: String,
        }
        static CACHED_CLASH_CRED: std::sync::Mutex<Option<ClashConfig>> =
            std::sync::Mutex::new(None);
        let cur_epoch = CLASH_CRED_EPOCH.load(Ordering::Acquire);

        let (mut addr, mut secret, cfg_path, eff_path) = {
            let d = self.state.data.read().await;
            (
                d.settings.clash_api_addr.clone(),
                d.settings.clash_api_secret.clone(),
                d.settings.core_config_path.clone(),
                Self::effective_core_config_path_for(&self.state, &d.settings),
            )
        };
        let mut candidates = vec![eff_path];
        for p in Self::candidate_runtime_core_config_paths(&cfg_path) {
            if !candidates.contains(&p) {
                candidates.push(p);
            }
        }
        for candidate_path in &candidates {
            let candidate_cfg = candidate_path.to_string_lossy();
            if let Ok(meta) = std::fs::metadata(candidate_path) {
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                if let Ok(guard) = CACHED_CLASH_CRED.lock()
                    && let Some(cached) = guard.as_ref()
                    && cached.epoch == cur_epoch
                    && cached.path == candidate_cfg.as_ref()
                    && cached.mtime == mtime
                    && !cached.addr.is_empty()
                {
                    addr = cached.addr.clone();
                    secret = cached.secret.clone();
                    break;
                }
                if let Ok(raw_cfg) = std::fs::read_to_string(candidate_path)
                    && let Some(val) = crate::yaml_codec::parse_json_or_yaml(&raw_cfg)
                    && let Some((raw_ext, raw_sec)) = crate::yaml_codec::extract_clash_api(&val)
                {
                    let found_addr = if let Some(port) = raw_ext.strip_prefix("0.0.0.0:") {
                        format!("127.0.0.1:{port}")
                    } else if let Some(port) = raw_ext.strip_prefix("[::]:") {
                        format!("127.0.0.1:{port}")
                    } else if let Some(port) = raw_ext.strip_prefix(':') {
                        format!("127.0.0.1:{port}")
                    } else if !raw_ext.is_empty() {
                        raw_ext.to_string()
                    } else {
                        addr.clone()
                    };
                    let found_sec = raw_sec.to_string();
                    addr = found_addr.clone();
                    secret = found_sec.clone();
                    if let Ok(mut guard) = CACHED_CLASH_CRED.lock() {
                        *guard = Some(ClashConfig {
                            path: candidate_cfg.into_owned(),
                            mtime,
                            epoch: cur_epoch,
                            addr: found_addr,
                            secret: found_sec,
                        });
                    }
                    break;
                }
            }
        }
        let mut stream =
            tokio::time::timeout(Duration::from_secs(2), TcpStream::connect(&addr)).await??;
        let _ = stream.set_nodelay(true);
        let body_bytes = body.unwrap_or("").as_bytes();
        let auth_hdr = if secret.is_empty() {
            String::new()
        } else {
            format!("Authorization: Bearer {secret}\r\n")
        };
        let req = format!(
            "{method} {path} HTTP/1.0\r\nHost: {addr}\r\n{auth_hdr}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body_bytes.len()
        );
        stream.write_all(req.as_bytes()).await?;
        if !body_bytes.is_empty() {
            stream.write_all(body_bytes).await?;
        }
        let _ = stream.shutdown().await;
        let mut buf = Vec::with_capacity(8192);
        let read_fut = async {
            let mut chunk = [0u8; 4096];
            loop {
                let n = stream.read(&mut chunk).await?;
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
                if buf.len() > 2 * 1024 * 1024 {
                    break;
                }
            }
            Ok::<(), std::io::Error>(())
        };
        let read_timeout = clash_request_read_timeout(method, path, body);
        tokio::time::timeout(read_timeout, read_fut).await??;
        let raw = String::from_utf8_lossy(&buf);
        let (head_part, json_part) = raw.split_once("\r\n\r\n").unwrap_or(("", "{}"));
        let status_code = head_part
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse::<u16>().ok())
            .unwrap_or(200);
        if status_code >= 400 {
            anyhow::bail!(
                "clash api {method} {path} returned HTTP {status_code}: {}",
                json_part.trim()
            );
        }
        let trimmed = json_part.trim();
        let raw_body = if trimmed.is_empty() {
            "{}".to_string()
        } else {
            trimmed.to_string()
        };
        Ok(raw_body)
    }

    /// Perform an HTTP/1.1 request against the local `tachyon-core` Clash API and return the raw JSON string.
    pub async fn clash_request_raw(
        &self,
        method: &str,
        path: &str,
        body: Option<&str>,
    ) -> anyhow::Result<String> {
        #[cfg(not(feature = "switch-history"))]
        {
            return self.clash_request_raw_internal(method, path, body).await;
        }
        #[cfg(feature = "switch-history")]
        {
            let (raw_body, observation, switch_groups, started) =
                self.clash_request_raw_internal(method, path, body).await?;
            if let (Some((recorder, source, identity)), Some(groups), Some(started)) =
                (observation, switch_groups, started)
                && self.switch_history_core() == Some(identity)
            {
                let raw_clone = raw_body.clone();
                let state_clone = Arc::clone(&self.state);
                tokio::task::spawn_blocking(move || {
                    if let Ok(result) = serde_json::from_str::<Value>(&raw_clone) {
                        let still_same = state_clone.live.try_read().ok().and_then(|live| {
                            live.core_identity
                                .as_ref()
                                .map(|id| (id.pid, id.starttime_ticks))
                        }) == Some(identity);
                        if still_same {
                            recorder.observe(groups, identity, started, source, &result);
                        }
                    }
                });
            }
            Ok(raw_body)
        }
    }

    /// Perform an HTTP/1.1 request against the local `tachyon-core` Clash API.
    pub async fn clash_request(
        &self,
        method: &str,
        path: &str,
        body: Option<&str>,
    ) -> anyhow::Result<Value> {
        #[cfg(not(feature = "switch-history"))]
        {
            let raw_body = self.clash_request_raw_internal(method, path, body).await?;
            Ok(serde_json::from_str::<Value>(&raw_body).unwrap_or_else(|_| json!({})))
        }
        #[cfg(feature = "switch-history")]
        {
            let (raw_body, observation, switch_groups, started) =
                self.clash_request_raw_internal(method, path, body).await?;
            let result = serde_json::from_str::<Value>(&raw_body).unwrap_or_else(|_| json!({}));
            if let (Some((recorder, source, identity)), Some(groups), Some(started)) =
                (observation, switch_groups, started)
                && self.switch_history_core() == Some(identity)
            {
                recorder.observe(groups, identity, started, source, &result);
            }
            Ok(result)
        }
    }

    /// Resolve live Clash API endpoint `(host:port, secret)` from runtime config or store settings.
    pub async fn resolve_clash_endpoint(&self) -> (String, String) {
        let (mut addr, mut secret, cfg_path, eff_path) = {
            let d = self.state.data.read().await;
            (
                d.settings.clash_api_addr.clone(),
                d.settings.clash_api_secret.clone(),
                d.settings.core_config_path.clone(),
                Self::effective_core_config_path_for(&self.state, &d.settings),
            )
        };
        let mut candidates = vec![eff_path];
        for p in Self::candidate_runtime_core_config_paths(&cfg_path) {
            if !candidates.contains(&p) {
                candidates.push(p);
            }
        }
        for candidate_path in &candidates {
            if let Ok(raw_cfg) = std::fs::read_to_string(candidate_path)
                && let Some(val) = crate::yaml_codec::parse_json_or_yaml(&raw_cfg)
                && let Some((raw_ext, raw_sec)) = crate::yaml_codec::extract_clash_api(&val)
            {
                if let Some(port) = raw_ext.strip_prefix("0.0.0.0:") {
                    addr = format!("127.0.0.1:{port}");
                } else if let Some(port) = raw_ext.strip_prefix("[::]:") {
                    addr = format!("127.0.0.1:{port}");
                } else if let Some(port) = raw_ext.strip_prefix(':') {
                    addr = format!("127.0.0.1:{port}");
                } else if !raw_ext.is_empty() {
                    addr = raw_ext.to_string();
                }
                secret = raw_sec.to_string();
                break;
            }
        }
        (addr, secret)
    }

    pub async fn get_core_health(&self) -> anyhow::Result<Value> {
        self.clash_request("GET", "/tachyon/health", None).await
    }

    pub async fn get_core_anomalies(&self) -> anyhow::Result<Value> {
        self.clash_request("GET", "/tachyon/anomalies", None).await
    }

    pub async fn get_core_recent_logs(&self, level: &str, limit: usize) -> anyhow::Result<Value> {
        let lvl = encode_query_component(level);
        let path = format!("/tachyon/logs/recent?level={lvl}&limit={limit}");
        self.clash_request("GET", &path, None).await
    }

    pub async fn get_core_config_state(&self) -> anyhow::Result<Value> {
        self.clash_request("GET", "/tachyon/config-state", None)
            .await
    }

    pub async fn get_core_flight_filtered(
        &self,
        only_failed: bool,
        outbound: Option<&str>,
        limit: usize,
    ) -> anyhow::Result<Value> {
        self.get_core_flight_query(only_failed, outbound, None, None, None, None, limit)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn get_core_flight_query(
        &self,
        only_failed: bool,
        outbound: Option<&str>,
        inbound: Option<&str>,
        host: Option<&str>,
        auth_user: Option<&str>,
        since_ms: Option<u64>,
        limit: usize,
    ) -> anyhow::Result<Value> {
        let mut path = format!("/tachyon/flight?only_failed={only_failed}&limit={limit}");
        for (key, val) in [
            ("outbound", outbound),
            ("inbound", inbound),
            ("host", host),
            ("auth_user", auth_user),
        ] {
            if let Some(v) = val.map(str::trim).filter(|s| !s.is_empty()) {
                path.push('&');
                path.push_str(key);
                path.push('=');
                path.push_str(&encode_query_component(v));
            }
        }
        if let Some(ts) = since_ms.filter(|&v| v > 0) {
            path.push_str(&format!("&since_ms={ts}"));
        }
        self.clash_request("GET", &path, None).await
    }

    pub async fn flush_core_dns(&self, scope: &str) -> anyhow::Result<Value> {
        let body = json!({ "scope": scope }).to_string();
        self.clash_request("POST", "/tachyon/dns/flush", Some(&body))
            .await
    }

    pub async fn reset_core_outbound(
        &self,
        tag: &str,
        close_sessions: bool,
        stalled_only_ms: Option<u64>,
    ) -> anyhow::Result<Value> {
        let mut obj = json!({
            "tag": tag,
            "close_sessions": close_sessions,
        });
        if let Some(ms) = stalled_only_ms
            && let Some(map) = obj.as_object_mut()
        {
            map.insert("stalled_only_ms".to_string(), json!(ms));
        }
        self.clash_request("POST", "/tachyon/outbound/reset", Some(&obj.to_string()))
            .await
    }

    pub async fn kick_core_filtered(
        &self,
        inbound: Option<&str>,
        user: Option<&str>,
        outbound: Option<&str>,
        only_stalled_ms: Option<u64>,
    ) -> anyhow::Result<Value> {
        let mut obj = serde_json::Map::new();
        if let Some(v) = inbound.filter(|s| !s.is_empty()) {
            obj.insert("inbound".to_string(), json!(v));
        }
        if let Some(v) = user.filter(|s| !s.is_empty()) {
            obj.insert("user".to_string(), json!(v));
        }
        if let Some(v) = outbound.filter(|s| !s.is_empty()) {
            obj.insert("outbound".to_string(), json!(v));
        }
        if let Some(ms) = only_stalled_ms {
            obj.insert("only_stalled_ms".to_string(), json!(ms));
        }
        self.clash_request(
            "POST",
            "/tachyon/kick",
            Some(&Value::Object(obj).to_string()),
        )
        .await
    }

    /// Dry-run hot-reload feasibility (`POST /tachyon/reload-plan`).
    pub async fn plan_core_reload(&self, body: &str) -> anyhow::Result<Value> {
        self.clash_request("POST", "/tachyon/reload-plan", Some(body))
            .await
    }

    /// Preview whether applying the current store will be `noop`, `in_place` (zero-downtime), or `restart_required`.
    #[inline(never)]
    pub async fn preview_reload_plan_for_store(
        &self,
        store: &crate::store::RouterStoreData,
    ) -> Value {
        let wan6 = crate::store::probe_wan6_runtime_state();
        let (mut cfg_val, _) =
            boxed_fut(|| self.compile_or_safe_minimal_with_wan6(store, Some(wan6.wan6_available)))
                .await;
        let target_path = Self::effective_core_config_path_for(&self.state, &store.settings);
        let body = if crate::store::is_yaml_store_path(&target_path) {
            let v1 = match crate::yaml_codec::compile_legacy_ir_to_tachyon_v1_with_overlay(
                &cfg_val,
                &store.settings.core_overlay_path,
            ) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("[tachyon] overlay apply skipped in reload-plan: {e:#}");
                    crate::yaml_codec::migrate_legacy_json_to_tachyon_v1(&cfg_val)
                }
            };
            json!({
                "path": target_path.to_string_lossy(),
                "payload": crate::yaml_codec::to_yaml_string(&v1),
            })
            .to_string()
        } else {
            if let Err(e) = crate::yaml_codec::apply_overlay_file_to_value(
                &mut cfg_val,
                &store.settings.core_overlay_path,
            ) {
                eprintln!("[tachyon] overlay apply skipped in reload-plan: {e:#}");
            }
            json!({
                "path": target_path.to_string_lossy(),
                "config": cfg_val,
            })
            .to_string()
        };
        let core_running = { self.state.live.read().await.core_running };
        let static_plan = crate::transaction::analyze_config_plan(store);
        if core_running && let Ok(mut plan) = boxed_fut(|| self.plan_core_reload(&body)).await {
            let mode = plan
                .get("mode")
                .and_then(Value::as_str)
                .unwrap_or("in_place")
                .to_string();
            let in_place = plan
                .get("in_place")
                .and_then(Value::as_bool)
                .unwrap_or_else(|| mode != "restart_required");
            if let Some(obj) = plan.as_object_mut() {
                obj.insert("ok".into(), json!(true));
                obj.insert("core_running".into(), json!(true));
                obj.insert(
                    "zero_downtime".into(),
                    json!(in_place || mode == "noop" || mode == "in_place"),
                );
                obj.insert("static_plan".into(), json!(static_plan));
            }
            return plan;
        }
        let candidate_digest = crate::watchdog::compute_config_digest(&cfg_val);
        let current_digest = { self.state.live.read().await.applied_config_digest.clone() };
        let changed = current_digest.is_empty() || current_digest != candidate_digest;
        json!({
            "ok": true,
            "core_running": core_running,
            "mode": if !core_running { "stopped" } else if !changed { "noop" } else { "in_place" },
            "in_place": core_running,
            "zero_downtime": core_running && !changed,
            "changed": changed,
            "current_digest": current_digest,
            "candidate_digest": candidate_digest,
            "reasons": [],
            "changed_sections": [],
            "static_plan": static_plan,
        })
    }

    /// Query active Clash mode and full `mode-list` (including custom slugs) via `GET /configs`.
    pub async fn get_clash_mode_info(&self) -> Value {
        let (stored_mode, mut configured_modes) = {
            let d = self.state.data.read().await;
            let mut modes: Vec<String> = vec![
                "rule".to_string(),
                "global".to_string(),
                "direct".to_string(),
            ];
            let push_m = |list: &mut Vec<String>, s: &str| {
                let t = s.trim();
                if !t.is_empty() && !list.iter().any(|x| x.eq_ignore_ascii_case(t)) {
                    list.push(t.to_string());
                }
            };
            push_m(&mut modes, &d.settings.clash_mode);
            for sec in &d.sections {
                for m in &sec.clash_modes {
                    push_m(&mut modes, m);
                }
            }
            for cond in &d.conditions {
                for m in &cond.clash_modes {
                    push_m(&mut modes, m);
                }
            }
            (
                if d.settings.clash_mode.trim().is_empty() {
                    "rule".to_string()
                } else {
                    d.settings.clash_mode.trim().to_string()
                },
                modes,
            )
        };
        if let Ok(cfg) = self.clash_request("GET", "/configs", None).await {
            let live_mode = cfg
                .get("mode")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| stored_mode.clone());
            if let Some(arr) = cfg.get("mode-list").and_then(Value::as_array) {
                for v in arr {
                    if let Some(s) = v.as_str().map(str::trim).filter(|s| !s.is_empty())
                        && !configured_modes.iter().any(|x| x.eq_ignore_ascii_case(s))
                    {
                        configured_modes.push(s.to_string());
                    }
                }
            }
            return json!({
                "ok": true,
                "mode": live_mode,
                "mode_list": configured_modes,
                "live": true,
            });
        }
        json!({
            "ok": true,
            "mode": stored_mode,
            "mode_list": configured_modes,
            "live": false,
        })
    }

    /// Instantly switch `clash_mode` via `PATCH /configs` without restarting or regenerating config.
    pub async fn set_clash_mode(&self, mode: &str) -> anyhow::Result<Value> {
        let slug = mode.trim();
        if slug.is_empty() {
            anyhow::bail!("clash mode cannot be empty");
        }
        let core_running = { self.state.live.read().await.core_running };
        if core_running {
            let payload = json!({ "mode": slug }).to_string();
            self.clash_request("PATCH", "/configs", Some(&payload))
                .await?;
        }
        {
            let mut d = self.state.data.write().await;
            d.settings.clash_mode = slug.to_string();
        }
        let _ = self.state.save().await;
        let cur = self.state.data.read().await.clone();
        crate::ubus_bridge::sync_from_store_to_json_and_cache(&cur);
        Ok(json!({
            "ok": true,
            "mode": slug,
            "live": core_running,
        }))
    }

    /// Fetch raw Prometheus metrics text from `tachyon-core` (`GET /metrics`).
    pub async fn get_core_metrics(&self) -> anyhow::Result<String> {
        self.clash_request_raw("GET", "/metrics", None).await
    }

    /// Fetch an outbound share URI directly from `tachyon-core` (`GET /proxies/{name}/link`).
    pub async fn get_proxy_link(&self, tag: &str) -> anyhow::Result<Value> {
        let clean = tag.trim();
        if clean.is_empty() {
            anyhow::bail!("proxy tag is required");
        }
        let encoded = crate::store::url_encode_component(clean);
        self.clash_request("GET", &format!("/proxies/{encoded}/link"), None)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build_probe_tls_args(
        target: &str,
        ip: Option<&str>,
        sni: Option<&str>,
        port: Option<u16>,
        fingerprint: Option<&str>,
        http_get: Option<&str>,
        routing_mark: Option<&str>,
        timeout_ms: Option<u64>,
    ) -> Vec<String> {
        let mut args = vec!["probe-tls".to_string(), target.trim().to_string()];
        if let Some(v) = ip.map(str::trim).filter(|s| !s.is_empty()) {
            args.push("--ip".into());
            args.push(v.into());
        }
        if let Some(v) = sni.map(str::trim).filter(|s| !s.is_empty()) {
            args.push("--sni".into());
            args.push(v.into());
        }
        if let Some(p) = port.filter(|&p| p > 0) {
            args.push("--port".into());
            args.push(p.to_string());
        }
        if let Some(v) = fingerprint.map(str::trim).filter(|s| !s.is_empty()) {
            args.push("--fingerprint".into());
            args.push(v.into());
        }
        if let Some(v) = http_get.map(str::trim).filter(|s| !s.is_empty()) {
            args.push("--http-get".into());
            args.push(v.into());
        }
        if let Some(v) = routing_mark.map(str::trim).filter(|s| !s.is_empty()) {
            args.push("--routing-mark".into());
            args.push(v.into());
        }
        if let Some(ms) = timeout_ms.filter(|&m| m > 0) {
            args.push("--timeout-ms".into());
            args.push(ms.to_string());
        }
        args.push("--format".into());
        args.push("json".into());
        args
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build_subscription_benchmark_args(
        source_or_url: &str,
        probe_url: Option<&str>,
        rounds: Option<u32>,
        timeout_ms: Option<u64>,
        concurrency: Option<u32>,
        download_url: Option<&str>,
        download_bytes: Option<u64>,
        top: Option<u32>,
    ) -> Vec<String> {
        let mut args = vec!["subscription".to_string(), "benchmark".to_string()];
        let target = source_or_url.trim();
        if !target.is_empty() {
            args.push(target.to_string());
        }
        if let Some(v) = probe_url.map(str::trim).filter(|s| !s.is_empty()) {
            args.push("--url".into());
            args.push(v.into());
        }
        if let Some(n) = rounds.filter(|&n| n > 0) {
            args.push("--rounds".into());
            args.push(n.to_string());
        }
        if let Some(ms) = timeout_ms.filter(|&ms| ms > 0) {
            args.push("--timeout".into());
            args.push(ms.to_string());
        }
        if let Some(c) = concurrency.filter(|&c| c > 0) {
            args.push("--concurrency".into());
            args.push(c.to_string());
        }
        if let Some(dl) = download_url.map(str::trim).filter(|s| !s.is_empty()) {
            args.push("--download-url".into());
            args.push(dl.into());
        }
        if let Some(bytes) = download_bytes.filter(|&b| b > 0) {
            args.push("--download-bytes".into());
            args.push(bytes.to_string());
        }
        if let Some(t) = top.filter(|&t| t > 0) {
            args.push("--top".into());
            args.push(t.to_string());
        }
        args.push("--format".into());
        args.push("json".into());
        args
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn probe_tls_cli_json(
        &self,
        target: &str,
        ip: Option<&str>,
        sni: Option<&str>,
        port: Option<u16>,
        fingerprint: Option<&str>,
        http_get: Option<&str>,
        routing_mark: Option<&str>,
        timeout_ms: Option<u64>,
    ) -> anyhow::Result<Value> {
        let clean_target = target.trim();
        if clean_target.is_empty() {
            anyhow::bail!("probe-tls target host is required");
        }
        let bin = self.resolve_bin_path().await;
        if !Path::new(&bin).exists() {
            anyhow::bail!("tachyon-core binary not found at '{bin}'");
        }
        let args = Self::build_probe_tls_args(
            clean_target,
            ip,
            sni,
            port,
            fingerprint,
            http_get,
            routing_mark,
            timeout_ms,
        );
        let mut cmd = Command::new(&bin);
        cmd.args(&args);
        let budget = Duration::from_millis(
            timeout_ms
                .unwrap_or(5000)
                .saturating_add(6000)
                .clamp(5000, 30_000),
        );
        let out = Self::run_command_output_with_timeout(&mut cmd, budget).await?;
        let stdout_str = String::from_utf8_lossy(&out.stdout);
        if let Ok(parsed) = serde_json::from_str::<Value>(stdout_str.trim()) {
            return Ok(parsed);
        }
        let stderr_str = String::from_utf8_lossy(&out.stderr);
        anyhow::bail!(
            "probe-tls failed (exit={:?}): {}",
            out.status.code(),
            stderr_str.trim()
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn benchmark_subscription_cli_json(
        &self,
        source_or_url: &str,
        probe_url: Option<&str>,
        rounds: Option<u32>,
        timeout_ms: Option<u64>,
        concurrency: Option<u32>,
        download_url: Option<&str>,
        download_bytes: Option<u64>,
        top: Option<u32>,
    ) -> anyhow::Result<Value> {
        let bin = self.resolve_bin_path().await;
        if !Path::new(&bin).exists() {
            anyhow::bail!("tachyon-core binary not found at '{bin}'");
        }
        let clean = source_or_url.trim();
        let mut stdin_payload: Option<String> = None;
        let mut cli_target = clean.to_string();

        if !clean.is_empty() && !clean.contains("://") && !Path::new(clean).exists() {
            let d = self.state.data.read().await;
            if let Some(src) = d.outbound_sources.iter().find(|s| s.id == clean) {
                let mut links = Vec::new();
                for l in &src.proxy_links {
                    if !l.trim().is_empty() {
                        links.push(l.trim().to_string());
                    }
                }
                for node in &src.cached_nodes {
                    if !node.raw_uri.trim().is_empty() {
                        links.push(node.raw_uri.trim().to_string());
                    }
                }
                if !links.is_empty() {
                    cli_target = "-".to_string();
                    stdin_payload = Some(links.join("\n"));
                } else if !src.cached_nodes.is_empty() {
                    let obs: Vec<Value> = src
                        .cached_nodes
                        .iter()
                        .filter(|n| n.outbound_json.is_object())
                        .map(|n| n.outbound_json.clone())
                        .collect();
                    if !obs.is_empty() {
                        cli_target = "-".to_string();
                        stdin_payload = Some(json!({ "outbounds": obs }).to_string());
                    }
                }
                if stdin_payload.is_none()
                    && let Some(u) = src.subscription_urls.iter().find(|u| !u.trim().is_empty())
                {
                    cli_target = u.trim().to_string();
                } else if stdin_payload.is_none() && !src.outbound_jsons.is_empty() {
                    let arr: Vec<Value> = src
                        .outbound_jsons
                        .iter()
                        .filter_map(|raw| serde_json::from_str::<Value>(raw).ok())
                        .collect();
                    if !arr.is_empty() {
                        cli_target = "-".to_string();
                        stdin_payload = Some(json!({ "outbounds": arr }).to_string());
                    }
                }
            }
        }
        if cli_target.is_empty() {
            anyhow::bail!("subscription source, URL, or file path is required");
        }

        let args = Self::build_subscription_benchmark_args(
            &cli_target,
            probe_url,
            rounds,
            timeout_ms,
            concurrency,
            download_url,
            download_bytes,
            top,
        );
        let mut cmd = Command::new(&bin);
        cmd.args(&args);
        let budget = Duration::from_secs(90);
        let out = Self::run_command_stdin_output_with_timeout(
            &mut cmd,
            stdin_payload.as_deref().map(str::as_bytes),
            budget,
        )
        .await?;
        let stdout_str = String::from_utf8_lossy(&out.stdout);
        if let Ok(mut parsed) = serde_json::from_str::<Value>(stdout_str.trim()) {
            if let Some(obj) = parsed.as_object_mut() {
                obj.entry("ok".to_string()).or_insert_with(|| json!(true));
            }
            return Ok(parsed);
        }
        let stderr_str = String::from_utf8_lossy(&out.stderr);
        anyhow::bail!(
            "subscription benchmark failed (exit={:?}): {}",
            out.status.code(),
            stderr_str.trim()
        )
    }

    pub async fn set_core_log_level(
        &self,
        level: &str,
        ttl_sec: Option<u64>,
    ) -> anyhow::Result<Value> {
        let mut obj = json!({ "log-level": crate::store::normalize_core_log_level(level) });
        if let Some(ttl) = ttl_sec
            && let Some(map) = obj.as_object_mut()
        {
            map.insert("ttl_sec".to_string(), json!(ttl));
        }
        self.clash_request("PATCH", "/configs", Some(&obj.to_string()))
            .await
    }

    /// Trigger Wake-on-LAN via `tachyon-core` (`POST /tachyon/wol`) or direct UDP magic packet broadcast.
    pub async fn send_wake_on_lan(&self, mac: &str, interface: &str) -> anyhow::Result<()> {
        let payload = json!({
            "mac": mac,
            "interface": interface
        })
        .to_string();
        if self
            .clash_request("POST", "/tachyon/wol", Some(&payload))
            .await
            .is_ok()
        {
            return Ok(());
        }
        send_magic_packet_udp(mac).await
    }

    // URLTest / Fallback groups in tachyon-core manage outbound selection internally and reject PUT /proxies/{name}.
    pub async fn probe_nodes_rtt_list(&self, tags: &[String]) -> HashMap<String, u32> {
        let mut seen = HashSet::new();
        let mut unique_tags = Vec::with_capacity(tags.len());
        for t in tags {
            let trimmed = t.trim();
            if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
                unique_tags.push(trimmed.to_string());
            }
        }
        let mut results = HashMap::new();
        if unique_tags.is_empty() {
            return results;
        }
        let latency_url = {
            let d = self.state.data.read().await;
            d.settings.latency_test_url.clone()
        };
        let encoded_url = crate::store::url_encode_component(&latency_url);
        let mut fallback_tags = Vec::new();
        let mut core_unreachable = false;
        for chunk in unique_tags.chunks(64) {
            let batch_body = json!({
                "names": chunk,
                "url": latency_url,
                "timeout": 3500
            })
            .to_string();
            match self
                .clash_request("POST", "/tachyon/delay-batch", Some(&batch_body))
                .await
            {
                Ok(resp) => {
                    if let Some(obj) = resp.get("results").and_then(Value::as_object) {
                        for (tag, val) in obj {
                            if let Some(ms) = val.get("delay").and_then(Value::as_u64)
                                && ms > 0
                            {
                                results.insert(tag.clone(), ms as u32);
                            }
                        }
                    } else {
                        fallback_tags.extend(chunk.iter().cloned());
                    }
                }
                Err(e) => {
                    let msg = e.to_string().to_ascii_lowercase();
                    if msg.contains("refused")
                        || msg.contains("timed out")
                        || msg.contains("connect")
                    {
                        core_unreachable = true;
                        break;
                    }
                    fallback_tags.extend(chunk.iter().cloned());
                }
            }
        }

        if !core_unreachable && !fallback_tags.is_empty() {
            for tag in fallback_tags {
                let path = format!(
                    "/proxies/{}/delay?url={encoded_url}&timeout=3500",
                    crate::store::url_encode_component(&tag)
                );
                if let Ok(resp) = self.clash_request("GET", &path, None).await
                    && let Some(ms) = resp.get("delay").and_then(Value::as_u64)
                    && ms > 0
                {
                    results.insert(tag, ms as u32);
                }
            }
        }

        {
            let mut live = self.state.live.write().await;
            for tag in &unique_tags {
                if let Some(&ms) = results.get(tag) {
                    if live.node_latencies_ms.contains_key(tag)
                        || live.node_latencies_ms.len() < MAX_NODE_LATENCIES
                    {
                        live.node_latencies_ms.insert(tag.clone(), ms);
                    }
                } else {
                    live.node_latencies_ms.remove(tag);
                }
            }
        }

        results
    }

    pub(crate) fn should_probe_clash_proxy_entry(tag: &str, kind: &str, has_all: bool) -> bool {
        if has_all {
            return false;
        }
        let kind_lc = kind.trim().to_ascii_lowercase();
        if kind_lc == "direct" {
            return tag == "direct";
        }
        if matches!(
            kind_lc.as_str(),
            "selector"
                | "urltest"
                | "fallback"
                | "loadbalance"
                | "load-balance"
                | "priority"
                | "reject"
                | "block"
                | "compatible"
                | "pass"
                | "dns"
        ) {
            return false;
        }
        tag != "lo-direct-out" && tag != "lan-direct-out" && !tag.starts_with("iface-")
    }

    /// Run parallel RTT latency checks across all configured proxy nodes,
    /// delegating strictly to `tachyon-core` (`/tachyon/delay-batch` / `/proxies/:name/delay`).
    pub async fn probe_all_nodes_rtt(&self) -> HashMap<String, u32> {
        let mut names = {
            let d = self.state.data.read().await;
            let mut list = Vec::new();
            for src in &d.outbound_sources {
                for n in &src.cached_nodes {
                    list.push(n.tag.clone());
                }
                for (i, link) in src.proxy_links.iter().enumerate() {
                    if let Some(n) = config_gen::parse_proxy_uri(link, i) {
                        list.push(n.tag);
                    }
                }
                for (tag, out_val, visible) in config_gen::build_source_outbounds(src) {
                    if visible && out_val.get("type").and_then(Value::as_str) != Some("urltest") {
                        list.push(tag);
                    }
                }
            }
            list
        };
        if let Ok(px) = self.clash_request("GET", "/proxies", None).await
            && let Some(map) = px.get("proxies").and_then(Value::as_object)
        {
            for (tag, info) in map {
                let kind = info.get("type").and_then(Value::as_str).unwrap_or("");
                if Self::should_probe_clash_proxy_entry(tag, kind, info.get("all").is_some()) {
                    names.push(tag.clone());
                }
            }
        }
        self.probe_nodes_rtt_list(&names).await
    }

    /// Probe RTT for a single node via `tachyon-core` `GET /proxies/:name/delay`.
    pub async fn probe_single_node_rtt(&self, tag: &str) -> u32 {
        let latency_url = {
            let d = self.state.data.read().await;
            d.settings.latency_test_url.clone()
        };
        let encoded = crate::store::url_encode_component(tag);
        let encoded_url = crate::store::url_encode_component(&latency_url);
        let path = format!("/proxies/{encoded}/delay?url={encoded_url}&timeout=3500");
        if let Ok(resp) = self.clash_request("GET", &path, None).await
            && let Some(ms) = resp.get("delay").and_then(Value::as_u64)
            && ms > 0
        {
            let ms_u32 = ms as u32;
            self.state
                .live
                .write()
                .await
                .node_latencies_ms
                .insert(tag.to_string(), ms_u32);
            return ms_u32;
        }
        self.state.live.write().await.node_latencies_ms.remove(tag);
        0
    }

    /// Pure end-to-end delay probe via `tachyon-core` `GET /proxies/:name/delay` with NO raw TCP fallback.
    /// Used by Layer-2 Priority restore confirmation so broken-tunnel nodes whose TCP port accepts connections
    /// never trigger premature failover restoration.
    #[cfg(feature = "monitoring-full")]
    pub async fn probe_single_node_e2e_delay(&self, tag: &str) -> u32 {
        self.probe_single_node_e2e_delay_with_url(tag, None).await
    }

    #[cfg(feature = "monitoring-full")]
    pub async fn probe_single_node_e2e_delay_with_url(
        &self,
        tag: &str,
        url_override: Option<&str>,
    ) -> u32 {
        let latency_url = match url_override.map(str::trim).filter(|s| !s.is_empty()) {
            Some(url) => url.to_string(),
            None => {
                let d = self.state.data.read().await;
                d.settings.latency_test_url.clone()
            }
        };
        let encoded = crate::store::url_encode_component(tag);
        let encoded_url = crate::store::url_encode_component(&latency_url);
        let path = format!("/proxies/{encoded}/delay?url={encoded_url}&timeout=3500");
        if let Ok(resp) = self.clash_request("GET", &path, None).await
            && let Some(ms) = resp.get("delay").and_then(Value::as_u64)
            && ms > 0
        {
            let ms_u32 = ms as u32;
            let mut live = self.state.live.write().await;
            if live.node_latencies_ms.len() < 1024 || live.node_latencies_ms.contains_key(tag) {
                live.node_latencies_ms.insert(tag.to_string(), ms_u32);
            }
            return ms_u32;
        }
        self.state.live.write().await.node_latencies_ms.remove(tag);
        0
    }

    /// Probe exit IP of a specific outbound node via `tachyon-core` `GET /proxies/:name/exit`.
    pub async fn probe_node_exit_ip(&self, tag: &str) -> Value {
        let encoded = crate::store::url_encode_component(tag);
        self.clash_request(
            "GET",
            &format!("/proxies/{encoded}/exit?timeout=6000"),
            None,
        )
        .await
        .unwrap_or_else(|e| json!({"ok": false, "error": e.to_string()}))
    }

    /// Parse raw subscription content (base64 or newline-separated proxy URIs) into `ParsedProxyNode`s.
    pub fn parse_subscription_payload(raw: &str) -> Vec<ParsedProxyNode> {
        Self::parse_subscription_payload_with_stats(raw).0
    }

    /// Unwrap deep-link subscription wrappers (`happ://add/`, `v2raytun://import/`, `incy://add/`,
    /// `hiddify://import/`, `clash://install-config?url=`, `sing-box://import-remote-profile?url=`,
    /// `ssconf://`, `sub://`, and trailing `" | label"` suffixes).
    pub(crate) fn unwrap_subscription_entry(raw: &str) -> String {
        let mut cur = raw.trim_start_matches('\u{feff}').trim().to_string();
        if let Some((left, _)) = cur.split_once(" | ") {
            let l = left.trim();
            if l.contains("://") || l.starts_with("fptn:") || l.starts_with("fptnb:") {
                cur = l.to_string();
            }
        }
        for _ in 0..4 {
            let trimmed = cur.trim();
            let lc = trimmed.to_ascii_lowercase();
            let mut next: Option<String> = None;
            for prefix in [
                "happ://add/",
                "happ://import/",
                "happ://sub/",
                "v2raytun://import/",
                "v2raytun://add/",
                "incy://add/",
                "incy://import/",
                "hiddify://import/",
                "hiddify://add/",
                "v2rayn://import/",
                "v2rayn://add/",
                "v2rayng://import/",
                "v2rayng://add/",
                "shadowrocket://add/",
                "shadowrocket://import/",
                "streisand://import/",
                "streisand://add/",
                "nekobox://import/",
                "nekobox://add/",
                "amnezia://import/",
                "amnezia://add/",
            ] {
                if lc.starts_with(prefix) {
                    let rest = trimmed[prefix.len()..].trim();
                    let decoded = if rest.contains('%') && !rest.contains("://") {
                        config_gen::url_decode_percent(rest)
                    } else {
                        rest.to_string()
                    };
                    if !decoded.is_empty() {
                        next = Some(decoded);
                    }
                    break;
                }
            }
            if next.is_none()
                && (lc.starts_with("clash://install-config")
                    || lc.starts_with("clashmeta://install-config")
                    || lc.starts_with("clash-verge://install-config")
                    || lc.starts_with("mihomo://install-config")
                    || lc.starts_with("flclash://install-config")
                    || lc.starts_with("karing://install-config")
                    || lc.starts_with("sing-box://import-remote-profile")
                    || lc.starts_with("v2rayng://install-config")
                    || lc.starts_with("v2rayng://install-sub")
                    || lc.starts_with("v2rayn://install-config")
                    || lc.starts_with("v2rayn://install-sub")
                    || lc.starts_with("nekobox://install-config"))
                && let Some((_, q)) = trimmed.split_once('?')
            {
                for pair in q.split('&') {
                    if let Some((k, v)) = pair.split_once('=')
                        && k.trim().eq_ignore_ascii_case("url")
                    {
                        let decoded = config_gen::url_decode_percent(v.trim());
                        if !decoded.is_empty() {
                            next = Some(decoded);
                        }
                        break;
                    }
                }
            }
            if next.is_none() && lc.starts_with("ssconf://") {
                let rest = trimmed["ssconf://".len()..].trim();
                if rest.starts_with("http://") || rest.starts_with("https://") {
                    next = Some(rest.to_string());
                } else if !rest.is_empty() {
                    next = Some(format!("https://{rest}"));
                }
            }
            if next.is_none() && lc.starts_with("sub://") {
                let rest = trimmed["sub://".len()..].trim();
                if rest.starts_with("http://") || rest.starts_with("https://") {
                    next = Some(rest.to_string());
                } else {
                    let (b64_part, _) = rest.split_once('#').unwrap_or((rest, ""));
                    if let Some(decoded) = decode_base64_flex_bytes(b64_part)
                        && let Ok(url_str) = String::from_utf8(decoded)
                        && !url_str.trim().is_empty()
                    {
                        next = Some(url_str.trim().to_string());
                    }
                }
            }
            match next {
                Some(n) if n != cur => cur = n,
                _ => break,
            }
        }
        cur
    }

    /// Parse raw subscription content into usable nodes and return `(nodes, dropped_invalid_stubs)`.
    pub(crate) fn parse_subscription_payload_with_stats(
        raw: &str,
    ) -> (Vec<ParsedProxyNode>, usize) {
        let (nodes, stubs, _skipped) = Self::parse_subscription_payload_depth_full(raw, 0);
        (nodes, stubs)
    }

    pub(crate) fn parse_subscription_payload_with_full_stats(
        raw: &str,
    ) -> (Vec<ParsedProxyNode>, usize, usize) {
        Self::parse_subscription_payload_depth_full(raw, 0)
    }

    /// Parse raw subscription content returning `(nodes, dropped_invalid_stubs, malformed_lines)`.
    #[cfg(test)]
    pub(crate) fn parse_subscription_payload_detailed(
        raw: &str,
    ) -> (Vec<ParsedProxyNode>, usize, usize) {
        let (nodes, stubs, _dropped_total, unparsed_skipped) =
            Self::parse_subscription_payload_depth_all(raw, 0);
        (nodes, stubs, unparsed_skipped)
    }

    fn parse_subscription_payload_all_stats(
        raw: &str,
    ) -> (Vec<ParsedProxyNode>, usize, usize, usize) {
        let (nodes, stubs, dropped_total, unparsed_skipped) =
            Self::parse_subscription_payload_depth_all(raw, 0);
        (
            nodes,
            stubs,
            unparsed_skipped,
            dropped_total + unparsed_skipped,
        )
    }

    fn is_proxy_uri_or_token_line(line: &str) -> bool {
        let lc = line.trim().to_ascii_lowercase();
        lc.starts_with("fptn:")
            || lc.starts_with("fptnb:")
            || [
                "vless://",
                "vmess://",
                "trojan://",
                "ss://",
                "ssr://",
                "hysteria2://",
                "hy2://",
                "tuic://",
                "wg://",
                "awg://",
                "socks://",
                "socks5://",
                "http://",
                "https://",
                "warp://",
                "anytls://",
                "snell://",
                "naive+https://",
                "masque://",
            ]
            .iter()
            .any(|p| lc.starts_with(p))
    }

    fn partition_ini_and_uri_lines(raw: &str) -> (String, Vec<String>) {
        let mut ini_lines: Vec<&str> = Vec::new();
        let mut uri_lines: Vec<String> = Vec::new();
        let mut in_ini = false;
        for line in raw.lines() {
            let t = line.trim();
            if t.eq_ignore_ascii_case("[interface]") || t.eq_ignore_ascii_case("[peer]") {
                in_ini = true;
                ini_lines.push(line);
                continue;
            }
            if in_ini {
                if Self::is_proxy_uri_or_token_line(t) {
                    in_ini = false;
                    uri_lines.push(t.to_string());
                } else {
                    ini_lines.push(line);
                }
            } else if !t.is_empty() && !t.starts_with('#') && !t.starts_with("//") {
                uri_lines.push(t.to_string());
            }
        }
        (ini_lines.join("\n"), uri_lines)
    }

    fn parse_subscription_payload_depth_full(
        raw: &str,
        depth: usize,
    ) -> (Vec<ParsedProxyNode>, usize, usize) {
        let (nodes, stubs, dropped_total, unparsed_skipped) =
            Self::parse_subscription_payload_depth_all(raw, depth);
        (nodes, stubs, dropped_total + unparsed_skipped)
    }

    fn parse_subscription_payload_depth_all(
        raw: &str,
        depth: usize,
    ) -> (Vec<ParsedProxyNode>, usize, usize, usize) {
        if depth > 4 {
            return (Vec::new(), 0, 0, 0);
        }
        let cleaned_bom = raw.trim_start_matches('\u{feff}').trim();
        if cleaned_bom.is_empty() {
            return (Vec::new(), 0, 0, 0);
        }

        let unwrapped = Self::unwrap_subscription_entry(cleaned_bom);
        if unwrapped != cleaned_bom {
            return Self::parse_subscription_payload_depth_all(&unwrapped, depth + 1);
        }

        let stripped_body = strip_subscription_comment_wrapper(cleaned_bom);
        let candidate_str = if !stripped_body.is_empty() {
            stripped_body
        } else {
            cleaned_bom
        };

        let mut out: Vec<ParsedProxyNode> = Vec::new();
        let mut unparsed_skipped = 0usize;
        let candidate_lc = candidate_str.to_ascii_lowercase();
        if candidate_lc.starts_with("fptn:")
            || candidate_lc.starts_with("fptnb:")
            || candidate_lc.starts_with("fptn://")
            || candidate_lc.starts_with("fptnb://")
        {
            out = config_gen::parse_fptn_token_nodes(candidate_str);
        }

        if out.is_empty() && looks_like_wireguard_ini_payload(candidate_str) {
            let (ini_part, extra_uri_lines) = Self::partition_ini_and_uri_lines(candidate_str);
            let wg_pairs = config_gen::parse_amnezia_conf_outbounds_with_prefix("wg", &ini_part);
            for (tag, val) in wg_pairs {
                let server = val
                    .get("server")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let server_port = val
                    .get("server_port")
                    .and_then(Value::as_u64)
                    .unwrap_or(51820) as u16;
                out.push(ParsedProxyNode {
                    country: config_gen::detect_country_code(&tag),
                    tag,
                    protocol: "wireguard".to_string(),
                    server,
                    server_port,
                    raw_uri: "wgconf:inline".to_string(),
                    outbound_json: val,
                });
            }
            for (idx, t) in extra_uri_lines.iter().enumerate() {
                let fptn_nodes = config_gen::parse_fptn_token_nodes(t);
                if !fptn_nodes.is_empty() {
                    out.extend(fptn_nodes);
                    continue;
                }
                if let Some(node) = config_gen::parse_proxy_uri(t, idx) {
                    out.push(node);
                } else {
                    unparsed_skipped += 1;
                }
            }
        }

        if out.is_empty()
            && let Some(json_nodes) = config_gen::parse_json_subscription_payload(candidate_str)
        {
            out = json_nodes;
        }

        if out.is_empty()
            && let Some(clash_nodes) =
                config_gen::parse_clash_yaml_subscription_payload(candidate_str)
        {
            out = clash_nodes;
        }

        if out.is_empty() {
            let mut line_nodes = Vec::new();
            let mut line_skipped = 0usize;
            for (idx, line) in candidate_str.lines().enumerate() {
                let t = line.trim();
                if t.is_empty() || t.starts_with('#') || t.starts_with("//") {
                    continue;
                }
                let fptn_nodes = config_gen::parse_fptn_token_nodes(t);
                if !fptn_nodes.is_empty() {
                    line_nodes.extend(fptn_nodes);
                    continue;
                }
                if let Some(node) = config_gen::parse_proxy_uri(t, idx) {
                    line_nodes.push(node);
                } else {
                    line_skipped += 1;
                }
            }
            if !line_nodes.is_empty() {
                out = line_nodes;
                // Only treat unparsed lines as malformed/skipped when at least one URI parsed cleanly.
                unparsed_skipped += line_skipped;
            }
        }

        if out.is_empty() && depth < 4 {
            let mut b64_candidates: Vec<String> = vec![candidate_str.to_string()];
            if candidate_str.contains('%') {
                b64_candidates.push(config_gen::url_decode_percent(candidate_str));
            }
            for cand in b64_candidates {
                if let Some(decoded_bytes) = decode_base64_flex_bytes(&cand) {
                    let decoded_str = decode_text_lossy_with_bom(&decoded_bytes);
                    let decoded_trim = decoded_str.trim_start_matches('\u{feff}').trim();
                    if !decoded_trim.is_empty() && decoded_trim != candidate_str {
                        let (sub_nodes, sub_stubs, sub_dropped, sub_unparsed) =
                            Self::parse_subscription_payload_depth_all(decoded_trim, depth + 1);
                        if !sub_nodes.is_empty()
                            || sub_stubs > 0
                            || (sub_dropped + sub_unparsed) > 0
                        {
                            return (sub_nodes, sub_stubs, sub_dropped, sub_unparsed);
                        }
                    }
                }
            }
        }

        // Drop informational/banner pseudo-nodes pointing to loopback/unspecified addresses
        // (e.g. `127.0.0.1:443#Remaining: 15GB`, `0.0.0.0:1#Лимит устройств исчерпан`) that cause
        // immediate failures after reload. Track `.invalid`, unspecified hosts, port-1 stub
        // banners, and explicit client-warning tags separately so auto-UA discovery promotes past
        // degraded feeds (while keeping `127.0.0.1:443` traffic banners distinct for legacy behavior/tests).
        let mut dropped_invalid_stubs = 0usize;
        let mut dropped_total = 0usize;
        out.retain(|node| {
            let srv = node.server.trim();
            let bare = srv
                .trim_start_matches('[')
                .trim_end_matches(']')
                .trim_end_matches('.')
                .to_ascii_lowercase();
            let tag_lc = node.tag.to_lowercase();
            let is_client_stub_tag = [
                "клиент не поддерживается",
                "не поддерживается",
                "unsupported client",
                "client not supported",
                "client is not supported",
                "update client",
                "update your client",
                "обновите клиент",
                "обновите приложение",
                "скачать happ",
                "скачайте happ",
                "используйте happ",
                "только в happ",
                "app not supported",
                "app is not supported",
                "unsupported app",
                "подписка истекла",
                "subscription expired",
            ]
            .iter()
            .any(|p| tag_lc.contains(p));
            let is_bad_reality_or_flow = node.outbound_json.get("type").and_then(Value::as_str)
                == Some("vless")
                && (node
                    .outbound_json
                    .get("flow")
                    .and_then(Value::as_str)
                    .is_some_and(|f| !f.trim().is_empty() && f.trim() != "xtls-rprx-vision")
                    || node
                        .outbound_json
                        .pointer("/tls/reality")
                        .and_then(Value::as_object)
                        .is_some_and(|r| {
                            r.get("enabled").and_then(Value::as_bool) != Some(false)
                                && r.get("public_key").and_then(Value::as_str).is_none_or(|p| {
                                    decode_base64_flex_bytes(p.trim()).is_none_or(|b| b.len() != 32)
                                })
                        }));
            let keep = !is_client_stub_tag
                && !is_bad_reality_or_flow
                && config_gen::is_usable_sub_node(node);
            if !keep {
                dropped_total += 1;
                if is_client_stub_tag
                    || is_bad_reality_or_flow
                    || bare == "invalid"
                    || bare.ends_with(".invalid")
                    || matches!(bare.as_str(), "0.0.0.0" | "::" | "0:0:0:0:0:0:0:0")
                    || node.server_port == 1
                {
                    dropped_invalid_stubs += 1;
                }
            }
            keep
        });

        let mut taken_tags: HashSet<String> = HashSet::new();
        for node in &mut out {
            config_gen::assign_unique_node_tag(node, &mut taken_tags);
        }
        (out, dropped_invalid_stubs, dropped_total, unparsed_skipped)
    }

    pub(crate) fn normalize_core_subscription_outbounds(
        outbounds: &[Value],
        primary_tags: &HashSet<String>,
    ) -> Vec<ParsedProxyNode> {
        let mut raw_nodes = config_gen::normalize_singbox_json_outbounds(outbounds);
        let urltest_members: HashSet<String> = raw_nodes
            .iter()
            .filter(|n| {
                n.protocol == "urltest"
                    || n.outbound_json.get("type").and_then(Value::as_str) == Some("urltest")
            })
            .filter_map(|n| n.outbound_json.get("outbounds").and_then(Value::as_array))
            .flatten()
            .filter_map(Value::as_str)
            .map(String::from)
            .collect();
        let has_hierarchy = !primary_tags.is_empty()
            && raw_nodes
                .iter()
                .any(|n| n.protocol == "urltest" || n.outbound_json.get("detour").is_some());
        if has_hierarchy {
            for node in &mut raw_nodes {
                if node.protocol != "urltest" && node.raw_uri == "json:standalone" {
                    if !primary_tags.contains(&node.tag) {
                        node.raw_uri = "json:hidden|".to_string();
                    } else if urltest_members.contains(&node.tag) {
                        node.raw_uri = "json:exposed".to_string();
                    }
                }
            }
        }
        raw_nodes
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn append_deduped_subscription_nodes<I>(
        incoming: I,
        out: &mut Vec<ParsedProxyNode>,
        seen_node_keys: &mut HashSet<String>,
        seen_hidden_keys: &mut HashSet<(String, String)>,
        taken_tags: &mut HashSet<String>,
    ) where
        I: IntoIterator<Item = ParsedProxyNode>,
    {
        let _ = Self::append_deduped_subscription_nodes_with_stats(
            incoming,
            out,
            seen_node_keys,
            seen_hidden_keys,
            taken_tags,
        );
    }

    pub(crate) fn append_deduped_subscription_nodes_with_stats<I>(
        incoming: I,
        out: &mut Vec<ParsedProxyNode>,
        seen_node_keys: &mut HashSet<String>,
        seen_hidden_keys: &mut HashSet<(String, String)>,
        taken_tags: &mut HashSet<String>,
    ) -> usize
    where
        I: IntoIterator<Item = ParsedProxyNode>,
    {
        let mut skipped_duplicates = 0usize;
        for mut n in incoming {
            let dkey = config_gen::outbound_dedup_key_pub(&n);
            let is_hidden = n.raw_uri.starts_with("json:hidden");
            let keep = if dkey.is_empty() {
                true
            } else if is_hidden {
                // Keep hidden urltest/detour dependency nodes in their own dedup namespace so
                // internal group members (e.g. `bal-1-*`) never evict standalone profiles with the
                // same endpoint, and standalone profiles never break urltest tag references.
                seen_hidden_keys.insert((n.tag.clone(), dkey))
            } else {
                seen_node_keys.insert(dkey)
            };
            if keep {
                config_gen::assign_unique_node_tag(&mut n, taken_tags);
                out.push(n);
            } else {
                skipped_duplicates += 1;
            }
        }
        skipped_duplicates
    }

    async fn try_core_subscription_cli(
        &self,
        args: &[String],
        stdin_bytes: Option<&[u8]>,
        timeout: Duration,
    ) -> Result<
        (
            Vec<ParsedProxyNode>,
            usize,
            crate::store::OutboundSource,
            String,
        ),
        String,
    > {
        let core_bin = self.resolve_bin_path().await;
        if core_bin.trim().is_empty() || !Path::new(core_bin.trim()).is_file() {
            return Err("Бинарник tachyon-core не найден".to_string());
        }
        let mut cmd = Command::new(core_bin.trim());
        cmd.args(args);
        let out = Self::run_command_stdin_output_with_timeout(&mut cmd, stdin_bytes, timeout)
            .await
            .map_err(|e| format!("Ошибка запуска tachyon-core: {e}"))?;
        if !out.status.success() || out.stdout.is_empty() {
            let err_tail = String::from_utf8_lossy(&out.stderr)
                .lines()
                .rev()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .unwrap_or("Ошибка обработки подписки в tachyon-core")
                .to_string();
            return Err(err_tail);
        }
        let parsed_json: Value = serde_json::from_slice(&out.stdout)
            .map_err(|e| format!("Некорректный JSON от tachyon-core: {e}"))?;
        let outbounds = parsed_json
            .get("outbounds")
            .and_then(Value::as_array)
            .ok_or_else(|| "Ответ tachyon-core не содержит outbounds".to_string())?;
        let primary_tags: HashSet<String> = parsed_json
            .get("primary_tags")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default();
        let raw_nodes = Self::normalize_core_subscription_outbounds(outbounds, &primary_tags);
        let mut meta_src = crate::store::OutboundSource::default();
        if let Some(ui) = parsed_json.get("user_info").and_then(Value::as_object) {
            if let Some(u) = ui.get("Upload").and_then(Value::as_u64) {
                meta_src.sub_upload_bytes = u;
            }
            if let Some(d) = ui.get("Download").and_then(Value::as_u64) {
                meta_src.sub_download_bytes = d;
            }
            if let Some(t) = ui.get("Total").and_then(Value::as_u64) {
                meta_src.sub_total_bytes = t;
            }
            if let Some(e) = ui.get("Expire").and_then(Value::as_i64)
                && e > 0
            {
                meta_src.sub_expire_unix = e;
            }
        }
        if let Some(md) = parsed_json.get("metadata").and_then(Value::as_object) {
            if let Some(t) = md.get("profile_title").and_then(Value::as_str)
                && !t.trim().is_empty()
            {
                meta_src.sub_title = crate::store::decode_sub_header_value(t.trim());
            }
            if let Some(s) = md.get("support_url").and_then(Value::as_str)
                && !s.trim().is_empty()
            {
                meta_src.sub_support_url = s.trim().to_string();
            }
            if let Some(w) = md.get("web_page_url").and_then(Value::as_str)
                && !w.trim().is_empty()
            {
                meta_src.sub_web_page_url = w.trim().to_string();
            }
            if let Some(a) = md.get("announce").and_then(Value::as_str)
                && !a.trim().is_empty()
            {
                meta_src.sub_announce = crate::store::decode_sub_header_value(a.trim());
            }
            if let Some(h) = md.get("update_interval_hours").and_then(Value::as_u64)
                && h >= 1
            {
                meta_src.subscription_update_interval = format!("{}h", h.min(24 * 30));
            }
        }
        let ua_used = parsed_json
            .get("user_agent")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();

        let mut kept = Vec::new();
        let mut stubs = 0usize;
        let mut taken_tags = HashSet::new();
        for mut node in raw_nodes {
            let srv = node.server.trim().to_string();
            let bare = srv
                .trim_start_matches('[')
                .trim_end_matches(']')
                .trim_end_matches('.')
                .to_ascii_lowercase();
            let keep = config_gen::is_usable_sub_node(&node);
            if !keep {
                if bare == "invalid"
                    || bare.ends_with(".invalid")
                    || matches!(bare.as_str(), "0.0.0.0" | "::" | "0:0:0:0:0:0:0:0")
                    || node.server_port == 1
                {
                    stubs += 1;
                }
                continue;
            }
            config_gen::assign_unique_node_tag(&mut node, &mut taken_tags);
            kept.push(node);
        }
        (!kept.is_empty())
            .then_some((kept, stubs, meta_src, ua_used))
            .ok_or_else(|| "Ответ подписки не содержит поддерживаемых узлов".to_string())
    }

    async fn try_core_subscription_parse(
        &self,
        raw_bytes: &[u8],
        headers_part: &str,
        hwid: Option<&str>,
        source_url: Option<&str>,
    ) -> Result<(Vec<ParsedProxyNode>, usize, crate::store::OutboundSource), String> {
        let core_bin = self.resolve_bin_path().await;
        if core_bin.trim().is_empty() || !Path::new(core_bin.trim()).is_file() {
            return Err("Бинарник tachyon-core не найден".to_string());
        }
        let encrypt_tag = extract_http_header_value(headers_part, "encrypt-tag");
        let payload_bytes: Vec<u8> = if encrypt_tag.is_some() {
            let mut dec_args = vec![
                "subscription".to_string(),
                "decrypt".to_string(),
                "-".to_string(),
            ];
            if let Some(u) = source_url.map(str::trim).filter(|s| !s.is_empty()) {
                dec_args.push(format!("--url={u}"));
            }
            if let Some(et) = encrypt_tag.as_deref() {
                dec_args.push(format!("--encrypt-tag={et}"));
            }
            if let Some(hw) = hwid.map(str::trim).filter(|s| !s.is_empty()) {
                dec_args.push(format!("--hwid={hw}"));
            }
            let mut dec_cmd = Command::new(core_bin.trim());
            dec_cmd.args(&dec_args);
            match Self::run_command_stdin_output_with_timeout(
                &mut dec_cmd,
                Some(raw_bytes),
                Duration::from_secs(12),
            )
            .await
            {
                Ok(out) if out.status.success() && !out.stdout.is_empty() => out.stdout,
                _ => raw_bytes.to_vec(),
            }
        } else {
            raw_bytes.to_vec()
        };

        let normalized_utf8 = decode_text_lossy_with_bom(&payload_bytes);
        let mut parse_args = vec![
            "subscription".to_string(),
            "parse".to_string(),
            "-".to_string(),
            "--format=full".to_string(),
        ];
        if let Some(hw) = hwid.map(str::trim).filter(|s| !s.is_empty()) {
            parse_args.push(format!("--hwid={hw}"));
        }
        for line in headers_part.lines() {
            if let Some((k, v)) = line.split_once(':') {
                let kt = k.trim();
                let vt = v.trim();
                if kt.to_ascii_lowercase().starts_with("x-") && !vt.is_empty() {
                    parse_args.push("-H".to_string());
                    parse_args.push(format!("{kt}: {vt}"));
                }
            }
        }
        let (nodes, stubs, meta, _) = self
            .try_core_subscription_cli(
                &parse_args,
                Some(normalized_utf8.as_bytes()),
                Duration::from_secs(15),
            )
            .await?;
        Ok((nodes, stubs, meta))
    }

    pub async fn parse_subscription_payload_via_core_or_fallback(
        &self,
        raw: &str,
    ) -> Vec<ParsedProxyNode> {
        let core_bin = self.resolve_bin_path().await;
        if !core_bin.trim().is_empty()
            && Path::new(core_bin.trim()).is_file()
            && let Ok((nodes, _, _)) = self
                .try_core_subscription_parse(raw.as_bytes(), "", None, None)
                .await
        {
            return nodes;
        }
        Self::parse_subscription_payload(raw)
    }

    #[allow(clippy::too_many_arguments)]
    async fn try_core_subscription_fetch(
        &self,
        url: &str,
        ua_opt: Option<&str>,
        send_hwid: bool,
        custom_hwid: Option<&str>,
        insecure: bool,
        proxy_url: Option<&str>,
        extra_headers: &[(String, String)],
    ) -> Result<
        (
            Vec<ParsedProxyNode>,
            usize,
            crate::store::OutboundSource,
            String,
        ),
        String,
    > {
        let mut args = vec![
            "subscription".to_string(),
            "fetch".to_string(),
            url.to_string(),
            "--format=full".to_string(),
        ];
        if let Some(ua) = ua_opt.map(str::trim).filter(|s| !s.is_empty()) {
            args.push(format!("--ua={ua}"));
        }
        if !send_hwid {
            args.push("--no-hwid".to_string());
        } else if let Some(hw) = custom_hwid.map(str::trim).filter(|s| !s.is_empty()) {
            args.push(format!("--hwid={hw}"));
        }
        if insecure {
            args.push("-k".to_string());
        }
        if let Some(px) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) {
            args.push(format!("--proxy={px}"));
        }
        for (k, v) in extra_headers {
            args.push("-H".to_string());
            args.push(format!("{k}: {v}"));
        }
        self.try_core_subscription_cli(&args, None, Duration::from_secs(125))
            .await
    }

    /// Refresh a single subscription `OutboundSource` (or all sources in a `RoutingSection`, or all if `source_id` is empty).
    /// Syncs both via `tachyon-core` `/providers/proxies` and HTTP headers (`Subscription-Userinfo`).
    pub async fn refresh_subscription_source(&self, source_id: &str) -> anyhow::Result<usize> {
        boxed_fut(|| self.refresh_subscription_source_with_stats(source_id))
            .await
            .map(|stats| stats.updated_sources)
    }

    pub async fn refresh_subscription_source_with_stats(
        &self,
        source_id: &str,
    ) -> anyhow::Result<SubscriptionRefreshStats> {
        let _sub_guard = self.sub_refresh_lock.lock().await;
        boxed_fut(|| self.refresh_subscription_source_locked_with_stats(source_id)).await
    }

    /// Body of [`Self::refresh_subscription_source`] for callers that already
    /// hold `sub_refresh_lock` and re-checked due-ness under it.
    async fn refresh_subscription_source_locked(&self, source_id: &str) -> anyhow::Result<usize> {
        self.refresh_subscription_source_locked_with_stats(source_id)
            .await
            .map(|stats| stats.updated_sources)
    }

    async fn refresh_subscription_source_locked_with_stats(
        &self,
        source_id: &str,
    ) -> anyhow::Result<SubscriptionRefreshStats> {
        let (snapshot, eff_core_cfg) = {
            let store = self.state.data.read().await;
            (
                build_subscription_refresh_snapshot(&store, source_id),
                Self::effective_core_config_path_for(&self.state, &store.settings),
            )
        };
        let now = unix_now_secs();

        // Trigger native `tachyon-core` provider refresh if running.
        let providers_map = boxed_fut(|| self.clash_request("GET", "/providers/proxies", None))
            .await
            .ok();

        // Only the section proxy ports and subscription inputs needed by this refresh
        // are copied; unrelated routing/configuration collections stay in the store.
        let sec_proxy_ports = &snapshot.section_proxy_ports;
        let eff_core_cfg_str = eff_core_cfg.to_string_lossy();
        let lists_mixed_port =
            read_inbound_port_from_config(&eff_core_cfg_str, "download-lists-mixed-in");
        let service_mixed_port = read_service_mixed_port_from_config(&eff_core_cfg_str);
        let global_sub_proxy = if snapshot.download_lists_via_proxy {
            lists_mixed_port
                .or_else(|| {
                    sec_proxy_ports
                        .get(&snapshot.download_lists_via_proxy_section)
                        .copied()
                })
                .or(service_mixed_port)
        } else {
            None
        };

        let mut fetched_results: Vec<SubFetchResult> = Vec::new();
        for orig_src in &snapshot.sources {
            let mut src = Box::new(orig_src.as_ref().clone());
            let enc_src_id = crate::store::url_encode_component(&src.id);
            let put_path = format!("/providers/proxies/{enc_src_id}");
            let put_ok = boxed_fut(|| self.clash_request("PUT", &put_path, None))
                .await
                .is_ok();
            let fresh_providers = if put_ok {
                boxed_fut(|| self.clash_request("GET", "/providers/proxies", None))
                    .await
                    .ok()
            } else {
                None
            };

            // Check if `tachyon-core` `/providers/proxies` has `subscriptionInfo` for this source
            if let Some(pmap) = fresh_providers.as_ref().or(providers_map.as_ref())
                && let Some(sub_info) = subscription_info_for_source(pmap, &src.id)
            {
                if let Some(u) = sub_info.get("Upload").and_then(Value::as_u64) {
                    src.sub_upload_bytes = u;
                }
                if let Some(d) = sub_info.get("Download").and_then(Value::as_u64) {
                    src.sub_download_bytes = d;
                }
                if let Some(t) = sub_info.get("Total").and_then(Value::as_u64) {
                    src.sub_total_bytes = t;
                }
                if let Some(e) = sub_info.get("Expire").and_then(Value::as_i64) {
                    src.sub_expire_unix = e;
                }
            }

            let explicit_proxy_opt = if src.download_via_proxy_enabled {
                sec_proxy_ports
                    .get(&src.download_via_proxy_section)
                    .copied()
                    .or(global_sub_proxy)
                    .or(service_mixed_port)
            } else {
                global_sub_proxy
            }
            .map(|p| format!("http://127.0.0.1:{p}"));
            let auto_fallback_proxy_opt = if explicit_proxy_opt.is_none() {
                service_mixed_port
                    .or_else(|| sec_proxy_ports.values().copied().min())
                    .map(|p| format!("http://127.0.0.1:{p}"))
            } else {
                None
            };

            let custom_headers = Self::build_core_subscription_custom_headers(&src);
            let entries: Vec<String> = src
                .subscription_urls
                .iter()
                .map(|raw_u| Self::strip_sub_entry_label(raw_u).to_string())
                .filter(|u| !u.is_empty())
                .collect();
            let (send_hwid, src_hwid_val) = Self::resolve_subscription_hwid_args(&src);
            let allow_insecure_tls = src.subscription_insecure;
            let ua_opt = Self::resolve_subscription_user_agent(&src);

            let mut final_src = Box::new(src.as_ref().clone());
            let mut fresh_meta = crate::store::OutboundSource::default();
            let mut had_successful_entry = false;
            let mut nodes: Vec<ParsedProxyNode> = Vec::new();
            let mut seen_node_keys: HashSet<String> = HashSet::new();
            let mut seen_hidden_keys: HashSet<(String, String)> = HashSet::new();
            let mut taken_tags: HashSet<String> = HashSet::new();
            let mut skipped_count = 0usize;
            let mut last_fetch_err: Option<String> = None;
            let mut parse_issues = 0usize;
            let mut failed_entries = 0usize;

            if !src.merged_subscription_ids.is_empty() && entries.is_empty() {
                let mut seen_ids = HashSet::from([src.id.clone()]);
                for dep_id in &src.merged_subscription_ids {
                    let mut stack = vec![dep_id.as_str()];
                    while let Some(cur_id) = stack.pop() {
                        if !seen_ids.insert(cur_id.to_string()) {
                            continue;
                        }
                        if let Some(dep_src) = snapshot.merged_sources.get(cur_id) {
                            for child in &dep_src.merged_subscription_ids {
                                stack.push(child.as_str());
                            }
                            skipped_count += Self::append_deduped_subscription_nodes_with_stats(
                                dep_src.cached_nodes.iter().cloned(),
                                &mut nodes,
                                &mut seen_node_keys,
                                &mut seen_hidden_keys,
                                &mut taken_tags,
                            );
                        }
                    }
                }
            }

            for entry in &entries {
                if Self::is_remote_or_wrapper_sub_entry(entry) {
                    let mut res = boxed_fut(|| {
                        self.try_core_subscription_fetch(
                            entry,
                            ua_opt.as_deref(),
                            send_hwid,
                            src_hwid_val.as_deref(),
                            allow_insecure_tls,
                            explicit_proxy_opt.as_deref(),
                            &custom_headers,
                        )
                    })
                    .await;
                    if let Err(ref first_err) = res
                        && explicit_proxy_opt.is_none()
                        && let Some(fb_px) = auto_fallback_proxy_opt.as_deref()
                        && !is_terminal_subscription_fetch_error(first_err)
                    {
                        let retry_res = boxed_fut(|| {
                            self.try_core_subscription_fetch(
                                entry,
                                ua_opt.as_deref(),
                                send_hwid,
                                src_hwid_val.as_deref(),
                                allow_insecure_tls,
                                Some(fb_px),
                                &custom_headers,
                            )
                        })
                        .await;
                        if retry_res.is_ok() {
                            res = retry_res;
                        }
                    }
                    match res {
                        Ok((core_nodes, stubs, core_meta, ua_used)) => {
                            parse_issues = parse_issues.saturating_add(stubs);
                            had_successful_entry = true;
                            merge_sub_source_metadata(&mut fresh_meta, &core_meta);
                            if !ua_used.is_empty() && ua_used != "inline" {
                                final_src.sub_preferred_user_agent = ua_used;
                            } else if let Some(ref explicit) = ua_opt {
                                final_src.sub_preferred_user_agent = explicit.clone();
                            }
                            skipped_count += stubs;
                            skipped_count += Self::append_deduped_subscription_nodes_with_stats(
                                core_nodes,
                                &mut nodes,
                                &mut seen_node_keys,
                                &mut seen_hidden_keys,
                                &mut taken_tags,
                            );
                        }
                        Err(err_str) => {
                            failed_entries += 1;
                            if last_fetch_err.is_none() {
                                last_fetch_err = Some(format!("{entry}: {err_str}"));
                            }
                        }
                    }
                } else {
                    let payload = Self::subscription_entry_payload(entry);
                    match boxed_fut(|| {
                        self.try_core_subscription_parse(
                            payload.as_bytes(),
                            "",
                            src_hwid_val.as_deref(),
                            None,
                        )
                    })
                    .await
                    {
                        Ok((core_nodes, stubs, core_meta)) => {
                            parse_issues = parse_issues.saturating_add(stubs);
                            had_successful_entry = true;
                            merge_sub_source_metadata(&mut fresh_meta, &core_meta);
                            skipped_count += stubs;
                            skipped_count += Self::append_deduped_subscription_nodes_with_stats(
                                core_nodes,
                                &mut nodes,
                                &mut seen_node_keys,
                                &mut seen_hidden_keys,
                                &mut taken_tags,
                            );
                        }
                        Err(err_str) => {
                            // Local payloads must keep parsing when the core
                            // binary is unavailable.
                            let (fallback_nodes, stubs, malformed, parse_skipped) =
                                Self::parse_subscription_payload_all_stats(&payload);
                            parse_issues =
                                parse_issues.saturating_add(stubs).saturating_add(malformed);
                            skipped_count += parse_skipped;
                            if fallback_nodes.is_empty() {
                                failed_entries += 1;
                                if last_fetch_err.is_none() {
                                    last_fetch_err = Some(format!("{entry}: {err_str}"));
                                }
                            } else {
                                had_successful_entry = true;
                                skipped_count += Self::append_deduped_subscription_nodes_with_stats(
                                    fallback_nodes,
                                    &mut nodes,
                                    &mut seen_node_keys,
                                    &mut seen_hidden_keys,
                                    &mut taken_tags,
                                );
                            }
                        }
                    }
                }
            }

            if !nodes.is_empty() {
                if failed_entries == 0 && parse_issues == 0 {
                    last_fetch_err = None;
                }
                if had_successful_entry {
                    apply_refreshed_sub_metadata(&mut final_src, &fresh_meta, true);
                }
            }
            src = final_src;
            fetched_results.push(SubFetchResult {
                id: src.id.clone(),
                nodes,
                skipped_count,
                parse_issues,
                failed_entries,
                last_fetch_err,
                updated_src: src,
            });
        }

        const MAX_STALE_RETRIES: usize = 3;
        let finish_ts = unix_now_secs().max(now);
        let mut applied_source_ids: Vec<String> = Vec::new();
        let mut updated_sources = 0usize;
        let mut total_accepted = 0usize;
        let mut total_skipped = 0usize;
        let mut core_reload_needed = false;
        let mut committed = false;

        // Fast path: check read-only whether any source needs disk persistence before cloning `RouterStoreData`.
        let needs_persist_initial = {
            let guard = self.state.data.read().await;
            sub_results_need_persist(&guard, &snapshot, &fetched_results)
        };
        if !needs_persist_initial {
            let mut d = self.state.data.write().await;
            if !sub_results_need_persist(&d, &snapshot, &fetched_results) {
                let outcome =
                    apply_fetched_sub_results(&mut d, &snapshot, &fetched_results, finish_ts);
                updated_sources = outcome.updated_sources;
                total_accepted = outcome.accepted_nodes;
                total_skipped = outcome.skipped_nodes;
                applied_source_ids = outcome.applied_source_ids;
                self.state.bump_generation();
                crate::ubus_bridge::sync_from_store_to_json_and_cache(&d);
                committed = true;
            }
        }

        if !committed {
            for attempt in 0..MAX_STALE_RETRIES {
                let (expected_generation, expected_fingerprint, mut candidate) = {
                    let guard = self.state.data.read().await;
                    if !sub_results_need_persist(&guard, &snapshot, &fetched_results) {
                        drop(guard);
                        let mut d = self.state.data.write().await;
                        if !sub_results_need_persist(&d, &snapshot, &fetched_results) {
                            let outcome = apply_fetched_sub_results(
                                &mut d,
                                &snapshot,
                                &fetched_results,
                                finish_ts,
                            );
                            updated_sources = outcome.updated_sources;
                            total_accepted = outcome.accepted_nodes;
                            total_skipped = outcome.skipped_nodes;
                            applied_source_ids = outcome.applied_source_ids;
                            self.state.bump_generation();
                            crate::ubus_bridge::sync_from_store_to_json_and_cache(&d);
                            committed = true;
                            break;
                        }
                        continue;
                    }
                    (
                        self.state.store_generation(),
                        transaction::compute_store_fingerprint(&guard),
                        Box::new(guard.clone()),
                    )
                };
                let outcome = apply_fetched_sub_results(
                    &mut candidate,
                    &snapshot,
                    &fetched_results,
                    finish_ts,
                );
                updated_sources = outcome.updated_sources;
                total_accepted = outcome.accepted_nodes;
                total_skipped = outcome.skipped_nodes;
                core_reload_needed = outcome.core_reload_needed;
                applied_source_ids = outcome.applied_source_ids;

                let precondition = transaction::CommitPrecondition {
                    expected_generation,
                    expected_fingerprint,
                };
                match boxed_fut(|| {
                    transaction::commit_transaction_boxed_checked(
                        &self.state,
                        candidate,
                        "subscription",
                        precondition,
                    )
                })
                .await
                {
                    Ok(_) => {
                        let current = self.state.data.read().await;
                        crate::ubus_bridge::sync_from_store_to_json_and_cache(&current);
                        committed = true;
                        break;
                    }
                    Err(e)
                        if e.downcast_ref::<transaction::StaleTransactionError>()
                            .is_some() =>
                    {
                        if attempt + 1 < MAX_STALE_RETRIES {
                            continue;
                        }
                        self.state.live.write().await.push_event(
                            "warn",
                            "subscription",
                            "Subscription commit skipped after concurrent config updates (concurrent edits preserved)",
                        );
                        return Ok(SubscriptionRefreshStats::default());
                    }
                    Err(e) => {
                        self.state.live.write().await.push_event(
                            "warn",
                            "subscription",
                            &format!(
                                "Subscription state commit skipped (in-memory timestamp kept): {e:#}"
                            ),
                        );
                        return Err(e);
                    }
                }
            }
        }

        if committed
            && core_reload_needed
            && !self.is_manually_stopped()
            && let Err(err) = boxed_fut(|| self.apply_or_reload()).await
        {
            eprintln!("[tachyon] subscription refresh apply_or_reload failed: {err:#}");
            self.state.live.write().await.push_event(
                "warn",
                "subscription",
                &format!("Перезагрузка ядра после обновления подписки не выполнена: {err:#}"),
            );
        }

        // A discarded response must not delay the next refresh of the edited source.
        if committed && !applied_source_ids.is_empty() {
            let mut attempts = self.sub_last_attempt.lock().await;
            for id in applied_source_ids {
                attempts.insert(id, finish_ts);
            }
        }
        Ok(SubscriptionRefreshStats {
            updated_sources,
            accepted: total_accepted,
            skipped: total_skipped,
        })
    }

    pub async fn refresh_all_subscriptions(&self) -> anyhow::Result<usize> {
        self.refresh_subscription_source("").await
    }

    pub async fn refresh_due_subscriptions(&self, target: Option<&str>) -> anyhow::Result<usize> {
        let candidate = self.state.data.read().await;
        let mut last_attempts = self.sub_last_attempt.lock().await;
        if !last_attempts.is_empty() {
            let active_ids: HashSet<&str> = candidate
                .outbound_sources
                .iter()
                .filter(|src| src.source_type == "subscription")
                .map(|src| src.id.as_str())
                .collect();
            // Disabled subscriptions retain their retry timing. Deleted or converted
            // sources no longer need entries in the in-memory attempt map.
            last_attempts.retain(|id, _| active_ids.contains(id.as_str()));
        }
        let target_ids = target
            .map(|t| t.trim())
            .filter(|t| !t.is_empty())
            .and_then(|t| resolve_subscription_target_ids(&candidate, t));
        let now = unix_now_secs();
        let mut due_ids: Vec<String> = Vec::new();
        for src in &candidate.outbound_sources {
            if let Some(ref ids) = target_ids
                && !ids.contains(&src.id)
            {
                continue;
            }
            let last_attempt = last_attempts.get(&src.id).copied().unwrap_or(0);
            if subscription_source_is_due(src, last_attempt, now) {
                due_ids.push(src.id.clone());
            }
        }
        drop(last_attempts);
        drop(candidate);

        let mut total_updated = 0usize;
        for id in due_ids {
            let _guard = self.sub_refresh_lock.lock().await;
            // A previous tick may have refreshed this source while this tick
            // waited for the lock; only the first one should go to the network.
            let last_attempt = self
                .sub_last_attempt
                .lock()
                .await
                .get(&id)
                .copied()
                .unwrap_or(0);
            let still_due = {
                let d = self.state.data.read().await;
                d.outbound_sources
                    .iter()
                    .find(|s| s.id == id)
                    .is_some_and(|src| {
                        subscription_source_is_due(src, last_attempt, unix_now_secs())
                    })
            };
            if !still_due {
                continue;
            }
            if let Ok(cnt) = boxed_fut(|| self.refresh_subscription_source_locked(&id)).await {
                total_updated += cnt;
            }
        }
        Ok(total_updated)
    }

    pub(crate) fn clash_selector_candidates(
        section_id: &str,
        balancer_refs: &[String],
        proxies_resp: Option<&Value>,
    ) -> Vec<String> {
        let mut raw_candidates = vec![format!("sel-{section_id}")];
        for bal_ref in balancer_refs {
            let b = bal_ref.trim();
            if !b.is_empty() {
                raw_candidates.push(format!("bal-{section_id}-{b}"));
            }
        }
        raw_candidates.push(section_id.to_string());
        raw_candidates.push(format!("{section_id}-out"));

        if let Some(proxies_obj) = proxies_resp
            .and_then(|v| v.get("proxies"))
            .and_then(Value::as_object)
        {
            raw_candidates
                .into_iter()
                .filter(|name| {
                    proxies_obj
                        .get(name)
                        .and_then(|entry| entry.get("type"))
                        .and_then(Value::as_str)
                        .is_some_and(|t| t.eq_ignore_ascii_case("selector"))
                })
                .collect()
        } else {
            // When /proxies could not be queried, avoid sending PUT to bal-* (URLTest/Fallback).
            raw_candidates
                .into_iter()
                .filter(|name| !name.starts_with("bal-"))
                .collect()
        }
    }

    /// Push a temporary runtime selector choice directly to the running Clash API
    /// without modifying flash `RouterStoreData`. Returns `Ok(true)` if applied in
    /// Clash, `Ok(false)` if Clash API is currently unreachable, or `Err` on rejection.
    #[cfg(feature = "monitoring-full")]
    pub async fn push_clash_selector_tag(
        &self,
        section_id: &str,
        node_tag: &str,
    ) -> anyhow::Result<bool> {
        boxed_fut(|| async {
            let Ok(proxies_resp) = self.clash_request("GET", "/proxies", None).await else {
                return Ok(false);
            };
            let balancer_refs = {
                let store = self.state.data.read().await;
                store
                    .sections
                    .iter()
                    .find(|s| s.id == section_id)
                    .map(|s| s.balancer_refs.clone())
                    .unwrap_or_default()
            };
            let selector_names =
                Self::clash_selector_candidates(section_id, &balancer_refs, Some(&proxies_resp));
            if selector_names.is_empty() {
                anyhow::bail!("No Clash selector group found for section '{section_id}'");
            }
            let payload = json!({ "name": node_tag }).to_string();
            let proxies_map = proxies_resp.get("proxies").and_then(Value::as_object);
            let mut updated_any = false;
            let mut last_err: Option<anyhow::Error> = None;
            for selector_name in &selector_names {
                if let Some(map) = proxies_map
                    && let Some(all_arr) = map
                        .get(selector_name)
                        .and_then(|entry| entry.get("all"))
                        .and_then(Value::as_array)
                    && !all_arr
                        .iter()
                        .filter_map(Value::as_str)
                        .any(|cand| cand == node_tag)
                {
                    continue;
                }
                let encoded = crate::store::url_encode_component(selector_name);
                match self
                    .clash_request("PUT", &format!("/proxies/{encoded}"), Some(&payload))
                    .await
                {
                    Ok(_) => {
                        Self::save_selector_choice(selector_name, node_tag);
                        updated_any = true;
                    }
                    Err(err) => last_err = Some(err),
                }
            }
            if updated_any {
                return Ok(true);
            }
            if let Some(err) = last_err {
                return Err(err);
            }
            anyhow::bail!("Node '{node_tag}' is not available in Clash selector 'sel-{section_id}'")
        })
        .await
    }

    /// Switch the active node on a `RoutingSection` selector (`PUT /proxies/sel-{id}`).
    pub async fn select_section_node(
        &self,
        section_id: &str,
        node_tag: &str,
    ) -> anyhow::Result<()> {
        boxed_fut(|| async {
            #[cfg(feature = "monitoring-full")]
            let _op_guard = self.selector_op_lock.lock().await;
            #[cfg(feature = "monitoring-full")]
            {
                let _ = crate::temp_overrides::cancel_override_for_state(&self.state, section_id);
            }
            let mut candidate = Box::new(self.state.data.read().await.clone());
            let balancer_refs = {
                let Some(sec) = candidate.sections.iter_mut().find(|s| s.id == section_id) else {
                    anyhow::bail!("Section '{section_id}' not found");
                };
                sec.active_selected_tag = node_tag.to_string();
                sec.balancer_refs.clone()
            };
            transaction::commit_transaction(&self.state, *candidate).await?;

            let proxies_resp = self.clash_request("GET", "/proxies", None).await.ok();
            let selector_names =
                Self::clash_selector_candidates(section_id, &balancer_refs, proxies_resp.as_ref());

            let payload = json!({ "name": node_tag }).to_string();
            let proxies_map = proxies_resp
                .as_ref()
                .and_then(|v| v.get("proxies"))
                .and_then(Value::as_object);
            let mut updated_any = false;
            for selector_name in &selector_names {
                if let Some(map) = proxies_map
                    && let Some(all_arr) = map
                        .get(selector_name)
                        .and_then(|entry| entry.get("all"))
                        .and_then(Value::as_array)
                    && !all_arr
                        .iter()
                        .filter_map(Value::as_str)
                        .any(|cand| cand == node_tag)
                {
                    continue;
                }
                let encoded = crate::store::url_encode_component(selector_name);
                if self
                    .clash_request("PUT", &format!("/proxies/{encoded}"), Some(&payload))
                    .await
                    .is_ok()
                {
                    Self::save_selector_choice(selector_name, node_tag);
                    updated_any = true;
                }
            }
            if !updated_any {
                Self::save_selector_choice(&format!("sel-{section_id}"), node_tag);
            } else {
                crate::ubus_bridge::invalidate_clash_proxies_mem_cache();
                if let Some(uplink_key) = crate::uplink_route_cache::detect_current_uplink_key() {
                    let cache_path = crate::uplink_route_cache::cache_path_for_state(&self.state);
                    let mut cache = crate::uplink_route_cache::load_uplink_cache(&cache_path);
                    let now = crate::store::unix_now_secs();
                    crate::uplink_route_cache::record_winner(
                        &mut cache,
                        &uplink_key,
                        &format!("sel-{section_id}"),
                        node_tag,
                        0,
                        now,
                    );
                    let _ = crate::uplink_route_cache::save_uplink_cache(&cache_path, &mut cache);
                }
            }
            Ok(())
        })
        .await
    }

    /// Verify candidate outbound nodes in staging for the active uplink and switch
    /// selectors only after a successful core RTT probe.
    pub async fn reconcile_uplink_routes(&self, reason: &str) -> Value {
        let reason_owned = reason.to_string();
        boxed_fut(|| async move {
            let Some(uplink_key) = crate::uplink_route_cache::detect_current_uplink_key() else {
                return json!({
                    "ok": true,
                    "skipped": true,
                    "reason": "no_uplink",
                });
            };

            #[cfg(feature = "monitoring-full")]
            let _op_guard = self.selector_op_lock.lock().await;

            let Ok(proxies_resp) = self.clash_request("GET", "/proxies", None).await else {
                return json!({
                    "ok": false,
                    "uplink_key": uplink_key,
                    "error": "core_unreachable",
                });
            };
            let Some(proxies_map) = proxies_resp.get("proxies").and_then(Value::as_object) else {
                return json!({
                    "ok": true,
                    "uplink_key": uplink_key,
                    "switched": [],
                    "checked_selectors": 0,
                });
            };

            let sections: Vec<(String, Vec<String>)> = {
                let d = self.state.data.read().await;
                d.sections
                    .iter()
                    .filter(|s| s.enabled)
                    .map(|s| (s.id.clone(), s.balancer_refs.clone()))
                    .collect()
            };

            let cache_path = crate::uplink_route_cache::cache_path_for_state(&self.state);
            let mut cache = crate::uplink_route_cache::load_uplink_cache(&cache_path);
            let now = crate::store::unix_now_secs();
            let mut checked_selectors = 0usize;
            let mut switched: Vec<Value> = Vec::new();
            let mut store_updates: Vec<(String, String)> = Vec::new();
            let mut seen_selectors = HashSet::new();

            for (sec_id, bal_refs) in sections {
                let candidates_names =
                    Self::clash_selector_candidates(&sec_id, &bal_refs, Some(&proxies_resp));
                let Some(selector_name) = candidates_names.into_iter().find(|name| {
                    proxies_map.get(name).is_some_and(|entry| {
                        entry
                            .get("type")
                            .and_then(Value::as_str)
                            .is_some_and(|t| t.eq_ignore_ascii_case("selector"))
                    })
                }) else {
                    continue;
                };
                if !seen_selectors.insert(selector_name.clone()) {
                    continue;
                }
                let Some(entry) = proxies_map.get(&selector_name) else {
                    continue;
                };
                checked_selectors += 1;

                let current_node = entry
                    .get("now")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let raw_all: Vec<String> = entry
                    .get("all")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                let non_builtin: Vec<String> = raw_all
                    .iter()
                    .filter(|t| !matches!(t.as_str(), "DIRECT" | "REJECT"))
                    .cloned()
                    .collect();
                let pool = if non_builtin.is_empty() {
                    raw_all
                } else {
                    non_builtin
                };
                if pool.is_empty() {
                    continue;
                }

                let cached_node = cache
                    .uplinks
                    .get(&uplink_key)
                    .and_then(|u| u.selectors.get(&selector_name))
                    .map(|e| e.node_tag.clone())
                    .filter(|tag| pool.iter().any(|p| p == tag));

                const MAX_STAGING_CANDIDATES: usize = 12;
                let mut probe_list = Vec::with_capacity(MAX_STAGING_CANDIDATES);
                let mut push_unique = |tag: &str| {
                    if probe_list.len() < MAX_STAGING_CANDIDATES
                        && !probe_list.iter().any(|x| x == tag)
                        && pool.iter().any(|p| p == tag)
                    {
                        probe_list.push(tag.to_string());
                    }
                };
                if let Some(ref c) = cached_node {
                    push_unique(c);
                }
                if let Some(cur) = current_node {
                    push_unique(cur);
                }
                for item in &pool {
                    push_unique(item);
                }

                let rtts = self.probe_nodes_rtt_list(&probe_list).await;
                if let Some(decision) = crate::uplink_route_cache::pick_staging_winner(
                    current_node,
                    cached_node.as_deref(),
                    &rtts,
                    &reason_owned,
                ) {
                    if current_node != Some(decision.target_node.as_str()) {
                        let encoded = crate::store::url_encode_component(&selector_name);
                        let payload = json!({ "name": decision.target_node }).to_string();
                        if self
                            .clash_request("PUT", &format!("/proxies/{encoded}"), Some(&payload))
                            .await
                            .is_ok()
                        {
                            Self::save_selector_choice(&selector_name, &decision.target_node);
                            if selector_name == format!("sel-{sec_id}") || selector_name == sec_id {
                                store_updates.push((sec_id.clone(), decision.target_node.clone()));
                            }
                            crate::uplink_route_cache::record_winner(
                                &mut cache,
                                &uplink_key,
                                &selector_name,
                                &decision.target_node,
                                decision.rtt_ms,
                                now,
                            );
                            switched.push(json!({
                                "selector": selector_name,
                                "from": current_node.unwrap_or(""),
                                "to": decision.target_node,
                                "rtt_ms": decision.rtt_ms,
                                "from_cache": decision.from_cache,
                                "reason": decision.reason,
                            }));
                            let msg = format!(
                                "Uplink '{uplink_key}': switched '{selector_name}' -> '{}' ({} ms, {})",
                                decision.target_node, decision.rtt_ms, decision.reason
                            );
                            self.state
                                .live
                                .write()
                                .await
                                .push_event("info", "uplink_cache", &msg);
                        }
                    }
                } else if let Some(cur) = current_node
                    && let Some(&cur_rtt) = rtts.get(cur)
                    && cur_rtt > 0
                {
                    crate::uplink_route_cache::record_winner(
                        &mut cache,
                        &uplink_key,
                        &selector_name,
                        cur,
                        cur_rtt,
                        now,
                    );
                }
            }

            if !store_updates.is_empty() {
                let mut candidate = Box::new(self.state.data.read().await.clone());
                let mut changed = false;
                for (sec_id, target_tag) in &store_updates {
                    if let Some(sec) = candidate.sections.iter_mut().find(|s| &s.id == sec_id)
                        && sec.active_selected_tag != *target_tag
                    {
                        sec.active_selected_tag = target_tag.clone();
                        changed = true;
                    }
                }
                if changed {
                    let _ = transaction::commit_transaction(&self.state, *candidate).await;
                }
                crate::ubus_bridge::invalidate_clash_proxies_mem_cache();
            }

            let _ = crate::uplink_route_cache::save_uplink_cache(&cache_path, &mut cache);

            json!({
                "ok": true,
                "uplink_key": uplink_key,
                "switched": switched,
                "checked_selectors": checked_selectors,
            })
        })
        .await
    }
}

struct WarpProvisioned {
    payload: Value,
    access_token: String,
    endpoint: String,
    server: String,
    server_port: u16,
    private_key: String,
    peer_public_key: String,
    dev_id: String,
    ipv4: String,
    ipv6: String,
    reserved_csv: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum WarpRegTransport {
    Proxy(String),
    Interface(String),
    Direct,
}

fn push_unique_warp_transport(list: &mut Vec<WarpRegTransport>, item: WarpRegTransport) {
    if !list.contains(&item) {
        list.push(item);
    }
}

fn resolve_warp_registration_transports(
    snapshot: &crate::store::RouterStoreData,
    core_config_path: &Path,
) -> (bool, Vec<WarpRegTransport>) {
    let cfg_str = core_config_path.to_string_lossy();
    let raw_target = snapshot.settings.warp_proxy_section.trim();
    if !raw_target.is_empty() {
        let clean = raw_target
            .strip_prefix("netif:")
            .unwrap_or(raw_target)
            .trim();
        if clean.eq_ignore_ascii_case("direct") {
            return (true, vec![WarpRegTransport::Direct]);
        }
        let mut transports = Vec::new();
        if let Some(sec) = snapshot
            .sections
            .iter()
            .find(|s| s.id == clean || s.label.eq_ignore_ascii_case(clean))
        {
            if let Some(port) = read_inbound_port_from_config(&cfg_str, "warp-reg-in") {
                push_unique_warp_transport(
                    &mut transports,
                    WarpRegTransport::Proxy(format!("http://127.0.0.1:{port}")),
                );
            }
            if sec.mixed_proxy_enabled && sec.mixed_proxy_port > 0 {
                push_unique_warp_transport(
                    &mut transports,
                    WarpRegTransport::Proxy(format!("http://127.0.0.1:{}", sec.mixed_proxy_port)),
                );
            }
            let iface = sec.output_interface.trim();
            if !iface.is_empty() {
                push_unique_warp_transport(
                    &mut transports,
                    WarpRegTransport::Interface(iface.to_string()),
                );
            } else if sec.action == "interface" {
                push_unique_warp_transport(
                    &mut transports,
                    WarpRegTransport::Interface(sec.id.clone()),
                );
            }
            if transports.is_empty()
                && let Some(port) = read_service_mixed_port_from_config(&cfg_str)
            {
                push_unique_warp_transport(
                    &mut transports,
                    WarpRegTransport::Proxy(format!("http://127.0.0.1:{port}")),
                );
            }
        } else if !clean.is_empty() {
            push_unique_warp_transport(
                &mut transports,
                WarpRegTransport::Interface(clean.to_string()),
            );
        }
        if transports.is_empty() {
            transports.push(WarpRegTransport::Direct);
        }
        return (false, transports);
    }

    let mut transports = Vec::new();
    if let Some(port) = read_service_mixed_port_from_config(&cfg_str) {
        push_unique_warp_transport(
            &mut transports,
            WarpRegTransport::Proxy(format!("http://127.0.0.1:{port}")),
        );
    }
    let mut section_proxy_count = 0usize;
    for sec in snapshot
        .sections
        .iter()
        .filter(|s| s.enabled && s.mixed_proxy_enabled && s.mixed_proxy_port > 0)
    {
        let candidate =
            WarpRegTransport::Proxy(format!("http://127.0.0.1:{}", sec.mixed_proxy_port));
        if !transports.contains(&candidate) {
            transports.push(candidate);
            section_proxy_count += 1;
            if section_proxy_count >= 2 {
                break;
            }
        }
    }
    push_unique_warp_transport(&mut transports, WarpRegTransport::Direct);
    (true, transports)
}

#[cfg(test)]
fn build_warp_curl_args(
    reg_json: &str,
    api_url: &str,
    transport: &WarpRegTransport,
) -> Vec<String> {
    let mut args = vec![
        "--silent".to_string(),
        "--show-error".to_string(),
        "--fail".to_string(),
        "--connect-timeout".to_string(),
        "10".to_string(),
        "--max-time".to_string(),
        "18".to_string(),
        "-X".to_string(),
        "POST".to_string(),
        "-H".to_string(),
        "Content-Type: application/json".to_string(),
        "-H".to_string(),
        "User-Agent: okhttp/3.12.1".to_string(),
        "--data".to_string(),
        reg_json.to_string(),
    ];
    match transport {
        WarpRegTransport::Proxy(url) => {
            args.push("--proxy".to_string());
            args.push(url.clone());
        }
        WarpRegTransport::Interface(iface) => {
            args.push("--interface".to_string());
            args.push(iface.clone());
        }
        WarpRegTransport::Direct => {}
    }
    args.push(api_url.to_string());
    args
}

fn is_valid_ecdsa_masque_outbound(val: &Value) -> bool {
    let priv_b64 = val
        .get("private_key")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let pub_b64 = val
        .get("public_key")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let Ok(priv_raw) = B64_STD.decode(priv_b64) else {
        return false;
    };
    let pub_clean = if pub_b64.contains("-----BEGIN") {
        pub_b64
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with("-----"))
            .collect::<String>()
    } else {
        pub_b64.to_string()
    };
    let Ok(pub_raw) = B64_STD.decode(pub_clean.trim()) else {
        return false;
    };
    // Valid SEC1/PKCS#8 EC P-256 private DER is ~118-138 bytes and SPKI DER is 91 bytes.
    priv_raw.len() >= 100 && pub_raw.len() >= 88
}

pub const DEFAULT_WARP_AWG_I1: &str = "<r 2><b 0x858000010001000000000669636c6f756403636f6d0000010001c00c000100010000105a00044d583737>";

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct WarpAccountBundle {
    pub wg_device_id: String,
    pub wg_access_token: String,
    pub wg_private_key: String,
    #[serde(default)]
    pub wg_public_key: String,
    pub wg_peer_public_key: String,
    pub wg_ipv4: String,
    pub wg_ipv6: String,
    pub wg_reserved: Vec<u8>,
    pub masque_device_id: String,
    pub masque_access_token: String,
    pub masque_private_key: String,
    pub masque_peer_public_key: String,
    pub masque_ipv4: String,
    pub masque_ipv6: String,
}

fn format_utc_rfc3339_millis_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(1_767_225_600);
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    let hour = tod / 3_600;
    let minute = (tod % 3_600) / 60;
    let second = tod % 60;
    // Civil calendar conversion from Unix day count (Howard Hinnant algorithm)
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if month <= 2 { 1 } else { 0 };
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.000Z")
}

fn generate_warp_serial_b64() -> String {
    use base64::Engine as _;
    let raw = base64::engine::general_purpose::STANDARD
        .decode(&crypto_gen::generate_wg_keypair().public_key)
        .unwrap_or_else(|_| vec![0u8; 8]);
    base64::engine::general_purpose::STANDARD.encode(&raw[..8.min(raw.len())])
}

struct WarpApiRequestParams<'a> {
    method: &'a str,
    url: &'a str,
    bearer_token: Option<&'a str>,
    user_agent: &'a str,
    cf_client_version: Option<&'a str>,
    body_json: &'a str,
    transport: &'a WarpRegTransport,
    force_ipv4: bool,
}

async fn warp_api_json_request_once(req: &WarpApiRequestParams<'_>) -> Result<Value, String> {
    let mut cmd = Command::new("curl");
    let mut real_args = vec![
        "--silent".to_string(),
        "--show-error".to_string(),
        "--connect-timeout".to_string(),
        "5".to_string(),
        "--max-time".to_string(),
        "8".to_string(),
        "-X".to_string(),
        req.method.to_string(),
        "-H".to_string(),
        "Content-Type: application/json".to_string(),
        "-H".to_string(),
        format!("User-Agent: {}", req.user_agent),
        "-w".to_string(),
        "\n__HTTP_CODE__:%{http_code}".to_string(),
    ];
    if req.force_ipv4 {
        real_args.push("-4".to_string());
    }
    if req.bearer_token.is_some() {
        real_args.push("-K".to_string());
        real_args.push("-".to_string());
    }
    if let Some(ver) = req.cf_client_version {
        real_args.push("-H".to_string());
        real_args.push(format!("CF-Client-Version: {ver}"));
    }
    match req.transport {
        WarpRegTransport::Proxy(px) => {
            real_args.push("--proxy".to_string());
            real_args.push(px.clone());
        }
        WarpRegTransport::Interface(iface) => {
            real_args.push("--interface".to_string());
            real_args.push(iface.clone());
        }
        WarpRegTransport::Direct => {}
    }
    real_args.push("--data".to_string());
    real_args.push(req.body_json.to_string());
    real_args.push(req.url.to_string());

    cmd.args(&real_args)
        .stdin(if req.bearer_token.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn curl: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        use tokio::io::AsyncWriteExt;
        if let Some(tok) = req.bearer_token {
            let safe_tok = tok.replace(['\r', '\n', '"'], "");
            let line = format!("header = \"Authorization: Bearer {safe_tok}\"\n");
            let _ = stdin.write_all(line.as_bytes()).await;
        }
        let _ = stdin.shutdown().await;
    }
    let out = tokio::time::timeout(Duration::from_secs(10), child.wait_with_output())
        .await
        .map_err(|_| "Timeout calling Cloudflare WARP API".to_string())?
        .map_err(|e| format!("curl wait error: {e}"))?;
    let stdout_str = String::from_utf8_lossy(&out.stdout);
    let (resp_body, http_code) =
        if let Some((b, marker)) = stdout_str.rsplit_once("\n__HTTP_CODE__:") {
            let code = marker.trim().parse::<u16>().unwrap_or(0);
            (b, code)
        } else {
            (stdout_str.as_ref(), 0)
        };
    if !out.status.success() {
        let err_txt = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err_txt.is_empty() {
            format!("curl exited with status {:?}", out.status.code())
        } else {
            err_txt
        });
    }
    if !(200..300).contains(&http_code) {
        let redacted = crypto_gen::redact_string(resp_body.trim());
        let snippet: String = redacted.chars().take(180).collect();
        return Err(format!("HTTP {http_code}: {snippet}"));
    }
    serde_json::from_str::<Value>(resp_body)
        .map_err(|e| format!("Invalid Cloudflare WARP API JSON response: {e}"))
}

async fn warp_api_json_request(
    method: &str,
    url: &str,
    bearer_token: Option<&str>,
    user_agent: &str,
    cf_client_version: Option<&str>,
    body: &Value,
    transport: &WarpRegTransport,
) -> Result<Value, String> {
    let body_json = serde_json::to_string(body).map_err(|e| format!("encode error: {e}"))?;
    let mut req = WarpApiRequestParams {
        method,
        url,
        bearer_token,
        user_agent,
        cf_client_version,
        body_json: &body_json,
        transport,
        force_ipv4: false,
    };
    let first_err = match warp_api_json_request_once(&req).await {
        Ok(v) => return Ok(v),
        Err(e) => e,
    };
    let should_retry_ipv4 = matches!(transport, WarpRegTransport::Direct)
        && (first_err.contains("Timeout")
            || first_err.contains("timed out")
            || first_err.contains("Failed to connect")
            || first_err.contains("status: Some(7)")
            || first_err.contains("status: Some(28)")
            || first_err.contains("curl: (7)")
            || first_err.contains("curl: (28)"));
    if should_retry_ipv4 {
        req.force_ipv4 = true;
        return warp_api_json_request_once(&req).await;
    }
    Err(first_err)
}

impl CoreManager {
    async fn provision_warp_internal(&self) -> anyhow::Result<WarpProvisioned> {
        let mut kp = crypto_gen::generate_wg_keypair();
        kp.private_key.clear();
        let mut dev_id = String::new();
        let mut access_token = String::new();
        let mut ipv4 = "172.16.0.2/32".to_string();
        let mut ipv6 = String::new();
        let mut server = "engage.cloudflareclient.com".to_string();
        let mut server_port: u16 = 2408;
        let mut peer_pub = String::new();
        let mut reserved_vec: Vec<u8> = Vec::new();
        let mut masque_outbound = json!(null);

        let snapshot = self.state.data.read().await.clone();
        let eff_core_cfg = Self::effective_core_config_path_for(&self.state, &snapshot.settings);
        let (try_core_direct_api, _transports) =
            resolve_warp_registration_transports(&snapshot, &eff_core_cfg);

        if try_core_direct_api
            && let Ok(Ok(core_warp)) = tokio::time::timeout(
                Duration::from_secs(6),
                self.clash_request("POST", "/tachyon/warp/register", Some("{}")),
            )
            .await
            && core_warp.get("ok").and_then(Value::as_bool) == Some(true)
        {
            if let Some(d) = core_warp.get("device_id").and_then(Value::as_str) {
                dev_id = d.to_string();
            }
            if let Some(tok) = core_warp.get("access_token").and_then(Value::as_str) {
                access_token = tok.to_string();
            }
            if let Some(wg) = core_warp.get("wireguard_outbound") {
                if let Some(pk) = wg.get("private_key").and_then(Value::as_str) {
                    kp.private_key = pk.trim().to_string();
                }
                if let Some(ppk) = wg
                    .get("peer_public_key")
                    .or_else(|| wg.pointer("/peers/0/public_key"))
                    .and_then(Value::as_str)
                {
                    peer_pub = ppk.trim().to_string();
                }
                if let Some(srv) = wg
                    .get("server")
                    .or_else(|| wg.pointer("/peers/0/address"))
                    .and_then(Value::as_str)
                    && !srv.trim().is_empty()
                {
                    server = srv.trim().to_string();
                }
                if let Some(port) = wg
                    .get("server_port")
                    .or_else(|| wg.pointer("/peers/0/port"))
                    .and_then(Value::as_u64)
                    && let Ok(p16) = u16::try_from(port)
                {
                    server_port = p16;
                }
                if let Some(addrs) = wg
                    .get("local_address")
                    .or_else(|| wg.get("address"))
                    .and_then(Value::as_array)
                {
                    for a in addrs.iter().filter_map(Value::as_str) {
                        if a.contains(':') {
                            ipv6 = a.to_string();
                        } else {
                            ipv4 = a.to_string();
                        }
                    }
                }
                if let Some(res) = wg
                    .get("reserved")
                    .or_else(|| wg.pointer("/peers/0/reserved"))
                    .and_then(Value::as_array)
                {
                    reserved_vec = res
                        .iter()
                        .filter_map(Value::as_u64)
                        .filter_map(|v| u8::try_from(v).ok())
                        .collect();
                }
            }
            if reserved_vec.is_empty()
                && let Some(res) = core_warp.get("reserved").and_then(Value::as_array)
            {
                reserved_vec = res
                    .iter()
                    .filter_map(Value::as_u64)
                    .filter_map(|v| u8::try_from(v).ok())
                    .collect();
            }
            if let Some(m) = core_warp.get("masque_outbound")
                && is_valid_ecdsa_masque_outbound(m)
            {
                masque_outbound = m.clone();
            }
        }

        if kp.private_key.is_empty() || peer_pub.is_empty() {
            match self.register_warp_account_bundle(true, false).await {
                Ok(bundle) => {
                    dev_id = bundle.wg_device_id;
                    access_token = bundle.wg_access_token;
                    kp.private_key = bundle.wg_private_key.clone();
                    kp.public_key = bundle.wg_public_key;
                    peer_pub = bundle.wg_peer_public_key;
                    let v4t = bundle.wg_ipv4.trim();
                    if !v4t.is_empty() {
                        ipv4 = if v4t.contains('/') {
                            v4t.to_string()
                        } else {
                            format!("{v4t}/32")
                        };
                    }
                    let v6t = bundle.wg_ipv6.trim();
                    if !v6t.is_empty() {
                        ipv6 = if v6t.contains('/') {
                            v6t.to_string()
                        } else {
                            format!("{v6t}/128")
                        };
                    }
                    reserved_vec = bundle.wg_reserved;
                }
                Err(e) => {
                    let selected = snapshot.settings.warp_proxy_section.trim();
                    let hint = if selected.is_empty() {
                        ". Проверьте доступность api.devices.cloudflare.com / api.cloudflareclient.com или выберите секцию с туннелем/прокси в «Расширенных настройках» (Прокси для регистрации WARP).".to_string()
                    } else {
                        format!(
                            ". Выбранный транспорт «{selected}» не смог подключиться к WARP API — проверьте, что секция активна и конфигурация применена."
                        )
                    };
                    anyhow::bail!(
                        "Не удалось зарегистрировать устройство Cloudflare WARP: {e}{hint}"
                    );
                }
            }
        }

        if kp.private_key.is_empty() || peer_pub.is_empty() {
            anyhow::bail!(
                "Регистрация WARP не вернула обязательные ключи WireGuard (private_key / peer_public_key)"
            );
        }
        if dev_id.is_empty() {
            dev_id = format!("warp-{}", crypto_gen::generate_hex(6));
        }

        #[cfg_attr(not(feature = "warp-auto"), allow(unused_mut))]
        let mut best_rtt_ms: Option<u32> = None;
        #[cfg_attr(not(feature = "warp-auto"), allow(unused_mut))]
        let mut verified_handshake = false;
        #[cfg(feature = "warp-auto")]
        {
            let scan_opts = crate::warp_auto::NativeScanOptions {
                protocol: "awg31".to_string(),
                max_candidates: 24,
                max_results: 3,
                rounds: 2,
                per_probe_timeout: Duration::from_millis(600),
                deadline: std::time::Instant::now() + Duration::from_secs(6),
                ..crate::warp_auto::NativeScanOptions::default()
            };
            if let Ok(results) = crate::warp_auto::run_native_warp_scan(scan_opts, true).await
                && let Some(best) = results
                    .iter()
                    .find(|r| r.verified_handshake && !r.torn)
                    .or_else(|| results.first())
                && !best.ip.trim().is_empty()
                && best.port > 0
            {
                server = best.ip.clone();
                server_port = best.port;
                best_rtt_ms = Some(best.rtt_ms);
                verified_handshake = best.verified_handshake;
            }
        }

        let endpoint = if server.contains(':') {
            format!("[{server}]:{server_port}")
        } else {
            format!("{server}:{server_port}")
        };
        let reserved_csv = reserved_vec
            .iter()
            .map(u8::to_string)
            .collect::<Vec<_>>()
            .join(",");

        let payload = json!({
            "ok": true,
            "success": true,
            "source_id": "warp_cf",
            "device_id": dev_id,
            "private_key": kp.private_key,
            "peer_public_key": peer_pub,
            "public_key": peer_pub,
            "client_public_key": kp.public_key,
            "server_address": server,
            "server": server,
            "server_port": server_port,
            "endpoint": endpoint,
            "local_address": ipv4,
            "ipv4": ipv4,
            "ipv6_address": ipv6,
            "ipv6": ipv6,
            "reserved": reserved_vec,
            "mtu": 1280,
            "awg_version": "2.0",
            "jc": 4,
            "jmin": 40,
            "jmax": 70,
            "s1": 0,
            "s2": 0,
            "s3": 0,
            "s4": 0,
            "h1": 1,
            "h2": 2,
            "h3": 3,
            "h4": 4,
            "i1": DEFAULT_WARP_AWG_I1,
            "i2": "",
            "i3": "",
            "i4": "",
            "i5": "",
            "awg_jc": 4,
            "awg_jmin": 40,
            "awg_jmax": 70,
            "awg_s1": 0,
            "awg_s2": 0,
            "awg_s3": 0,
            "awg_s4": 0,
            "awg_h1": "1",
            "awg_h2": "2",
            "awg_h3": "3",
            "awg_h4": "4",
            "awg_i1": DEFAULT_WARP_AWG_I1,
            "awg_i2": "",
            "awg_i3": "",
            "awg_i4": "",
            "awg_i5": "",
            "rtt_ms": best_rtt_ms,
            "verified_handshake": verified_handshake,
            "scanner": "native",
            "masque_outbound": masque_outbound,
        });

        Ok(WarpProvisioned {
            payload,
            access_token,
            endpoint,
            server,
            server_port,
            private_key: kp.private_key,
            peer_public_key: peer_pub,
            dev_id,
            ipv4,
            ipv6,
            reserved_csv,
        })
    }

    /// Provision Cloudflare WARP account credentials without mutating persistent router config.
    pub async fn provision_warp_credentials(&self) -> anyhow::Result<Value> {
        Ok(self.provision_warp_internal().await?.payload)
    }

    fn build_warp_outbound_source(
        prov: &WarpProvisioned,
        now_unix: i64,
    ) -> crate::store::OutboundSource {
        let mut local_addrs = Vec::new();
        for addr in [prov.ipv4.trim(), prov.ipv6.trim()] {
            if !addr.is_empty() && !local_addrs.iter().any(|a: &String| a == addr) {
                local_addrs.push(addr.to_string());
            }
        }
        crate::store::OutboundSource {
            id: "warp_cf".to_string(),
            enabled: true,
            name: "Cloudflare WARP".to_string(),
            source_type: "warp".to_string(),
            wg_endpoint: prov.endpoint.clone(),
            wg_private_key: prov.private_key.clone(),
            wg_peer_public_key: prov.peer_public_key.clone(),
            wg_local_address: local_addrs.join(", "),
            wg_reserved: prov.reserved_csv.clone(),
            wg_mtu: 1280,
            awg_jc: 4,
            awg_jmin: 40,
            awg_jmax: 70,
            awg_s1: 0,
            awg_s2: 0,
            awg_h1: "1".to_string(),
            awg_h2: "2".to_string(),
            awg_h3: "3".to_string(),
            awg_h4: "4".to_string(),
            awg_i1: DEFAULT_WARP_AWG_I1.to_string(),
            warp_device_id: prov.dev_id.clone(),
            warp_access_token: prov.access_token.clone(),
            warp_local_address: local_addrs.join(", "),
            warp_ipv4: prov.ipv4.clone(),
            warp_ipv6: prov.ipv6.clone(),
            warp_private_key: prov.private_key.clone(),
            warp_peer_public_key: prov.peer_public_key.clone(),
            warp_server: prov.server.clone(),
            warp_server_port: prov.server_port,
            warp_reserved: prov.reserved_csv.clone(),
            warp_mtu: 1280,
            last_updated_unix: now_unix,
            ..Default::default()
        }
    }

    /// Register fresh WireGuard (and optionally 2-step SEC1 P-256 MASQUE) Cloudflare WARP credentials
    /// over configured WARP registration transports (`warp_proxy_section` + direct fallback).
    pub async fn register_warp_account_bundle(
        &self,
        include_wg: bool,
        include_masque: bool,
    ) -> anyhow::Result<WarpAccountBundle> {
        let snapshot = self.state.data.read().await.clone();
        let eff_core_cfg = Self::effective_core_config_path_for(&self.state, &snapshot.settings);
        let (_, transports) = resolve_warp_registration_transports(&snapshot, &eff_core_cfg);
        let mut bundle = WarpAccountBundle::default();

        if include_wg {
            let kp = crypto_gen::generate_wg_keypair();
            let reg_body = json!({
                "key": kp.public_key,
                "install_id": "",
                "fcm_token": "",
                "tos": format_utc_rfc3339_millis_now(),
                "model": "PC",
                "serial_number": generate_warp_serial_b64(),
                "locale": "en_US",
            });
            let mut last_err = "WARP WireGuard registration failed".to_string();
            let mut registered = None;
            'wg_tx: for tx in &transports {
                for url in [
                    "https://api.devices.cloudflare.com/v0a4005/reg",
                    "https://api.cloudflareclient.com/v0a5641/reg",
                ] {
                    match warp_api_json_request(
                        "POST",
                        url,
                        None,
                        "okhttp/3.12.1",
                        Some("a-6.11-2223"),
                        &reg_body,
                        tx,
                    )
                    .await
                    {
                        Ok(cf)
                            if cf
                                .pointer("/config/peers/0/public_key")
                                .and_then(Value::as_str)
                                .is_some_and(|s| !s.trim().is_empty()) =>
                        {
                            let id = cf
                                .get("id")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            let tok = cf
                                .get("token")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            if id.is_empty() || tok.is_empty() {
                                last_err = "Missing id/token in WARP response".to_string();
                                continue;
                            }
                            let mut patch_res = warp_api_json_request(
                                "PATCH",
                                &format!("{url}/{id}"),
                                Some(&tok),
                                "okhttp/3.12.1",
                                Some("a-6.11-2223"),
                                &json!({"warp_enabled": true}),
                                tx,
                            )
                            .await;
                            if patch_res.is_err() {
                                tokio::time::sleep(Duration::from_millis(500)).await;
                                patch_res = warp_api_json_request(
                                    "PATCH",
                                    &format!("{url}/{id}"),
                                    Some(&tok),
                                    "okhttp/3.12.1",
                                    Some("a-6.11-2223"),
                                    &json!({"warp_enabled": true}),
                                    tx,
                                )
                                .await;
                            }
                            if let Err(patch_err) = patch_res {
                                last_err = format!("WARP device enable PATCH failed: {patch_err}");
                                continue;
                            }
                            registered = Some(cf);
                            break 'wg_tx;
                        }
                        Ok(_) => last_err = "Missing peer public key in WARP response".to_string(),
                        Err(e) => last_err = e,
                    }
                }
            }
            let Some(cf) = registered else {
                anyhow::bail!("{last_err}");
            };
            bundle.wg_device_id = cf
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            bundle.wg_access_token = cf
                .get("token")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            bundle.wg_private_key = kp.private_key;
            bundle.wg_public_key = kp.public_key;
            bundle.wg_peer_public_key = cf
                .pointer("/config/peers/0/public_key")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            bundle.wg_ipv4 = cf
                .pointer("/config/interface/addresses/v4")
                .and_then(Value::as_str)
                .unwrap_or("172.16.0.2")
                .trim()
                .to_string();
            bundle.wg_ipv6 = cf
                .pointer("/config/interface/addresses/v6")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if let Some(cid) = cf.pointer("/config/client_id").and_then(Value::as_str)
                && let Ok(raw_b) = B64_STD.decode(cid.trim())
                && raw_b.len() >= 3
            {
                bundle.wg_reserved = raw_b[..3].to_vec();
            }
        }

        #[cfg(not(feature = "warp-auto"))]
        let _ = include_masque;
        #[cfg(feature = "warp-auto")]
        if include_masque {
            let placeholder_b64 = crypto_gen::generate_wg_keypair().public_key;
            let serial = generate_warp_serial_b64();
            let step1_body = json!({
                "key": placeholder_b64,
                "install_id": "",
                "fcm_token": "",
                "tos": format_utc_rfc3339_millis_now(),
                "model": "PC",
                "serial_number": serial,
                "os_version": "10",
                "key_type": "curve25519",
                "tunnel_type": "wireguard",
                "locale": "en_US",
            });
            let ec_kp = crypto_gen::generate_ecdsa_p256_der();
            let base_url = "https://api.devices.cloudflare.com/v0a4471/reg";
            let mut last_err = "WARP MASQUE registration failed".to_string();
            let mut enrolled_res: Option<(String, String, Value)> = None;

            for tx in &transports {
                match warp_api_json_request(
                    "POST",
                    base_url,
                    None,
                    "WARP for Android",
                    Some("a-6.35-4471"),
                    &step1_body,
                    tx,
                )
                .await
                {
                    Ok(first) => {
                        let id = first
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let tok = first
                            .get("token")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        if id.is_empty() || tok.is_empty() {
                            last_err = "MASQUE step 1 response missing id/token".to_string();
                            continue;
                        }
                        let step2_body = json!({
                            "key": ec_kp.public_key_spki_b64,
                            "key_type": "secp256r1",
                            "tunnel_type": "masque",
                            "name": "tachyon",
                        });
                        match warp_api_json_request(
                            "PATCH",
                            &format!("{base_url}/{id}"),
                            Some(&tok),
                            "WARP for Android",
                            Some("a-6.35-4471"),
                            &step2_body,
                            tx,
                        )
                        .await
                        {
                            Ok(second)
                                if second
                                    .pointer("/config/peers/0/public_key")
                                    .and_then(Value::as_str)
                                    .is_some_and(|s| !s.trim().is_empty()) =>
                            {
                                enrolled_res = Some((id, tok, second));
                                break;
                            }
                            Ok(_) => {
                                last_err = "MASQUE step 2 missing peer public key".to_string();
                            }
                            Err(e) => last_err = e,
                        }
                    }
                    Err(e) => last_err = e,
                }
            }
            let Some((id, tok, enrolled)) = enrolled_res else {
                anyhow::bail!("{last_err}");
            };
            let peer_raw = enrolled
                .pointer("/config/peers/0/public_key")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let peer_clean = if peer_raw.contains("-----BEGIN") {
                peer_raw
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty() && !l.starts_with("-----"))
                    .collect::<String>()
            } else {
                peer_raw.to_string()
            };
            bundle.masque_device_id = id;
            bundle.masque_access_token = tok;
            bundle.masque_private_key = ec_kp.private_key_der_b64;
            bundle.masque_peer_public_key = peer_clean;
            bundle.masque_ipv4 = enrolled
                .pointer("/config/interface/addresses/v4")
                .and_then(Value::as_str)
                .unwrap_or("172.16.0.2")
                .trim()
                .to_string();
            bundle.masque_ipv6 = enrolled
                .pointer("/config/interface/addresses/v6")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
        }

        Ok(bundle)
    }

    /// Register or provision a 1-click Cloudflare WARP / MASQUE `OutboundSource`,
    /// persisting `warp_cf` into the router store and triggering hot reload.
    pub async fn register_warp_source(&self) -> anyhow::Result<Value> {
        let prov = self.provision_warp_internal().await?;

        let mut candidate = self.state.data.read().await.clone();
        let warp_src = Self::build_warp_outbound_source(&prov, unix_now_secs());

        if let Some(existing) = candidate
            .outbound_sources
            .iter_mut()
            .find(|s| s.id == "warp_cf" || s.source_type == "warp")
        {
            *existing = warp_src;
        } else {
            candidate.outbound_sources.push(warp_src);
        }
        transaction::commit_transaction(&self.state, candidate).await?;
        let _ = self.apply_or_reload().await;

        Ok(prov.payload)
    }

    /// Set per-device upload/download rate limit via `tachyon-core` `POST /tachyon/devices/limit`.
    pub async fn set_device_rate_limit(
        &self,
        ip: &str,
        limit_up_bps: u64,
        limit_down_bps: u64,
    ) -> anyhow::Result<Value> {
        let mut candidate = self.state.data.read().await.clone();
        let entry = candidate
            .device_registry
            .entry(ip.to_string())
            .or_insert_with(|| crate::store::DeviceMeta {
                ip: ip.to_string(),
                ..Default::default()
            });
        entry.limit_up_bps = limit_up_bps;
        entry.limit_down_bps = limit_down_bps;
        transaction::commit_transaction(&self.state, candidate).await?;

        let payload = json!({
            "ip": ip,
            "limit_up_bps": limit_up_bps,
            "limit_down_bps": limit_down_bps
        })
        .to_string();
        let res = self
            .clash_request("POST", "/tachyon/devices/limit", Some(&payload))
            .await
            .unwrap_or_else(|_| {
                json!({
                    "ok": true,
                    "ip": ip,
                    "limit_up_bps": limit_up_bps,
                    "limit_down_bps": limit_down_bps
                })
            });
        Ok(res)
    }

    pub async fn get_core_flight_recorder(&self) -> Value {
        self.clash_request("GET", "/tachyon/flight?limit=250", None)
            .await
            .unwrap_or_else(|_| json!({"records": [], "total": 0}))
    }

    pub async fn clear_core_flight_recorder(&self) -> Value {
        self.clash_request("DELETE", "/tachyon/flight", None)
            .await
            .unwrap_or_else(|_| json!({"ok": true}))
    }

    pub async fn get_core_failover(&self) -> Value {
        self.clash_request("GET", "/tachyon/failover", None)
            .await
            .unwrap_or_else(|_| json!({"groups": [], "total": 0}))
    }

    pub async fn restore_core_failover(&self, tag: &str) -> Value {
        let body = json!({"tag": tag}).to_string();
        self.clash_request("POST", "/tachyon/failover/restore", Some(&body))
            .await
            .unwrap_or_else(|_| json!({"ok": true, "tag": tag}))
    }

    pub async fn get_core_memory(&self) -> Value {
        self.clash_request("GET", "/tachyon/memory", None)
            .await
            .unwrap_or_else(|_| json!({"ok": false}))
    }

    pub async fn get_core_stats(&self, reset: bool) -> Value {
        let path = if reset {
            "/tachyon/stats?reset=1"
        } else {
            "/tachyon/stats"
        };
        self.clash_request("GET", path, None)
            .await
            .unwrap_or_else(|_| json!({"inbounds": {}, "outbounds": {}, "users": {}}))
    }

    pub async fn kick_core_session(&self, user: &str, inbound: &str) -> Value {
        let body = json!({"user": user, "inbound": inbound}).to_string();
        self.clash_request("POST", "/tachyon/kick", Some(&body))
            .await
            .unwrap_or_else(|_| json!({"ok": true, "closed": 0}))
    }

    pub async fn recheck_core_routes(&self) -> Value {
        self.clash_request("POST", "/tachyon/route-recheck", Some("{}"))
            .await
            .unwrap_or_else(|_| json!({"ok": true}))
    }

    pub async fn get_tailscale_status(&self) -> Value {
        self.clash_request("GET", "/tailscale", None)
            .await
            .unwrap_or_else(|_| json!({"ok": false, "peers": []}))
    }

    /// Ping a Tailscale mesh peer (`GET /tailscale/{name}/ping?address=<ip>&timeout=<ms>`),
    /// attaching peer transport state (`direct` UDP vs DERP relay) from `GET /tailscale`.
    pub async fn ping_tailscale_peer(
        &self,
        endpoint: &str,
        address: &str,
        timeout_ms: u64,
    ) -> anyhow::Result<Value> {
        let addr = address.trim();
        if addr.is_empty() {
            anyhow::bail!("tailscale peer address is required");
        }
        let status = self.get_tailscale_status().await;
        let mut resolved_ep = endpoint.trim().to_string();
        let mut peer_direct: Option<bool> = None;

        let inspect_peer_list = |peers: &[Value], peer_addr: &str| -> Option<bool> {
            peers.iter().find_map(|p| {
                let matches = p
                    .get("tailscale_ips")
                    .and_then(Value::as_array)
                    .is_some_and(|ips| {
                        ips.iter()
                            .filter_map(Value::as_str)
                            .any(|ip| ip == peer_addr)
                    });
                if matches {
                    p.get("active").and_then(Value::as_bool)
                } else {
                    None
                }
            })
        };

        if let Some(peers) = status.get("peers").and_then(Value::as_array) {
            peer_direct = inspect_peer_list(peers, addr);
        }
        if resolved_ep.is_empty() {
            if let Some(eps) = status.get("endpoints").and_then(Value::as_array) {
                for ep in eps {
                    if let Some(ep_peers) = ep.get("peers").and_then(Value::as_array)
                        && let Some(active) = inspect_peer_list(ep_peers, addr)
                    {
                        peer_direct = Some(active);
                        if let Some(t) = ep.get("tag").and_then(Value::as_str) {
                            resolved_ep = t.to_string();
                            break;
                        }
                    }
                }
                if resolved_ep.is_empty() {
                    resolved_ep = eps
                        .first()
                        .and_then(|e| e.get("tag").and_then(Value::as_str))
                        .unwrap_or("")
                        .to_string();
                }
            }
            if resolved_ep.is_empty()
                && let Some(tag) = status.get("tag").and_then(Value::as_str)
            {
                resolved_ep = tag.to_string();
            }
        }
        if resolved_ep.is_empty() {
            let d = self.state.data.read().await;
            if let Some(src) = d
                .outbound_sources
                .iter()
                .find(|s| s.enabled && s.source_type == "tailscale")
            {
                resolved_ep = format!("ts-{}", src.id);
            }
        }
        if resolved_ep.is_empty() {
            anyhow::bail!("no active tailscale endpoint tag found");
        }

        let eff_timeout = timeout_ms.clamp(500, 30_000);
        let enc_ep = crate::store::url_encode_component(&resolved_ep);
        let enc_addr = crate::store::url_encode_component(addr);
        let path = format!("/tailscale/{enc_ep}/ping?address={enc_addr}&timeout={eff_timeout}");
        let mut resp = self.clash_request("GET", &path, None).await?;
        let latency_ms = resp.get("latency").and_then(Value::as_f64);
        if let Some(obj) = resp.as_object_mut() {
            obj.insert("ok".into(), json!(true));
            obj.insert("endpoint".into(), json!(resolved_ep));
            obj.insert("address".into(), json!(addr));
            if let Some(ms) = latency_ms {
                obj.insert("latency_ms".into(), json!(ms));
            }
            if let Some(direct) = peer_direct {
                obj.insert("direct".into(), json!(direct));
                obj.insert("path".into(), json!(if direct { "direct" } else { "derp" }));
            }
        }
        Ok(resp)
    }

    /// Check installed vs latest versions for `tachyon`, `tachyon-core`, DPI/transport engines, and `tachyon-lists`.
    pub async fn check_updates(&self) -> Value {
        let (core_ver, core_running, core_pid) = {
            let live = self.state.live.read().await;
            (
                live.core_version.clone(),
                live.core_running,
                live.core_pid.unwrap_or(0),
            )
        };
        let (rulesets_dir, torr_enabled, sub_count) = {
            let d = self.state.data.read().await;
            (
                d.settings.rulesets_dir.clone(),
                d.settings.torrserver_direct_enabled,
                d.outbound_sources.len(),
            )
        };
        let engine_variant = "tachyon-core".to_string();
        let data_dir = crate::snapshots::data_dir_for_state(&self.state);
        let rulesets_dir_clone = rulesets_dir.clone();
        let data_dir_clone = data_dir.clone();
        let (
            rulesets_files,
            (fp_inst, fp_run, fp_pid, fp_ver),
            (torr_inst, torr_run, torr_pid, _),
            tachyon_bak,
            core_bak,
        ) = tokio::task::spawn_blocking(move || {
            let mut rulesets_files = Vec::new();
            if let Ok(rd) = std::fs::read_dir(&rulesets_dir_clone) {
                for entry in rd.flatten() {
                    let p = entry.path();
                    if p.extension()
                        .and_then(|x| x.to_str())
                        .is_some_and(|ext| ext == "trs" || ext == "srs")
                        && let Ok(meta) = entry.metadata()
                    {
                        let name = p
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("")
                            .to_string();
                        let mtime = meta
                            .modified()
                            .ok()
                            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                            .map(|d| d.as_secs() as i64)
                            .unwrap_or(0);
                        rulesets_files.push(json!({
                            "name": name,
                            "size_bytes": meta.len(),
                            "updated_at": mtime
                        }));
                    }
                }
            }
            let read_ver_file = |paths: &[&str]| -> Option<String> {
                for p in paths {
                    if let Ok(raw) = std::fs::read_to_string(p) {
                        let s = raw.lines().next().unwrap_or("").trim();
                        if !s.is_empty() {
                            return Some(s.to_string());
                        }
                    }
                }
                None
            };
            let check_bin = |paths: &[&str],
                             proc_name: &str,
                             ver_files: &[&str],
                             fallback_ver: &str|
             -> (bool, bool, u32, String) {
                let installed = paths.iter().any(|p| Path::new(p).exists());
                let (running, pid) = if installed {
                    if let Some((p, _)) = sys_info::find_running_process_by_name(proc_name) {
                        (true, p)
                    } else {
                        (false, 0)
                    }
                } else {
                    (false, 0)
                };
                let ver = if installed {
                    read_ver_file(ver_files).unwrap_or_else(|| fallback_ver.to_string())
                } else {
                    "не установлен".to_string()
                };
                (installed, running, pid, ver)
            };
            let fp = check_bin(
                &[
                    "/usr/bin/fptn-client-cli",
                    "/usr/bin/fptn-client",
                    "/opt/fptn/fptn-client",
                ],
                "fptn",
                &["/etc/fptn/.version"],
                "установлен",
            );
            let torr = check_bin(
                &[
                    "/usr/bin/torrserver",
                    "/opt/torrserver/torrserver",
                    "/usr/sbin/torrserver",
                ],
                "torrserver",
                &[],
                "установлен",
            );
            let tachyon_bak = crate::snapshots::read_backup_meta(&data_dir_clone, "tachyon");
            let core_bak = crate::snapshots::read_backup_meta(&data_dir_clone, "tachyon-core");
            (rulesets_files, fp, torr, tachyon_bak, core_bak)
        })
        .await
        .unwrap_or_default();
        let trs_count = rulesets_files.len();
        let core_ver_str = if core_ver.is_empty() {
            "0.4.4".to_string()
        } else {
            core_ver
        };

        let components = vec![
            json!({
                "id": "tachyon",
                "name": "Tachyon",
                "category": "core",
                "desc": "Основной сервис оркестрации, веб-интерфейс, REST/MCP агент и автономный Watchdog",
                "installed": true,
                "running": true,
                "pid": std::process::id(),
                "version": crate::store::TACHYON_VERSION,
                "latest": crate::store::TACHYON_VERSION,
                "repo": "Dushnilin/tachyon",
                "backup_version": tachyon_bak.as_ref().map(|m| m.version.as_str()).unwrap_or(""),
                "backup_time": tachyon_bak.as_ref().map(|m| m.backed_up_at).unwrap_or(0),
                "can_rollback": tachyon_bak.is_some() || self.state.lkg_path.exists()
            }),
            json!({
                "id": "tachyon-core",
                "name": "Tachyon Core",
                "category": "core",
                "desc": "Основной движок маршрутизации (включает встроенный Desync 2.0, FPTN и Tailscale endpoint)",
                "installed": true,
                "running": core_running,
                "pid": core_pid,
                "version": core_ver_str,
                "latest": core_ver_str,
                "variant": &engine_variant,
                "variants": ["tachyon-core"],
                "repo": "Dushnilin/tachyon-core",
                "backup_version": core_bak.as_ref().map(|m| m.version.as_str()).unwrap_or(""),
                "backup_time": core_bak.as_ref().map(|m| m.backed_up_at).unwrap_or(0),
                "can_rollback": core_bak.is_some()
                    || crate::platform::paths()
                        .bin_dir
                        .join("tachyon-core.prev")
                        .exists()
                    || crate::platform::paths()
                        .bin_dir
                        .join("tachyon-core.bak")
                        .exists()
                    || Path::new("/usr/bin/tachyon-core.prev").exists()
                    || Path::new("/usr/bin/tachyon-core.bak").exists()
            }),
            json!({
                "id": "fptn",
                "name": "FPTN",
                "category": "transport",
                "desc": "Клиент протокола FPTN (внешний пакет fptn-client; нативный режим доступен внутри tachyon-core)",
                "installed": fp_inst,
                "running": fp_run,
                "pid": fp_pid,
                "version": fp_ver,
                "latest": "0.3.2",
                "repo": "Dushnilin/fptn",
                "can_rollback": false
            }),
            json!({
                "id": "direct_bypass",
                "name": "Direct Bypass (cgroup / nftables)",
                "category": "service",
                "desc": "Прямой маршрут в обход туннелей для выбранных процессов и локальных служб роутера",
                "installed": true,
                "running": core_running,
                "pid": core_pid,
                "version": "встроен",
                "latest": "встроен",
                "repo": "Dushnilin/tachyon",
                "can_rollback": false
            }),
            json!({
                "id": "torrserver_direct",
                "name": "TorrServer Direct",
                "category": "service",
                "desc": "Прямой обход cgroup для локального медиасервера TorrServer",
                "installed": torr_inst,
                "running": torr_enabled && torr_run,
                "pid": torr_pid,
                "version": if torr_inst { if torr_enabled { "активен" } else { "выключен" } } else { "не установлен" },
                "latest": "встроен",
                "repo": "Dushnilin/tachyon",
                "can_rollback": false
            }),
        ];

        json!({
            "ok": true,
            "orchestrator_version": crate::store::TACHYON_VERSION,
            "orchestrator_latest": crate::store::TACHYON_VERSION,
            "core_installed": core_ver_str,
            "core_latest": core_ver_str,
            "arch": std::env::consts::ARCH,
            "lists_installed_count": trs_count,
            "subscriptions_count": sub_count,
            "rulesets": rulesets_files,
            "components": components,
            "lists_repo": "https://github.com/Dushnilin/tachyon-lists",
            "core_repo": "https://github.com/Dushnilin/tachyon-core",
            "tachyon_repo": "https://github.com/Dushnilin/tachyon"
        })
    }

    /// Run a background component/lists update or lifecycle action and record progress in `LiveTelemetry.jobs`.
    pub async fn run_update_job(&self, target: &str) -> Value {
        self.component_action(target, "update", None).await
    }

    /// Unified component lifecycle & update manager (`check`, `update`, `backup`, `restart`, `stop`, `rollback`, `set_variant`).
    pub async fn component_action(
        &self,
        component: &str,
        action: &str,
        variant: Option<&str>,
    ) -> Value {
        let Some(_canon) = crate::updater::resolve_known_component(component) else {
            return json!({
                "ok": false,
                "job_id": "",
                "result": {
                    "ok": false,
                    "component": component,
                    "action": action,
                    "error": format!("Unsupported component: {component}")
                }
            });
        };
        let job_id = self.state.live.write().await.start_job(
            component,
            &format!("Выполнение действия '{action}' для компонента '{component}'"),
        );

        let data_dir = crate::snapshots::data_dir_for_state(&self.state);
        let (backup_enabled, core_bin_cfg) = {
            let d = self.state.data.read().await;
            (
                d.settings.component_backup_enabled,
                d.settings.core_bin_path.clone(),
            )
        };
        let platform_core_bin = crate::platform::paths().bin_dir.join("tachyon-core");
        let core_bin_path =
            if !core_bin_cfg.trim().is_empty() && Path::new(core_bin_cfg.trim()).is_file() {
                Path::new(core_bin_cfg.trim()).to_path_buf()
            } else if platform_core_bin.is_file() {
                platform_core_bin
            } else {
                Path::new("/usr/bin/tachyon-core").to_path_buf()
            };
        let core_ver = {
            let live = self.state.live.read().await;
            if live.core_version.is_empty() {
                "0.4.8".to_string()
            } else {
                live.core_version.clone()
            }
        };

        if matches!(action, "update" | "install" | "reinstall") && backup_enabled {
            if component == "tachyon" {
                let src = crate::snapshots::resolve_tachyon_daemon_bin_path();
                let dd = data_dir.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    crate::snapshots::backup_binary(
                        &dd,
                        "tachyon",
                        &src,
                        crate::store::TACHYON_VERSION,
                    )
                })
                .await;
            } else if crate::snapshots::normalize_backup_component(component)
                == Some("tachyon-core")
            {
                let src = core_bin_path.clone();
                let dd = data_dir.clone();
                let cv = core_ver.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    crate::snapshots::backup_binary(&dd, "tachyon-core", &src, &cv)
                })
                .await;
            }
        }

        let res = match (component, action) {
            ("subscriptions", _) => {
                let cnt = self.refresh_all_subscriptions().await.unwrap_or(0);
                json!({ "ok": true, "component": component, "action": action, "updated_subscriptions": cnt, "message": format!("Обновлено подписок: {cnt}") })
            }
            ("lists" | "rulesets", _) => {
                let (
                    rulesets_dir,
                    github_mirror,
                    list_names,
                    subnet_services,
                    remote_plain_urls,
                    remote_subnet_urls,
                    proxy_opt,
                    low_ram,
                ) = {
                    let d = self.state.data.read().await;
                    let (names, subnets) = crate::updater::collect_community_sync_targets(&d);
                    let plain_urls = crate::updater::collect_remote_plain_list_urls(&d);
                    let subnet_urls = crate::updater::collect_remote_subnet_ruleset_urls(&d);
                    let px = Self::resolve_lists_download_proxy_url(&self.state, &d);
                    let low_ram = {
                        #[cfg(target_os = "linux")]
                        {
                            std::fs::read_to_string("/proc/meminfo")
                                .ok()
                                .and_then(|raw| {
                                    raw.lines()
                                        .find_map(|l| l.strip_prefix("MemTotal:"))
                                        .and_then(|rest| rest.split_whitespace().next())
                                        .and_then(|tok| tok.parse::<u64>().ok())
                                })
                                .is_some_and(|kb| kb > 0 && kb < 256 * 1024)
                        }
                        #[cfg(not(target_os = "linux"))]
                        {
                            false
                        }
                    };
                    (
                        crate::diagnostics::effective_rulesets_dir(&d.settings),
                        d.settings.github_mirror.clone(),
                        names,
                        subnets,
                        plain_urls,
                        subnet_urls,
                        px,
                        low_ram,
                    )
                };
                let mut dead_hosts = std::collections::HashSet::new();
                let mut validators = crate::updater::read_list_validators();
                let catalog = crate::updater::fetch_tachyon_lists_catalog(
                    self,
                    &github_mirror,
                    proxy_opt.as_deref(),
                    &mut dead_hosts,
                )
                .await;
                let trs_outcome = crate::updater::sync_community_trs_lists_with_catalog(
                    self,
                    &rulesets_dir,
                    &github_mirror,
                    proxy_opt.as_deref(),
                    &list_names,
                    low_ram,
                    &mut dead_hosts,
                    &mut validators,
                    catalog.as_ref(),
                )
                .await;
                let mut any_changed = trs_outcome.any_changed;
                let sub_outcome = crate::updater::sync_community_subnet_lists(
                    self,
                    &rulesets_dir,
                    &github_mirror,
                    proxy_opt.as_deref(),
                    &subnet_services,
                    &mut dead_hosts,
                    &mut validators,
                )
                .await;
                let plain_outcome = crate::updater::sync_remote_plain_lists(
                    self,
                    &rulesets_dir,
                    &github_mirror,
                    proxy_opt.as_deref(),
                    &remote_plain_urls,
                    &mut dead_hosts,
                    &mut validators,
                )
                .await;
                let subnet_ruleset_outcome = crate::updater::sync_remote_subnet_rulesets(
                    self,
                    &rulesets_dir,
                    &github_mirror,
                    proxy_opt.as_deref(),
                    &remote_subnet_urls,
                    &mut dead_hosts,
                    &mut validators,
                    catalog.as_ref(),
                )
                .await;
                crate::updater::write_list_validators(&validators);
                if sub_outcome.any_changed
                    || plain_outcome.any_changed
                    || subnet_ruleset_outcome.any_changed
                {
                    any_changed = true;
                }
                if any_changed {
                    let _ = self.apply_or_reload().await;
                }
                let info = self.check_updates().await;
                let cnt = info
                    .get("lists_installed_count")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                json!({ "ok": true, "component": component, "action": action, "lists_count": cnt, "message": format!("Синхронизировано наборов правил (.trs/.srs): {cnt}") })
            }
            ("torrserver_direct", "toggle" | "restart" | "update" | "start" | "stop") => {
                let mut candidate = self.state.data.read().await.clone();
                candidate.settings.torrserver_direct_enabled = match action {
                    "stop" => false,
                    "start" | "update" => true,
                    _ => !candidate.settings.torrserver_direct_enabled,
                };
                let new_state = candidate.settings.torrserver_direct_enabled;
                let _ = transaction::commit_transaction(&self.state, candidate).await;
                let _ = self.apply_or_reload().await;
                json!({ "ok": true, "component": component, "enabled": new_state, "message": if new_state { "TorrServer Direct включён" } else { "TorrServer Direct выключен" } })
            }
            ("tachyon-core", "stop") => {
                let _ = self.stop().await;
                json!({ "ok": true, "component": component, "action": "stop", "message": "Ядро tachyon-core остановлено" })
            }
            ("tachyon-core", "set_variant") => {
                let mut candidate = self.state.data.read().await.clone();
                candidate.settings.core_bin_path = crate::platform::paths()
                    .bin_dir
                    .join("tachyon-core")
                    .to_string_lossy()
                    .into_owned();
                let _ = transaction::commit_transaction(&self.state, candidate).await;
                let _ = self.apply_or_reload().await;
                json!({ "ok": true, "component": component, "variant": variant.unwrap_or("tachyon-core"), "message": "Ядро tachyon-core активировано" })
            }
            (comp @ ("tachyon" | "tachyon-core" | "sing_box" | "sing-box"), "backup") => {
                let (src_bin, ver) = if comp == "tachyon" {
                    (
                        crate::snapshots::resolve_tachyon_daemon_bin_path(),
                        crate::store::TACHYON_VERSION.to_string(),
                    )
                } else {
                    (core_bin_path.clone(), core_ver.clone())
                };
                let dd = data_dir.clone();
                let comp_str = comp.to_string();
                match tokio::task::spawn_blocking(move || {
                    crate::snapshots::backup_binary(&dd, &comp_str, &src_bin, &ver)
                })
                .await
                {
                    Ok(Ok(meta)) => json!({
                        "ok": true,
                        "component": component,
                        "action": "backup",
                        "backup_version": meta.version,
                        "sha256": meta.sha256,
                        "size": meta.size,
                        "backed_up_at": meta.backed_up_at,
                        "message": format!("Создана резервная копия '{}' v{}", meta.component, meta.version)
                    }),
                    Ok(Err(e)) => json!({
                        "ok": false,
                        "component": component,
                        "action": "backup",
                        "error": format!("{e}")
                    }),
                    Err(e) => json!({
                        "ok": false,
                        "component": component,
                        "action": "backup",
                        "error": format!("{e}")
                    }),
                }
            }
            (_, "rollback") => {
                if let Some(norm) = crate::snapshots::normalize_backup_component(component)
                    && crate::snapshots::read_backup_meta(&data_dir, norm).is_some()
                {
                    let target_bin = if norm == "tachyon" {
                        crate::snapshots::resolve_tachyon_daemon_bin_path()
                    } else {
                        core_bin_path.clone()
                    };
                    let dd = data_dir.clone();
                    let norm_str = norm.to_string();
                    match tokio::task::spawn_blocking(move || {
                        crate::snapshots::rollback_binary(&dd, &norm_str, &target_bin)
                    })
                    .await
                    {
                        Ok(Ok(meta)) => {
                            if norm == "tachyon-core" {
                                let _ = self.stop().await;
                                let _ = self.start().await;
                                self.refresh_core_version().await;
                            }
                            json!({
                                "ok": true,
                                "component": component,
                                "action": "rollback",
                                "changed": true,
                                "current_version": meta.version,
                                "sha256": meta.sha256,
                                "message": format!("Выполнен откат бинарной версии '{}' к {}", norm, meta.version)
                            })
                        }
                        Ok(Err(e)) => json!({
                            "ok": false,
                            "component": component,
                            "action": "rollback",
                            "error": format!("{e}")
                        }),
                        Err(e) => json!({
                            "ok": false,
                            "component": component,
                            "action": "rollback",
                            "error": format!("{e}")
                        }),
                    }
                } else if let Ok(restored) = transaction::load_known_good(&self.state.lkg_path) {
                    let _ = transaction::commit_transaction_with_source(
                        &self.state,
                        restored,
                        "rollback",
                    )
                    .await;
                    let _ = self.apply_or_reload().await;
                    json!({ "ok": true, "component": component, "action": "rollback", "changed": true, "message": "Выполнен откат к проверенной конфигурации (Last Known Good)" })
                } else {
                    json!({ "ok": false, "component": component, "error": "Резервная копия или снимок Last Known Good не найдены" })
                }
            }
            (_, "check") => {
                let info = self.check_updates().await;
                let disp = crate::updater::component_display_name(component);
                json!({ "ok": true, "component": component, "action": "check", "updates": info, "message": format!("Проверка состояния '{disp}' завершена") })
            }
            (_, "reload" | "restart") => {
                let disp = crate::updater::component_display_name(component);
                let _ = self.apply_or_reload().await;
                json!({ "ok": true, "component": component, "action": action, "message": format!("{disp} перезапущен") })
            }
            _ => {
                let disp = crate::updater::component_display_name(component);
                json!({ "ok": false, "component": component, "action": action, "message": format!("Действие '{action}' для {disp} требует запуска через updater") })
            }
        };

        let ok = res.get("ok").and_then(Value::as_bool).unwrap_or(true);
        let msg = res
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Операция завершена")
            .to_string();
        self.state
            .live
            .write()
            .await
            .complete_job(&job_id, ok, &msg, res.clone());
        json!({
            "ok": ok,
            "job_id": job_id,
            "result": res
        })
    }

    /// Parse or fetch a subscription URL, `happ://` link, proxy URI list, or WireGuard/AmneziaWG `.conf`
    /// and return a rich preview (parsed nodes, country distribution, protocol distribution) for the Connection Wizard.
    pub async fn preview_wizard_input(&self, raw_input: &str) -> Value {
        Box::pin(self.preview_wizard_input_inner(raw_input)).await
    }

    async fn preview_wizard_input_inner(&self, raw_input: &str) -> Value {
        let trimmed = raw_input.trim_start_matches('\u{feff}').trim();
        if trimmed.is_empty() {
            return json!({
                "ok": false,
                "error": "Пустой ввод",
                "accepted": 0,
                "skipped": 0,
                "nodes": [],
                "countries": [],
                "protocols": []
            });
        }
        let mut nodes = Vec::new();
        let mut skipped_count = 0usize;
        let mut seen_node_keys: HashSet<String> = HashSet::new();
        let mut seen_hidden_keys: HashSet<(String, String)> = HashSet::new();
        let mut taken_tags: HashSet<String> = HashSet::new();
        let mut sub_meta = Box::new(crate::store::OutboundSource::default());
        let fallback_proxy_opt = {
            let d = self.state.data.read().await;
            read_service_mixed_port_from_config(&d.settings.core_config_path)
                .or_else(|| {
                    d.sections
                        .iter()
                        .filter(|s| s.enabled && s.mixed_proxy_enabled && s.mixed_proxy_port > 0)
                        .map(|s| s.mixed_proxy_port)
                        .min()
                })
                .map(|p| format!("http://127.0.0.1:{p}"))
        };

        let entry_whole = Self::strip_sub_entry_label(trimmed);
        if !entry_whole.contains('\n') && Self::is_remote_or_wrapper_sub_entry(entry_whole) {
            let mut res = Box::pin(self.try_core_subscription_fetch(
                entry_whole,
                None,
                true,
                None,
                false,
                None,
                &[],
            ))
            .await;
            if let Err(ref first_err) = res
                && let Some(fb_px) = fallback_proxy_opt.as_deref()
                && !is_terminal_subscription_fetch_error(first_err)
            {
                let retry_res = Box::pin(self.try_core_subscription_fetch(
                    entry_whole,
                    None,
                    true,
                    None,
                    false,
                    Some(fb_px),
                    &[],
                ))
                .await;
                if retry_res.is_ok() {
                    res = retry_res;
                }
            }
            if let Ok((core_nodes, stubs, core_meta, _)) = res {
                skipped_count += stubs;
                skipped_count += Self::append_deduped_subscription_nodes_with_stats(
                    core_nodes,
                    &mut nodes,
                    &mut seen_node_keys,
                    &mut seen_hidden_keys,
                    &mut taken_tags,
                );
                merge_sub_source_metadata(&mut sub_meta, &core_meta);
            }
        } else if let Ok((core_nodes, stubs, core_meta)) =
            Box::pin(self.try_core_subscription_parse(trimmed.as_bytes(), "", None, None)).await
        {
            skipped_count += stubs;
            skipped_count += Self::append_deduped_subscription_nodes_with_stats(
                core_nodes,
                &mut nodes,
                &mut seen_node_keys,
                &mut seen_hidden_keys,
                &mut taken_tags,
            );
            merge_sub_source_metadata(&mut sub_meta, &core_meta);
        } else {
            let (fallback_nodes, _stubs, parse_skipped) =
                Self::parse_subscription_payload_with_full_stats(trimmed);
            skipped_count += parse_skipped;
            skipped_count += Self::append_deduped_subscription_nodes_with_stats(
                fallback_nodes,
                &mut nodes,
                &mut seen_node_keys,
                &mut seen_hidden_keys,
                &mut taken_tags,
            );
        }

        if nodes.is_empty() && trimmed.contains('\n') {
            skipped_count = 0;
            for line in trimmed.lines() {
                let entry = Self::strip_sub_entry_label(line);
                if entry.is_empty() || entry.starts_with('#') || entry.starts_with("//") {
                    continue;
                }
                let fetched_nodes = if Self::is_remote_or_wrapper_sub_entry(entry) {
                    let mut res = Box::pin(self.try_core_subscription_fetch(
                        entry,
                        None,
                        true,
                        None,
                        false,
                        None,
                        &[],
                    ))
                    .await;
                    if let Err(ref first_err) = res
                        && let Some(fb_px) = fallback_proxy_opt.as_deref()
                        && !is_terminal_subscription_fetch_error(first_err)
                    {
                        let retry_res = Box::pin(self.try_core_subscription_fetch(
                            entry,
                            None,
                            true,
                            None,
                            false,
                            Some(fb_px),
                            &[],
                        ))
                        .await;
                        if retry_res.is_ok() {
                            res = retry_res;
                        }
                    }
                    match res {
                        Ok((core_nodes, stubs, core_meta, _)) => {
                            skipped_count += stubs;
                            merge_sub_source_metadata(&mut sub_meta, &core_meta);
                            core_nodes
                        }
                        Err(_) => {
                            skipped_count += 1;
                            Vec::new()
                        }
                    }
                } else if let Ok((core_nodes, stubs, core_meta)) =
                    Box::pin(self.try_core_subscription_parse(entry.as_bytes(), "", None, None))
                        .await
                {
                    skipped_count += stubs;
                    merge_sub_source_metadata(&mut sub_meta, &core_meta);
                    core_nodes
                } else {
                    let (fallback_nodes, _stubs, parse_skipped) =
                        Self::parse_subscription_payload_with_full_stats(entry);
                    if fallback_nodes.is_empty() {
                        skipped_count += parse_skipped.max(1);
                    } else {
                        skipped_count += parse_skipped;
                    }
                    fallback_nodes
                };
                skipped_count += Self::append_deduped_subscription_nodes_with_stats(
                    fetched_nodes,
                    &mut nodes,
                    &mut seen_node_keys,
                    &mut seen_hidden_keys,
                    &mut taken_tags,
                );
            }
        }

        let mut country_counts: HashMap<String, usize> = HashMap::new();
        let mut proto_counts: HashMap<String, usize> = HashMap::new();
        for n in &nodes {
            let cc = if n.country.trim().is_empty() {
                "UN".to_string()
            } else {
                n.country.to_uppercase()
            };
            *country_counts.entry(cc).or_insert(0) += 1;
            let pr = if n.protocol.trim().is_empty() {
                "vless".to_string()
            } else {
                n.protocol.to_lowercase()
            };
            *proto_counts.entry(pr).or_insert(0) += 1;
        }
        let mut countries: Vec<Value> = country_counts
            .into_iter()
            .map(|(code, count)| json!({ "code": code, "count": count }))
            .collect();
        countries.sort_by(|a, b| {
            b.get("count")
                .and_then(Value::as_u64)
                .cmp(&a.get("count").and_then(Value::as_u64))
        });
        let mut protocols: Vec<Value> = proto_counts
            .into_iter()
            .map(|(proto, count)| json!({ "proto": proto, "count": count }))
            .collect();
        protocols.sort_by(|a, b| {
            b.get("count")
                .and_then(Value::as_u64)
                .cmp(&a.get("count").and_then(Value::as_u64))
        });

        json!({
            "ok": !nodes.is_empty(),
            "total": nodes.len(),
            "accepted": nodes.len(),
            "skipped": skipped_count,
            "title": sub_meta.sub_title,
            "upload_bytes": sub_meta.sub_upload_bytes,
            "download_bytes": sub_meta.sub_download_bytes,
            "total_bytes": sub_meta.sub_total_bytes,
            "expire_unix": sub_meta.sub_expire_unix,
            "countries": countries,
            "protocols": protocols,
            "nodes": nodes
        })
    }

    /// Background Autonomous Watchdog, Reconciler, Telemetry Poller, and LKG Observer loop.
    pub fn spawn_background_loop(self: &Arc<Self>) {
        let mgr = Arc::clone(self);
        tokio::spawn(async move {
            let mut tick_count = 0u64;
            let mut interval = telemetry_poll_interval();
            // Consume the immediate first tick so `tick_count = 1` runs after one full period
            // rather than duplicating the startup `poll_telemetry_and_reconcile(0)` call.
            interval.tick().await;
            loop {
                interval.tick().await;
                tick_count = tick_count.wrapping_add(1);
                mgr.poll_telemetry_and_reconcile_boxed(tick_count).await;
                if tick_count == 5 || tick_count.is_multiple_of(100) {
                    let sub_mgr = Arc::clone(&mgr);
                    tokio::spawn(async move {
                        let _ = sub_mgr.refresh_due_subscriptions(None).await;
                    });
                }
                if tick_count == 8 || tick_count.is_multiple_of(100) {
                    let list_mgr = Arc::clone(&mgr);
                    tokio::spawn(async move {
                        let _ = crate::diagnostics::tick_list_updates_if_due(&list_mgr).await;
                    });
                }
                if tick_count == 10 || tick_count.is_multiple_of(200) {
                    let upd_mgr = Arc::clone(&mgr);
                    tokio::spawn(async move {
                        crate::updater::maybe_run_auto_update_tick(&upd_mgr).await;
                    });
                }
                #[cfg(feature = "warp-auto")]
                // Lightweight in-memory /tachyon/health check every 60s (20 × 3s tick);
                // scheduled full rescans still honor each source's configured interval_mins.
                if tick_count == 12 || tick_count.is_multiple_of(20) {
                    let warp_mgr = Arc::clone(&mgr);
                    tokio::spawn(async move {
                        crate::warp_auto::tick_due_warp_auto_sources(&warp_mgr).await;
                    });
                }
                #[cfg(feature = "server-inbounds")]
                if tick_count.is_multiple_of(12) {
                    let cli_mgr = Arc::clone(&mgr);
                    tokio::spawn(async move {
                        cli_mgr.reconcile_active_inbound_clients_tick().await;
                    });
                }
                if tick_count.is_multiple_of(12) {
                    let qos_mgr = Arc::clone(&mgr);
                    tokio::spawn(async move {
                        qos_mgr.reconcile_expired_device_qos_tick().await;
                    });
                }
            }
        });
    }

    #[cfg(feature = "server-inbounds")]
    async fn reconcile_active_inbound_clients_tick(&self) {
        use std::sync::Mutex;
        use std::sync::OnceLock;
        static LAST_CLIENTS_FP: OnceLock<Mutex<Option<String>>> = OnceLock::new();

        if self.is_manually_stopped() || !self.state.live.read().await.core_running {
            return;
        }
        let fp = {
            let d = self.state.data.read().await;
            let mut parts: Vec<String> = Vec::new();
            for srv in d.servers.iter().filter(|s| s.enabled) {
                let mut ids: Vec<String> = crate::config_gen::active_inbound_clients(srv)
                    .into_iter()
                    .map(|c| c.id.clone())
                    .collect();
                ids.sort();
                parts.push(format!(
                    "{}:{}:{}",
                    srv.id,
                    srv.clients_managed,
                    ids.join(",")
                ));
            }
            parts.sort();
            parts.join("|")
        };
        let lock = LAST_CLIENTS_FP.get_or_init(|| Mutex::new(None));
        let changed = {
            let Ok(mut guard) = lock.lock() else {
                return;
            };
            match guard.as_ref() {
                None => {
                    *guard = Some(fp);
                    false
                }
                Some(prev) if prev == &fp => false,
                Some(_) => {
                    *guard = Some(fp);
                    true
                }
            }
        };
        if changed {
            let _ = self.apply_or_reload().await;
        }
    }

    async fn reconcile_expired_device_qos_tick(&self) {
        let now_unix = crate::store::unix_now_secs();
        let (expired_ips, snapshot_opt) = {
            let mut d = self.state.data.write().await;
            let mut expired = Vec::new();
            for (ip, meta) in &mut d.device_registry {
                if meta.qos_profile.eq_ignore_ascii_case("boost")
                    && meta.qos_boost_until > 0
                    && meta.qos_boost_until <= now_unix
                {
                    let restored = meta.qos_base_profile.trim().to_ascii_lowercase();
                    meta.qos_profile = if !restored.is_empty()
                        && restored != "boost"
                        && matches!(restored.as_str(), "normal" | "gaming" | "bulk")
                    {
                        restored
                    } else {
                        "normal".to_string()
                    };
                    meta.qos_base_profile.clear();
                    meta.qos_boost_until = 0;
                    meta.qos_boost_duration_mins = 0;
                    expired.push(ip.clone());
                }
            }
            if expired.is_empty() {
                (expired, None)
            } else {
                let _ = self.state.save_locked(&d);
                (expired, Some(d.clone()))
            }
        };
        if let Some(snapshot) = snapshot_opt {
            crate::net_stack::apply_device_qos_stack(&snapshot).await;
            let msg = format!("Device QoS boost expired for: {}", expired_ips.join(", "));
            self.state
                .live
                .write()
                .await
                .push_event("info", "qos", &msg);
        }
    }

    fn build_connections_sample_from_raw(
        raw_res: anyhow::Result<String>,
        prev: &mut Option<TrafficSampleBaseline>,
        pid_opt: Option<u32>,
        sampled_at: TokioInstant,
    ) -> ConnectionsSample {
        match raw_res {
            Ok(raw_conns) => match try_parse_connections_summary_json(&raw_conns) {
                Ok((total_up, total_down, active_conns)) => {
                    let (up_bps, down_bps) = if let Some(base) = prev.as_ref()
                        && base.pid == pid_opt
                    {
                        let elapsed = sampled_at.saturating_duration_since(base.sampled_at);
                        (
                            compute_rate_bps(base.total_up, total_up, elapsed),
                            compute_rate_bps(base.total_down, total_down, elapsed),
                        )
                    } else {
                        (0, 0)
                    };
                    *prev = Some(TrafficSampleBaseline {
                        pid: pid_opt,
                        total_up,
                        total_down,
                        sampled_at,
                    });
                    ConnectionsSample::PollOk {
                        total_up,
                        total_down,
                        active_conns,
                        up_bps,
                        down_bps,
                    }
                }
                Err(_) => ConnectionsSample::PollErr,
            },
            Err(_) => ConnectionsSample::PollErr,
        }
    }

    fn apply_connections_sample(
        live: &mut crate::store::LiveTelemetry,
        sample: ConnectionsSample,
        pid_changed: bool,
    ) -> (u64, u64) {
        match sample {
            ConnectionsSample::Stopped => {
                live.core_identity = None;
                live.total_up_bps = 0;
                live.total_down_bps = 0;
                live.total_up_bytes = 0;
                live.total_down_bytes = 0;
                live.active_connections = 0;
                for dev in &mut live.lan_devices {
                    dev.upload_bps = 0;
                    dev.download_bps = 0;
                    dev.active_sessions = 0;
                }
                (0, 0)
            }
            ConnectionsSample::PollOk {
                total_up,
                total_down,
                active_conns,
                up_bps,
                down_bps,
            } => {
                live.total_up_bps = up_bps;
                live.total_down_bps = down_bps;
                live.total_up_bytes = total_up;
                live.total_down_bytes = total_down;
                live.active_connections = active_conns;
                (up_bps, down_bps)
            }
            ConnectionsSample::PollErr => {
                if pid_changed {
                    live.total_up_bytes = 0;
                    live.total_down_bytes = 0;
                }
                live.total_up_bps = 0;
                live.total_down_bps = 0;
                live.active_connections = 0;
                for dev in &mut live.lan_devices {
                    dev.upload_bps = 0;
                    dev.download_bps = 0;
                    if pid_changed {
                        dev.active_sessions = 0;
                    }
                }
                (0, 0)
            }
            ConnectionsSample::IdleSkipped => {
                if pid_changed {
                    live.total_up_bytes = 0;
                    live.total_down_bytes = 0;
                    live.active_connections = 0;
                }
                live.total_up_bps = 0;
                live.total_down_bps = 0;
                for dev in &mut live.lan_devices {
                    dev.upload_bps = 0;
                    dev.download_bps = 0;
                    if pid_changed {
                        dev.active_sessions = 0;
                    }
                }
                (0, 0)
            }
            ConnectionsSample::BusySkipped {
                preserve_recent_bps,
            } => {
                if pid_changed {
                    live.total_up_bytes = 0;
                    live.total_down_bytes = 0;
                    live.active_connections = 0;
                }
                if !preserve_recent_bps {
                    live.total_up_bps = 0;
                    live.total_down_bps = 0;
                    for dev in &mut live.lan_devices {
                        dev.upload_bps = 0;
                        dev.download_bps = 0;
                        if pid_changed {
                            dev.active_sessions = 0;
                        }
                    }
                }
                (live.total_up_bps, live.total_down_bps)
            }
        }
    }

    pub async fn poll_telemetry_and_reconcile(&self, tick_count: u64) {
        Box::pin(self.poll_telemetry_and_reconcile_inner(tick_count)).await
    }

    async fn poll_telemetry_and_reconcile_inner(&self, tick_count: u64) {
        let now = unix_now_secs();
        let mut core_alive = false;
        let mut pid_opt = None;
        let mut uptime_secs = 0u64;

        {
            let mut guard = self.proc.lock().await;
            if let Some((child, started_at)) = guard.as_mut() {
                if let Ok(None) = child.try_wait() {
                    core_alive = true;
                    pid_opt = child.id();
                    uptime_secs = started_at.elapsed().as_secs();
                } else {
                    *guard = None;
                }
            }
        }
        if core_alive
            && let Some(ref id) = self.state.live.read().await.core_identity
            && !sys_info::verify_process_identity(id)
        {
            core_alive = false;
            pid_opt = None;
            uptime_secs = 0;
        }
        if !core_alive
            && let Some((ext_pid, ext_uptime)) =
                sys_info::find_running_process_by_name("tachyon-core")
        {
            core_alive = true;
            pid_opt = Some(ext_pid);
            uptime_secs = ext_uptime;
            let mut live = self.state.live.write().await;
            if live.core_identity.as_ref().map(|i| i.pid) != Some(ext_pid) {
                live.core_identity = sys_info::capture_process_identity(ext_pid);
            }
        }

        let (watchdog_on, proxy_mode, lite_mode) = {
            let d = self.state.data.read().await;
            (
                d.settings.enable_watchdog,
                d.settings.proxy_mode.clone(),
                d.settings.lite_mode,
            )
        };
        let prev_core_pid = self.state.live.read().await.core_pid;
        let pid_changed = prev_core_pid.is_some() && prev_core_pid != pid_opt;
        let data_plane_busy = sys_info::is_lite_data_plane_busy(lite_mode);
        let telemetry_active = self
            .state
            .is_telemetry_active(crate::store::unix_now_u64(), TELEMETRY_ACTIVE_WINDOW_SECS);

        // Adaptive polling of Clash API `/connections`: skip `:9090` requests when no UI/TG
        // subscriber queried telemetry recently or while a lite-mode data plane is busy.
        let sample = if !core_alive {
            *self.prev_totals.lock().await = None;
            ConnectionsSample::Stopped
        } else if !telemetry_active {
            *self.prev_totals.lock().await = None;
            ConnectionsSample::IdleSkipped
        } else if data_plane_busy {
            let now_mono = TokioInstant::now();
            let mut prev = self.prev_totals.lock().await;
            let preserve_recent_bps = !pid_changed
                && prev.as_ref().is_some_and(|base| {
                    base.pid == pid_opt
                        && now_mono.saturating_duration_since(base.sampled_at)
                            <= Duration::from_secs(TELEMETRY_ACTIVE_WINDOW_SECS)
                });
            if !preserve_recent_bps {
                *prev = None;
            }
            ConnectionsSample::BusySkipped {
                preserve_recent_bps,
            }
        } else {
            if pid_changed {
                *self.prev_totals.lock().await = None;
            }
            let raw_res = self.clash_request_raw("GET", "/connections", None).await;
            let sampled_at = TokioInstant::now();
            let mut prev = self.prev_totals.lock().await;
            Self::build_connections_sample_from_raw(raw_res, &mut prev, pid_opt, sampled_at)
        };

        let rss_bytes = pid_opt.map(sys_info::process_rss_bytes).unwrap_or(0);

        // Update LiveTelemetry and LKG 180s observation window
        let mut promote_lkg = false;
        let mut promoted_rev_id = String::new();
        {
            let mut live = self.state.live.write().await;
            live.core_running = core_alive;
            live.core_pid = pid_opt;
            live.core_uptime_secs = uptime_secs;
            live.core_rss_bytes = rss_bytes;

            let (pt_up_bps, pt_down_bps) =
                Self::apply_connections_sample(&mut live, sample, pid_changed);

            if live.throughput_history.len() >= MAX_THROUGHPUT_POINTS {
                live.throughput_history.remove(0);
            }
            live.throughput_history.push((now, pt_up_bps, pt_down_bps));

            if live.throughput.len() >= MAX_THROUGHPUT_POINTS {
                live.throughput.remove(0);
            }
            live.throughput.push(ThroughputSample {
                ts: now,
                rx_bps: pt_down_bps,
                tx_bps: pt_up_bps,
            });

            if should_tick_lkg_promotion(&live, core_alive, self.is_manually_stopped()) {
                live.lkg_remaining_secs = live.lkg_remaining_secs.saturating_sub(3);
                if live.lkg_remaining_secs == 0 {
                    live.lkg_observing = false;
                    promote_lkg = true;
                    promoted_rev_id = live.active_revision_id.clone();
                }
            }
        }

        if promote_lkg {
            let promoted_ok = {
                let d = self.state.data.read().await;
                transaction::promote_to_known_good(&self.state.lkg_path, &d).is_ok()
            };
            if promoted_ok {
                #[cfg(feature = "config-history")]
                {
                    let target_opt = if promoted_rev_id.trim().is_empty() {
                        None
                    } else {
                        Some(promoted_rev_id.as_str())
                    };
                    let _ = crate::config_history::mark_revision_status(
                        target_opt,
                        "working",
                        "Проверен и подтверждён (LKG)",
                    );
                }
                #[cfg(not(feature = "config-history"))]
                let _ = &promoted_rev_id;
                let mut live = self.state.live.write().await;
                live.last_auto_rollback_reason.clear();
                live.last_auto_rollback_ts = 0;
                live.push_event(
                    "info",
                    "known_good",
                    "Promoted stable configuration to Last Known Good snapshot",
                );
            }
        }

        // Every 5 ticks (15s), run Reconciler checks (`nftables` drift & adaptive LAN devices refresh via `/tachyon/devices`)
        if tick_count.is_multiple_of(5) {
            let nft_ok = Self::check_nft_table_active_boxed(&proxy_mode).await;

            let devices_opt = if telemetry_active && !data_plane_busy {
                let mut devices = sys_info::discover_lan_devices_async().await;
                let default_lan_iface = crate::platform::detect_default_lan_iface();
                if core_alive
                    && let Ok(core_devs) = self.clash_request("GET", "/tachyon/devices", None).await
                    && let Some(arr) = core_devs.get("devices").and_then(Value::as_array)
                {
                    for cd in arr {
                        let Some(ip) = cd.get("ip").and_then(Value::as_str) else {
                            continue;
                        };
                        let existing = if let Some(d) = devices.iter_mut().find(|x| x.ip == ip) {
                            d
                        } else {
                            let mac = cd
                                .get("mac")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_ascii_uppercase();
                            let vendor = sys_info::lookup_mac_vendor(&mac);
                            devices.push(sys_info::LanDevice {
                                ip: ip.to_string(),
                                mac,
                                hostname: cd
                                    .get("hostname")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string(),
                                vendor,
                                interface: cd
                                    .get("interface")
                                    .and_then(Value::as_str)
                                    .unwrap_or(default_lan_iface.as_str())
                                    .to_string(),
                                reachable: cd
                                    .get("reachable")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(true),
                                ..Default::default()
                            });
                            devices.last_mut().unwrap()
                        };
                        existing.upload_bytes =
                            cd.get("upload").and_then(Value::as_u64).unwrap_or(0);
                        existing.download_bytes =
                            cd.get("download").and_then(Value::as_u64).unwrap_or(0);
                        existing.proxied_upload = cd
                            .get("proxied_upload")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        existing.proxied_download = cd
                            .get("proxied_download")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        existing.direct_upload =
                            cd.get("direct_upload").and_then(Value::as_u64).unwrap_or(0);
                        existing.direct_download = cd
                            .get("direct_download")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        existing.upload_bps =
                            cd.get("upload_bps").and_then(Value::as_u64).unwrap_or(0);
                        existing.download_bps =
                            cd.get("download_bps").and_then(Value::as_u64).unwrap_or(0);
                        existing.limit_up_bps =
                            cd.get("limit_up_bps").and_then(Value::as_u64).unwrap_or(0);
                        existing.limit_down_bps = cd
                            .get("limit_down_bps")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        existing.active_sessions =
                            cd.get("connections").and_then(Value::as_u64).unwrap_or(0) as usize;
                    }
                }

                let d = self.state.data.read().await;
                sys_info::merge_configured_offline_devices(&mut devices, &d);
                Some(devices)
            } else {
                None
            };

            {
                let mut live = self.state.live.write().await;
                live.nft_table_active = nft_ok;
                if let Some(devices) = devices_opt {
                    live.lan_devices = devices;
                }
            }
            if !core_alive && prev_core_pid.is_some() && !self.is_manually_stopped() {
                self.hold_kill_switch_boxed().await;
            }
            crate::watchdog::check_and_repair_nft_drift_boxed(
                &self.state,
                watchdog_on && !self.is_manually_stopped(),
                core_alive,
                &proxy_mode,
                nft_ok,
            )
            .await;
            crate::watchdog::run_watchdog_tick_boxed(self, core_alive, tick_count).await;
            if core_alive && uptime_secs >= 60 {
                self.boot_recovery_attempts.store(0, Ordering::Release);
            } else if crate::ubus_bridge::is_daemon_mode()
                && !watchdog_on
                && !core_alive
                && !self.is_manually_stopped()
            {
                let bin_path = self.resolve_bin_path().await;
                if Path::new(&bin_path).exists() {
                    let attempts = self.boot_recovery_attempts.load(Ordering::Acquire);
                    let now_u64 = crate::store::unix_now_u64();
                    let last_try = self.last_boot_recovery_ts.load(Ordering::Acquire);
                    if attempts < 5 && now_u64.saturating_sub(last_try) >= 30 {
                        self.last_boot_recovery_ts.store(now_u64, Ordering::Release);
                        self.boot_recovery_attempts
                            .store(attempts.saturating_add(1), Ordering::Release);
                        self.state.live.write().await.push_event(
                            "warn",
                            "core_mgr",
                            &format!(
                                "tachyon-core не запущен; попытка автовосстановления {}/5",
                                attempts + 1
                            ),
                        );
                        let _ = self.start_boxed().await;
                    }
                }
            }
            if watchdog_on
                && !self.is_manually_stopped()
                && core_alive
                && tick_count.is_multiple_of(20)
            {
                let wan6 = crate::store::probe_wan6_runtime_state();
                let drifted_state = {
                    let store_guard = self.state.data.read().await;
                    let ipv6_state = crate::store::resolve_effective_ipv6_state(
                        &store_guard.settings,
                        wan6.wan6_available,
                    );
                    let cfg_path =
                        Self::effective_core_config_path_for(&self.state, &store_guard.settings);
                    if !Self::core_config_ipv6_matches(&cfg_path, &store_guard, ipv6_state) {
                        Some(ipv6_state)
                    } else {
                        None
                    }
                };
                if let Some(ipv6_state) = drifted_state {
                    let now_u64 = crate::store::unix_now_u64();
                    let last_sync = self.last_ipv6_resync_ts.load(Ordering::Acquire);
                    if now_u64.saturating_sub(last_sync) >= 120 {
                        self.last_ipv6_resync_ts.store(now_u64, Ordering::Release);
                        self.state.live.write().await.push_event(
                            "warn",
                            "watchdog",
                            &format!(
                                "FakeIPv6 runtime config drifted from {} state; reloading",
                                ipv6_state.as_str()
                            ),
                        );
                        let _ = self.apply_or_reload_boxed().await;
                    }
                }
            }
        }
    }

    #[inline(never)]
    fn apply_or_reload_boxed(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send + '_>> {
        Box::pin(self.apply_or_reload())
    }

    #[inline(never)]
    fn hold_kill_switch_boxed(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + '_>> {
        Box::pin(async move {
            let d_snap = self.state.data.read().await.clone();
            let _ = net_stack::hold_kill_switch(&d_snap).await;
        })
    }

    #[inline(never)]
    fn check_nft_table_active_boxed<'a>(
        proxy_mode: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + 'a>> {
        Box::pin(net_stack::check_nft_table_active_for_mode(proxy_mode))
    }

    #[inline(never)]
    pub fn poll_telemetry_and_reconcile_boxed(
        &self,
        tick_count: u64,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + '_>> {
        Box::pin(self.poll_telemetry_and_reconcile_inner(tick_count))
    }
}

fn encode_query_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Build an awaited future inside this helper's own frame. Debug builds keep a
/// permanent stack slot for every temporary of the calling poll frame, so a
/// direct `.await` of the subscription/CLASH sub-futures would add ~210 KB to
/// `refresh_subscription_source` — more than the 512 KB stacks CI test threads
/// get via `RUST_MIN_STACK=524288`.
fn boxed_fut<F, Fut>(make: F) -> std::pin::Pin<Box<Fut>>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future,
{
    Box::pin(make())
}

fn merge_sub_source_metadata(
    dst: &mut crate::store::OutboundSource,
    meta: &crate::store::OutboundSource,
) {
    if !meta.sub_title.trim().is_empty() {
        dst.sub_title = meta.sub_title.clone();
    }
    if !meta.sub_support_url.trim().is_empty() {
        dst.sub_support_url = meta.sub_support_url.clone();
    }
    if !meta.sub_web_page_url.trim().is_empty() {
        dst.sub_web_page_url = meta.sub_web_page_url.clone();
    }
    if !meta.sub_announce.trim().is_empty() {
        dst.sub_announce = meta.sub_announce.clone();
    }
    if meta.sub_upload_bytes > 0 {
        dst.sub_upload_bytes = meta.sub_upload_bytes;
    }
    if meta.sub_download_bytes > 0 {
        dst.sub_download_bytes = meta.sub_download_bytes;
    }
    if meta.sub_total_bytes > 0 {
        dst.sub_total_bytes = meta.sub_total_bytes;
    }
    if meta.sub_expire_unix > 0 {
        dst.sub_expire_unix = meta.sub_expire_unix;
    }
    if dst.subscription_update_interval.trim().is_empty()
        && !meta.subscription_update_interval.trim().is_empty()
    {
        dst.subscription_update_interval = meta.subscription_update_interval.clone();
    }
}

/// Apply freshly fetched subscription metadata onto `dst` after a refresh attempt.
/// On success, replaces provider-driven metadata (including resetting `sub_expire_unix` and
/// traffic quota counters to `0` when the provider omits `subscription-userinfo` on HTTP 200).
/// On failure (`refresh_succeeded == false`), keeps previous cached metadata intact.
fn apply_refreshed_sub_metadata(
    dst: &mut crate::store::OutboundSource,
    fresh_meta: &crate::store::OutboundSource,
    refresh_succeeded: bool,
) {
    if !refresh_succeeded {
        return;
    }
    dst.sub_title = fresh_meta.sub_title.clone();
    dst.sub_support_url = fresh_meta.sub_support_url.clone();
    dst.sub_web_page_url = fresh_meta.sub_web_page_url.clone();
    dst.sub_announce = fresh_meta.sub_announce.clone();
    dst.sub_upload_bytes = fresh_meta.sub_upload_bytes;
    dst.sub_download_bytes = fresh_meta.sub_download_bytes;
    dst.sub_total_bytes = fresh_meta.sub_total_bytes;
    dst.sub_expire_unix = fresh_meta.sub_expire_unix.max(0);
    if dst.subscription_update_interval.trim().is_empty()
        && !fresh_meta.subscription_update_interval.trim().is_empty()
    {
        dst.subscription_update_interval = fresh_meta.subscription_update_interval.clone();
    }
}

pub(crate) struct CurlFetchResult {
    pub status_code: u16,
    pub raw: Vec<u8>,
}

pub(crate) struct CurlFetchError {
    #[allow(dead_code)]
    pub exit_code: Option<i32>,
    pub message: String,
}

fn decode_base64_flex_bytes(input: &str) -> Option<Vec<u8>> {
    let mut normalized = String::with_capacity(input.len());
    for ch in input.chars() {
        if ch.is_ascii_whitespace() || ch == '=' {
            continue;
        }
        match ch {
            '-' => normalized.push('+'),
            '_' => normalized.push('/'),
            c if c.is_ascii_alphanumeric() || c == '+' || c == '/' => normalized.push(c),
            _ => return None,
        }
    }
    if normalized.is_empty() || normalized.len() % 4 == 1 {
        return None;
    }
    while !normalized.len().is_multiple_of(4) {
        normalized.push('=');
    }
    B64_STD.decode(&normalized).ok()
}

fn decode_text_lossy_with_bom(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let u16s: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let u16s: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_be_bytes(*c))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8_lossy(body).into_owned()
}

fn strip_subscription_comment_wrapper(raw: &str) -> &str {
    let mut s = raw.trim_start_matches('\u{feff}').trim();
    for _ in 0..64 {
        if let Some(nl) = s.find('\n') {
            let line = s[..nl].trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
                s = s[nl + 1..].trim_start();
                continue;
            }
        }
        break;
    }
    for _ in 0..32 {
        if let Some(nl) = s.rfind('\n') {
            let line = s[nl + 1..].trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
                s = s[..nl].trim_end();
                continue;
            }
        }
        break;
    }
    s.trim()
}

fn looks_like_wireguard_ini_payload(raw: &str) -> bool {
    let mut has_iface = false;
    let mut has_peer = false;
    for line in raw.lines().take(200) {
        let t = line.trim();
        if t.eq_ignore_ascii_case("[interface]") {
            has_iface = true;
        } else if t.eq_ignore_ascii_case("[peer]") {
            has_peer = true;
        }
        if has_iface && has_peer {
            return true;
        }
    }
    false
}

fn extract_http_header_value(headers: &str, name: &str) -> Option<String> {
    for line in headers.lines() {
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case(name)
        {
            let val = v.trim();
            if !val.is_empty() {
                return Some(val.to_string());
            }
        }
    }
    None
}

fn is_terminal_subscription_fetch_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("429")
        || lower.contains("rate limit")
        || lower.contains("device limit")
        || lower.contains("hwid limit")
        || lower.contains("лимит устройств")
        || lower.contains("subscription expired")
        || lower.contains("подписка истекла")
        || lower.contains("тариф истек")
}

pub(crate) fn split_http_response_bytes(raw: &[u8]) -> (String, &[u8], u16) {
    let mut rest = raw;
    let mut last_headers: &[u8] = &[];
    let find_subslice = |hay: &[u8], needle: &[u8]| -> Option<usize> {
        hay.windows(needle.len()).position(|w| w == needle)
    };
    while let Some(pos) = find_subslice(rest, b"\r\n\r\n") {
        let hdr = &rest[..pos];
        if hdr.starts_with(b"HTTP/") {
            last_headers = hdr;
            rest = &rest[pos + 4..];
        } else {
            break;
        }
    }
    if last_headers.is_empty() {
        while let Some(pos) = find_subslice(rest, b"\n\n") {
            let hdr = &rest[..pos];
            if hdr.starts_with(b"HTTP/") {
                last_headers = hdr;
                rest = &rest[pos + 2..];
            } else {
                break;
            }
        }
    }
    let hdr_str = String::from_utf8_lossy(last_headers).into_owned();
    let status_code = hdr_str
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or(0);
    (hdr_str, rest, status_code)
}

async fn send_magic_packet_udp(mac: &str) -> anyhow::Result<()> {
    let mut mac_bytes = [0u8; 6];
    let parts: Vec<&str> = mac.split([':', '-']).collect();
    if parts.len() != 6 {
        anyhow::bail!("Invalid MAC address format: {mac}");
    }
    for (i, part) in parts.iter().enumerate() {
        mac_bytes[i] = u8::from_str_radix(part, 16)?;
    }
    let mut packet = [0xFFu8; 102];
    for i in 0..16 {
        packet[6 + i * 6..6 + (i + 1) * 6].copy_from_slice(&mac_bytes);
    }
    let sock = tokio::net::UdpSocket::bind("0.0.0.0:0").await?;
    sock.set_broadcast(true)?;
    sock.send_to(&packet, "255.255.255.255:9").await?;
    Ok(())
}

fn extract_semver_token(raw: &str) -> Option<String> {
    for tok in raw.split(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '-') {
        let trimmed = tok.trim_start_matches(['v', 'V']);
        let parts: Vec<&str> = trimmed.split('.').collect();
        if parts.len() >= 2
            && parts
                .iter()
                .take(2)
                .all(|p| !p.is_empty() && p.chars().all(|ch| ch.is_ascii_digit()))
        {
            return Some(trimmed.to_string());
        }
    }
    None
}

// Provider IDs are literal object keys, not JSON Pointer path components.
fn subscription_info_for_source<'a>(listing: &'a Value, source_id: &str) -> Option<&'a Value> {
    listing
        .get("providers")?
        .as_object()?
        .get(source_id)?
        .get("subscriptionInfo")
}

// Compare the source inputs captured before network I/O, not the fetched
// metadata or the lossy node-reload fingerprint. This is a source-level
// guard; it does not replace transaction-level concurrency control.
#[derive(Clone)]
struct MergedSubscriptionSourceSnapshot {
    merged_subscription_ids: Vec<String>,
    cached_nodes: Vec<crate::store::ParsedProxyNode>,
}

struct SubscriptionRefreshSnapshot {
    sources: Vec<Box<crate::store::OutboundSource>>,
    merged_sources: HashMap<String, MergedSubscriptionSourceSnapshot>,
    section_proxy_ports: HashMap<String, u16>,
    download_lists_via_proxy: bool,
    download_lists_via_proxy_section: String,
}

/// Copy only the fields used by the subscription fetch and stale-request guard.
/// In particular, cached_nodes is intentionally omitted: merged dependencies
/// carry their own node snapshot, and the selected source cache is read at commit.
fn snapshot_subscription_source_for_refresh(
    src: &crate::store::OutboundSource,
) -> Box<crate::store::OutboundSource> {
    Box::new(crate::store::OutboundSource {
        id: src.id.clone(),
        enabled: src.enabled,
        source_type: src.source_type.clone(),
        subscription_urls: src.subscription_urls.clone(),
        merged_subscription_ids: src.merged_subscription_ids.clone(),
        subscription_update_interval: src.subscription_update_interval.clone(),
        subscription_update_jitter: src.subscription_update_jitter.clone(),
        subscription_engine: src.subscription_engine.clone(),
        subscription_insecure: src.subscription_insecure,
        sub_title: src.sub_title.clone(),
        sub_support_url: src.sub_support_url.clone(),
        sub_web_page_url: src.sub_web_page_url.clone(),
        sub_announce: src.sub_announce.clone(),
        subscription_filter_include_keywords: src.subscription_filter_include_keywords.clone(),
        subscription_filter_exclude_keywords: src.subscription_filter_exclude_keywords.clone(),
        subscription_update_enabled: src.subscription_update_enabled,
        download_via_proxy_enabled: src.download_via_proxy_enabled,
        download_via_proxy_section: src.download_via_proxy_section.clone(),
        auto_user_agent: src.auto_user_agent,
        user_agent: src.user_agent.clone(),
        auto_hwid: src.auto_hwid,
        hwid: src.hwid.clone(),
        custom_device_headers: src.custom_device_headers,
        device_os: src.device_os.clone(),
        ver_os: src.ver_os.clone(),
        device_model: src.device_model.clone(),
        device_locale: src.device_locale.clone(),
        app_version: src.app_version.clone(),
        accept_language: src.accept_language.clone(),
        sub_preferred_user_agent: src.sub_preferred_user_agent.clone(),
        sub_upload_bytes: src.sub_upload_bytes,
        sub_download_bytes: src.sub_download_bytes,
        sub_total_bytes: src.sub_total_bytes,
        sub_expire_unix: src.sub_expire_unix,
        ..Default::default()
    })
}

fn build_subscription_refresh_snapshot(
    store: &crate::store::RouterStoreData,
    source_id: &str,
) -> SubscriptionRefreshSnapshot {
    let target_ids = resolve_subscription_target_ids(store, source_id);
    let sources_by_id: HashMap<&str, &crate::store::OutboundSource> = store
        .outbound_sources
        .iter()
        .map(|src| (src.id.as_str(), src))
        .collect();
    let sources: Vec<Box<crate::store::OutboundSource>> = store
        .outbound_sources
        .iter()
        .filter(|src| {
            src.source_type == "subscription"
                && target_ids.as_ref().is_none_or(|ids| ids.contains(&src.id))
        })
        .map(snapshot_subscription_source_for_refresh)
        .collect();

    let mut pending_dependency_ids = Vec::new();
    for src in &sources {
        let has_entries = src
            .subscription_urls
            .iter()
            .any(|raw| !CoreManager::strip_sub_entry_label(raw).is_empty());
        if !has_entries {
            pending_dependency_ids.extend(src.merged_subscription_ids.iter().cloned());
        }
    }

    let mut visited = HashSet::new();
    let mut merged_sources = HashMap::new();
    while let Some(dep_id) = pending_dependency_ids.pop() {
        if !visited.insert(dep_id.clone()) {
            continue;
        }
        if let Some(dep_src) = sources_by_id.get(dep_id.as_str()) {
            pending_dependency_ids.extend(dep_src.merged_subscription_ids.iter().cloned());
            merged_sources.insert(
                dep_src.id.clone(),
                MergedSubscriptionSourceSnapshot {
                    merged_subscription_ids: dep_src.merged_subscription_ids.clone(),
                    cached_nodes: dep_src.cached_nodes.clone(),
                },
            );
        }
    }

    let section_proxy_ports = store
        .sections
        .iter()
        .filter(|section| {
            section.enabled && section.mixed_proxy_enabled && section.mixed_proxy_port > 0
        })
        .map(|section| (section.id.clone(), section.mixed_proxy_port))
        .collect();

    SubscriptionRefreshSnapshot {
        sources,
        merged_sources,
        section_proxy_ports,
        download_lists_via_proxy: store.settings.download_lists_via_proxy,
        download_lists_via_proxy_section: store.settings.download_lists_via_proxy_section.clone(),
    }
}

fn subscription_request_unchanged(
    original: &crate::store::OutboundSource,
    current: &crate::store::OutboundSource,
) -> bool {
    original.id == current.id
        && original.source_type == current.source_type
        && original.enabled == current.enabled
        && original.subscription_urls == current.subscription_urls
        && original.merged_subscription_ids == current.merged_subscription_ids
        && original.subscription_update_interval == current.subscription_update_interval
        && original.subscription_update_jitter == current.subscription_update_jitter
        && original.subscription_update_enabled == current.subscription_update_enabled
        && original.subscription_engine == current.subscription_engine
        && original.subscription_insecure == current.subscription_insecure
        && original.subscription_filter_include_keywords
            == current.subscription_filter_include_keywords
        && original.subscription_filter_exclude_keywords
            == current.subscription_filter_exclude_keywords
        && original.download_via_proxy_enabled == current.download_via_proxy_enabled
        && original.download_via_proxy_section == current.download_via_proxy_section
        && original.auto_user_agent == current.auto_user_agent
        && original.user_agent == current.user_agent
        && original.sub_preferred_user_agent == current.sub_preferred_user_agent
        && original.auto_hwid == current.auto_hwid
        && original.hwid == current.hwid
        && original.custom_device_headers == current.custom_device_headers
        && original.device_os == current.device_os
        && original.ver_os == current.ver_os
        && original.device_model == current.device_model
        && original.device_locale == current.device_locale
        && original.app_version == current.app_version
        && original.accept_language == current.accept_language
}

/// Strip volatile `tls.reality.short_id` rotation and dynamic traffic/expiry telemetry
/// from node tags before comparing fetched subscription nodes against cached nodes,
/// avoiding pointless core hot-reloads that drop active client connections.
fn canonical_node_fingerprint(node: &crate::store::ParsedProxyNode) -> Value {
    let clean_tag = config_gen::strip_dynamic_server_telemetry(&node.tag);
    let mut obj = node.outbound_json.clone();
    if let Some(map) = obj.as_object_mut() {
        if let Some(raw_t) = map.get("tag").and_then(Value::as_str) {
            let cleaned = config_gen::strip_dynamic_server_telemetry(raw_t);
            map.insert("tag".to_string(), json!(cleaned));
        }
        if let Some(reality) = map
            .get_mut("tls")
            .and_then(|v| v.get_mut("reality"))
            .and_then(Value::as_object_mut)
        {
            reality.remove("short_id");
        }
    }
    json!({
        "tag": clean_tag,
        "protocol": node.protocol,
        "server": node.server,
        "server_port": node.server_port,
        "outbound": obj,
    })
}

fn nodes_materially_equal(
    old_nodes: &[crate::store::ParsedProxyNode],
    new_nodes: &[crate::store::ParsedProxyNode],
) -> bool {
    if old_nodes.len() != new_nodes.len() {
        return false;
    }
    let mut old_fps: Vec<String> = old_nodes
        .iter()
        .map(|n| canonical_node_fingerprint(n).to_string())
        .collect();
    let mut new_fps: Vec<String> = new_nodes
        .iter()
        .map(|n| canonical_node_fingerprint(n).to_string())
        .collect();
    old_fps.sort_unstable();
    new_fps.sort_unstable();
    old_fps == new_fps
}

struct SubFetchResult {
    id: String,
    nodes: Vec<ParsedProxyNode>,
    skipped_count: usize,
    parse_issues: usize,
    failed_entries: usize,
    last_fetch_err: Option<String>,
    updated_src: Box<crate::store::OutboundSource>,
}

struct ApplySubOutcome {
    updated_sources: usize,
    accepted_nodes: usize,
    skipped_nodes: usize,
    persist_needed: bool,
    core_reload_needed: bool,
    applied_source_ids: Vec<String>,
}

enum SubResultDisposition {
    KeepLkgEmpty,
    KeepLkgPartialShrink,
    Accept {
        persist_needed: bool,
        core_reload_needed: bool,
    },
    RecordEmptyNoLkg,
}

fn static_sub_metadata_changed(
    src: &crate::store::OutboundSource,
    updated: &crate::store::OutboundSource,
) -> bool {
    src.sub_title != updated.sub_title
        || src.sub_support_url != updated.sub_support_url
        || src.sub_web_page_url != updated.sub_web_page_url
        || src.sub_announce != updated.sub_announce
        || src.sub_total_bytes != updated.sub_total_bytes
        || src.sub_expire_unix != updated.sub_expire_unix
        || src.sub_preferred_user_agent != updated.sub_preferred_user_agent
        || (src.subscription_update_interval.trim().is_empty()
            && !updated.subscription_update_interval.trim().is_empty())
}

fn evaluate_sub_result_disposition(
    src: &crate::store::OutboundSource,
    res: &SubFetchResult,
) -> SubResultDisposition {
    let prev_count = src.cached_nodes.len();
    let new_count = res.nodes.len();
    let issue_total = res.parse_issues.saturating_add(res.failed_entries);
    let severe_shrink = prev_count >= 3 && new_count.saturating_mul(2) <= prev_count;
    let partial_corrupt_shrink =
        prev_count > 0 && new_count > 0 && issue_total > 0 && severe_shrink;

    if new_count == 0 && prev_count > 0 {
        SubResultDisposition::KeepLkgEmpty
    } else if partial_corrupt_shrink {
        SubResultDisposition::KeepLkgPartialShrink
    } else if new_count > 0 {
        let nodes_changed = !nodes_materially_equal(&src.cached_nodes, &res.nodes);
        let static_meta_changed = static_sub_metadata_changed(src, &res.updated_src);
        let guard_cleared = !src.sub_guard_status.is_empty()
            || !src.sub_guard_reason.is_empty()
            || !src.sub_impacted_sections.is_empty();
        SubResultDisposition::Accept {
            persist_needed: nodes_changed || static_meta_changed || guard_cleared,
            core_reload_needed: nodes_changed,
        }
    } else {
        SubResultDisposition::RecordEmptyNoLkg
    }
}

fn sub_results_need_persist(
    store: &crate::store::RouterStoreData,
    snapshot: &SubscriptionRefreshSnapshot,
    fetched_results: &[SubFetchResult],
) -> bool {
    for res in fetched_results {
        let Some(src) = store
            .outbound_sources
            .iter()
            .find(|s| s.id == res.id && s.source_type == "subscription")
        else {
            continue;
        };
        if !snapshot
            .sources
            .iter()
            .any(|original| subscription_request_unchanged(original.as_ref(), src))
        {
            continue;
        }
        if matches!(
            evaluate_sub_result_disposition(src, res),
            SubResultDisposition::Accept {
                persist_needed: true,
                ..
            }
        ) {
            return true;
        }
    }
    false
}

/// Apply fetched subscription results to `candidate` with conservative LKG shrink/corrupt protection.
#[inline(never)]
fn apply_fetched_sub_results(
    candidate: &mut crate::store::RouterStoreData,
    snapshot: &SubscriptionRefreshSnapshot,
    fetched_results: &[SubFetchResult],
    finish_ts: i64,
) -> ApplySubOutcome {
    let mut outcome = ApplySubOutcome {
        updated_sources: 0,
        accepted_nodes: 0,
        skipped_nodes: 0,
        persist_needed: false,
        core_reload_needed: false,
        applied_source_ids: Vec::new(),
    };

    for res in fetched_results {
        let disposition = {
            let Some(src) = candidate
                .outbound_sources
                .iter()
                .find(|s| s.id == res.id && s.source_type == "subscription")
            else {
                continue;
            };
            if !snapshot
                .sources
                .iter()
                .any(|original| subscription_request_unchanged(original.as_ref(), src))
            {
                continue;
            }
            evaluate_sub_result_disposition(src, res)
        };

        #[cfg(feature = "monitoring-full")]
        let impacted_sections = if matches!(
            disposition,
            SubResultDisposition::KeepLkgEmpty | SubResultDisposition::KeepLkgPartialShrink
        ) {
            crate::ubus_bridge::collect_impacted_sections_for_source(candidate, &res.id)
        } else {
            Vec::new()
        };
        #[cfg(not(feature = "monitoring-full"))]
        let impacted_sections = Vec::new();

        let Some(src) = candidate
            .outbound_sources
            .iter_mut()
            .find(|s| s.id == res.id && s.source_type == "subscription")
        else {
            continue;
        };

        let prev_count = src.cached_nodes.len();
        let new_count = res.nodes.len();
        let issue_total = res.parse_issues.saturating_add(res.failed_entries);

        match disposition {
            SubResultDisposition::KeepLkgEmpty => {
                // Keep both cached LKG nodes and provider metadata intact when refresh yields 0 nodes.
                let reason = format!(
                    "Kept {prev_count} cached LKG nodes: refresh returned 0 usable nodes ({issue_total} parse/fetch issues)"
                );
                src.sub_guard_status = "kept_lkg_empty".to_string();
                src.sub_guard_reason = reason.clone();
                src.sub_impacted_sections = impacted_sections;
                src.sub_last_error = res.last_fetch_err.clone().unwrap_or(reason);
                outcome.skipped_nodes += res.skipped_count;
            }
            SubResultDisposition::KeepLkgPartialShrink => {
                // Keep both cached LKG nodes and provider metadata intact on partial/corrupt shrink.
                let reason = format!(
                    "Kept {prev_count} cached LKG nodes instead of {new_count} partial/corrupt nodes ({issue_total} parse/fetch issues)"
                );
                src.sub_guard_status = "kept_lkg_partial_shrink".to_string();
                src.sub_guard_reason = reason.clone();
                src.sub_impacted_sections = impacted_sections;
                src.sub_last_error = res.last_fetch_err.clone().unwrap_or(reason);
                outcome.skipped_nodes += res.skipped_count;
            }
            SubResultDisposition::Accept {
                persist_needed,
                core_reload_needed,
            } => {
                src.sub_title = res.updated_src.sub_title.clone();
                src.sub_support_url = res.updated_src.sub_support_url.clone();
                src.sub_web_page_url = res.updated_src.sub_web_page_url.clone();
                src.sub_announce = res.updated_src.sub_announce.clone();
                src.sub_upload_bytes = res.updated_src.sub_upload_bytes;
                src.sub_download_bytes = res.updated_src.sub_download_bytes;
                src.sub_total_bytes = res.updated_src.sub_total_bytes;
                src.sub_expire_unix = res.updated_src.sub_expire_unix;
                if src.sub_preferred_user_agent != res.updated_src.sub_preferred_user_agent {
                    src.sub_preferred_user_agent = res.updated_src.sub_preferred_user_agent.clone();
                }
                if src.subscription_update_interval.trim().is_empty()
                    && !res
                        .updated_src
                        .subscription_update_interval
                        .trim()
                        .is_empty()
                {
                    src.subscription_update_interval =
                        res.updated_src.subscription_update_interval.clone();
                }
                if core_reload_needed {
                    outcome.core_reload_needed = true;
                }
                if persist_needed {
                    outcome.persist_needed = true;
                    src.cached_nodes = res.nodes.clone();
                }
                src.last_updated_unix = finish_ts;
                src.sub_last_error.clear();
                src.sub_guard_status.clear();
                src.sub_guard_reason.clear();
                src.sub_impacted_sections.clear();
                outcome.updated_sources += 1;
                outcome.accepted_nodes += res.nodes.len();
                outcome.skipped_nodes += res.skipped_count;
            }
            SubResultDisposition::RecordEmptyNoLkg => {
                src.sub_guard_status.clear();
                src.sub_guard_reason.clear();
                src.sub_impacted_sections.clear();
                src.sub_last_error = res.last_fetch_err.clone().unwrap_or_else(|| {
                    "Не удалось загрузить или разобрать узлы подписки".to_string()
                });
                outcome.skipped_nodes += res.skipped_count;
            }
        }

        outcome.applied_source_ids.push(src.id.clone());
    }

    outcome
}

fn parse_http_url_host_port(url: &str) -> Option<(String, u16)> {
    let trimmed = url.trim();
    let (default_port, after_scheme) = if let Some(rest) = trimmed.strip_prefix("https://") {
        (443u16, rest)
    } else {
        let rest = trimmed.strip_prefix("http://")?;
        (80u16, rest)
    };
    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(after_scheme);
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, hp)| hp)
        .trim();
    if host_port.is_empty() {
        return None;
    }
    if let Some(rest) = host_port.strip_prefix('[') {
        let (ip_part, after_bracket) = rest.split_once(']')?;
        let port = after_bracket
            .strip_prefix(':')
            .and_then(|p| p.parse::<u16>().ok())
            .filter(|p| *p > 0)
            .unwrap_or(default_port);
        return Some((ip_part.trim().to_string(), port));
    }
    if let Some((h, p_str)) = host_port.rsplit_once(':')
        && let Ok(port) = p_str.parse::<u16>()
        && port > 0
    {
        return Some((h.trim().to_string(), port));
    }
    Some((host_port.to_string(), default_port))
}

fn should_tick_lkg_promotion(
    live: &crate::store::LiveTelemetry,
    core_alive: bool,
    manually_stopped: bool,
) -> bool {
    live.lkg_observing
        && core_alive
        && !manually_stopped
        && live.core_fail_streak == 0
        && live.dns_fail_streak == 0
        && !live.safe_minimal_active
        && !live.config_drift
}

fn normalize_bootstrap_dns_addr(raw: &str) -> Option<std::net::SocketAddr> {
    let mut t = raw.trim();
    for pfx in ["udp://", "tcp://"] {
        if let Some(rest) = t.strip_prefix(pfx) {
            t = rest;
        }
    }
    if t.contains("://") || t.is_empty() {
        return None;
    }
    if let Ok(sock) = t.parse::<std::net::SocketAddr>() {
        return Some(sock);
    }
    let ip_str = t.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = ip_str.parse::<std::net::IpAddr>() {
        return Some(std::net::SocketAddr::new(ip, 53));
    }
    None
}

fn collect_section_source_ids(
    candidate: &crate::store::RouterStoreData,
    section_id: &str,
    visited_sections: &mut HashSet<String>,
    out_sources: &mut HashSet<String>,
) {
    if !visited_sections.insert(section_id.to_string()) {
        return;
    }
    let Some(sec) = candidate.sections.iter().find(|s| s.id == section_id) else {
        return;
    };
    for r in &sec.outbound_source_refs {
        let t = r.trim();
        if !t.is_empty() {
            out_sources.insert(t.to_string());
        }
    }
    let mut group_ids: Vec<&str> = Vec::new();
    if !sec.outbound_group_ref.trim().is_empty() {
        group_ids.push(sec.outbound_group_ref.trim());
    }
    for gref in &sec.outbound_group_refs {
        let g = gref.trim();
        if !g.is_empty() {
            group_ids.push(g);
        }
    }
    for gid in group_ids {
        if let Some(grp) = candidate.outbound_groups.iter().find(|g| g.id == gid) {
            for r in grp
                .primary_refs
                .iter()
                .chain(grp.backup_refs.iter())
                .chain(grp.source_refs.iter())
            {
                let t = r.trim();
                if !t.is_empty() {
                    out_sources.insert(t.to_string());
                }
            }
        } else {
            out_sources.insert(gid.to_string());
        }
    }
    for bref in &sec.balancer_refs {
        let bid = bref.trim();
        if let Some(bal) = candidate.balancers.iter().find(|b| b.id == bid) {
            for r in &bal.balancer_pool {
                let t = r.trim();
                if !t.is_empty() {
                    out_sources.insert(t.to_string());
                }
            }
        }
    }
    for sub_sec in &sec.section_refs {
        let sid = sub_sec.trim();
        if !sid.is_empty() {
            collect_section_source_ids(candidate, sid, visited_sections, out_sources);
        }
    }
}

fn resolve_subscription_target_ids(
    candidate: &crate::store::RouterStoreData,
    target: &str,
) -> Option<HashSet<String>> {
    let t = target.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("all") || t == "*" {
        return None;
    }
    if let Some(src) = candidate.outbound_sources.iter().find(|s| s.id == t) {
        let mut ids = HashSet::from([src.id.clone()]);
        for dep in &src.merged_subscription_ids {
            ids.insert(dep.clone());
        }
        return Some(ids);
    }
    if let Some(src_ci) = candidate
        .outbound_sources
        .iter()
        .find(|s| s.id.eq_ignore_ascii_case(t))
    {
        let mut ids = HashSet::from([src_ci.id.clone()]);
        for dep in &src_ci.merged_subscription_ids {
            ids.insert(dep.clone());
        }
        return Some(ids);
    }
    if let Some(sec) = candidate
        .sections
        .iter()
        .find(|s| s.id == t || s.id.eq_ignore_ascii_case(t))
    {
        let mut visited = HashSet::new();
        let mut out = HashSet::new();
        collect_section_source_ids(candidate, &sec.id, &mut visited, &mut out);
        return Some(out);
    }
    Some(HashSet::from([t.to_string()]))
}

fn compute_subscription_jitter_offset(interval_secs: u64, raw_jitter: &str, seed: &str) -> i64 {
    let trimmed = raw_jitter.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed == "0" || trimmed == "0%" {
        return 0;
    }
    let max_jitter = if let Some(pct_str) = trimmed.strip_suffix('%') {
        let pct = pct_str.trim().parse::<u64>().unwrap_or(0).min(50);
        interval_secs.saturating_mul(pct) / 100
    } else if let Some(m) = trimmed.strip_suffix('m') {
        m.trim().parse::<u64>().unwrap_or(0).saturating_mul(60)
    } else if let Some(h) = trimmed.strip_suffix('h') {
        h.trim().parse::<u64>().unwrap_or(0).saturating_mul(3600)
    } else if let Some(s) = trimmed.strip_suffix('s') {
        s.trim().parse::<u64>().unwrap_or(0)
    } else if let Ok(bare) = trimmed.parse::<u64>() {
        if bare <= 50 {
            interval_secs.saturating_mul(bare) / 100
        } else {
            bare
        }
    } else {
        0
    }
    .min(interval_secs / 2);
    if max_jitter == 0 {
        return 0;
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in seed.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let span = max_jitter.saturating_mul(2).saturating_add(1);
    (hash % span) as i64 - max_jitter as i64
}

/// Whether an enabled subscription source is due for its next network check.
/// `last_attempt` is the in-memory timestamp of the previous attempt, which
/// keeps an unchanged body from being fetched again before the interval ends.
fn subscription_source_is_due(
    src: &crate::store::OutboundSource,
    last_attempt: i64,
    now: i64,
) -> bool {
    if !src.enabled
        || src.source_type != "subscription"
        || (src.subscription_urls.is_empty() && src.merged_subscription_ids.is_empty())
        || !src.subscription_update_enabled
    {
        return false;
    }
    let base_interval = parse_subscription_interval_secs(&src.subscription_update_interval);
    let jitter_offset =
        compute_subscription_jitter_offset(base_interval, &src.subscription_update_jitter, &src.id);
    let interval_secs = (base_interval as i64 + jitter_offset).max(300);
    let effective_last = src.last_updated_unix.max(last_attempt);
    if src.cached_nodes.is_empty() {
        effective_last <= 0 || now.saturating_sub(effective_last) >= interval_secs.min(900)
    } else {
        effective_last <= 0 || now.saturating_sub(effective_last) >= interval_secs
    }
}

fn read_inbound_port_from_config(config_path: &str, tag: &str) -> Option<u16> {
    let resolved = CoreManager::candidate_runtime_core_config_paths(config_path)
        .into_iter()
        .find(|p| p.is_file())?;
    let raw = std::fs::read_to_string(&resolved).ok()?;
    let val = crate::yaml_codec::parse_json_or_yaml(&raw)?;
    let inbounds = val
        .get("inbounds")
        .or_else(|| val.get("listeners"))
        .and_then(Value::as_array)?;
    inbounds.iter().find_map(|inb| {
        let item_tag = inb
            .get("tag")
            .or_else(|| inb.get("id"))
            .and_then(Value::as_str);
        if item_tag == Some(tag) {
            inb.get("listen_port")
                .or_else(|| inb.get("port"))
                .and_then(Value::as_u64)
                .and_then(|p| u16::try_from(p).ok())
                .filter(|p| *p > 0)
                .or_else(|| {
                    inb.get("listen")
                        .and_then(Value::as_str)
                        .and_then(|s| s.rsplit_once(':'))
                        .and_then(|(_, p)| p.trim().parse::<u16>().ok())
                        .filter(|p| *p > 0)
                })
        } else {
            None
        }
    })
}

fn read_service_mixed_port_from_config(config_path: &str) -> Option<u16> {
    read_inbound_port_from_config(config_path, "service-mixed-in")
}

fn parse_subscription_interval_secs(raw: &str) -> u64 {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty()
        || matches!(
            trimmed.as_str(),
            "0" | "0s" | "0m" | "0h" | "0d" | "off" | "disabled" | "none" | "never"
        )
    {
        return 6 * 3600;
    }
    let (num_str, mult) = if let Some(n) = trimmed.strip_suffix('d') {
        (n, 86_400u64)
    } else if let Some(n) = trimmed.strip_suffix('h') {
        (n, 3_600u64)
    } else if let Some(n) = trimmed.strip_suffix('m') {
        (n, 60u64)
    } else if let Some(n) = trimmed.strip_suffix('s') {
        (n, 1u64)
    } else {
        let bare = trimmed.parse::<u64>().unwrap_or(6);
        if bare == 0 {
            return 6 * 3600;
        }
        let secs = if bare < 200 {
            bare.saturating_mul(3600)
        } else {
            bare
        };
        return secs.max(300);
    };
    let n = num_str.trim().parse::<u64>().unwrap_or(6);
    if n == 0 {
        return 6 * 3600;
    }
    n.saturating_mul(mult).max(300)
}

pub const DESYNC_DEGRADATION_FAIL_THRESHOLD: u32 = 2;
pub const DESYNC_DEGRADATION_RECOVERY_THRESHOLD: u32 = 2;
pub const DESYNC_DEGRADATION_MIN_BPS: u64 = 16_384;

#[derive(Debug, Clone, Default)]
pub struct NodeDesyncTelemetry {
    pub stall_count: u32,
    pub truncated_responses: u32,
    pub avg_throughput_bps: Option<u64>,
    pub handshake_ok: bool,
}

#[derive(Debug, Clone, Default)]
pub struct PriorityDesyncFailoverState {
    pub consecutive_degraded: HashMap<String, u32>,
    pub consecutive_healthy: HashMap<String, u32>,
    pub on_backup: bool,
    pub last_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriorityFailoverDecision {
    pub from: String,
    pub to: String,
    pub old_level: u32,
    pub new_level: u32,
    pub on_backup: bool,
    pub reason: String,
}

pub fn is_node_desync_degraded(t: &NodeDesyncTelemetry) -> bool {
    if t.stall_count > 0 || t.truncated_responses > 0 {
        return true;
    }
    t.handshake_ok
        && t.avg_throughput_bps
            .is_some_and(|bps| bps < DESYNC_DEGRADATION_MIN_BPS)
}

pub fn parse_desync_telemetry_from_anomalies_and_connections(
    anomalies: Option<&Value>,
    connections: Option<&Value>,
) -> HashMap<String, NodeDesyncTelemetry> {
    let mut map: HashMap<String, NodeDesyncTelemetry> = HashMap::new();

    if let Some(hosts) = anomalies
        .and_then(|v| v.get("hosts"))
        .and_then(Value::as_array)
    {
        for item in hosts {
            let outbound = item
                .get("last_outbound")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if outbound.is_empty() || outbound == "direct" || outbound == "direct-out" {
                continue;
            }
            let err_class = item
                .get("last_err_class")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_lowercase();
            let fails = item.get("fail_count").and_then(Value::as_u64).unwrap_or(0) as u32;
            let explicit_stalls =
                item.get("stall_count").and_then(Value::as_u64).unwrap_or(0) as u32;
            let explicit_trunc = item
                .get("truncated_responses")
                .and_then(Value::as_u64)
                .unwrap_or(0) as u32;

            let entry = map.entry(outbound.to_string()).or_default();
            entry.handshake_ok = true;
            entry.stall_count = entry.stall_count.saturating_add(explicit_stalls);
            entry.truncated_responses = entry.truncated_responses.saturating_add(explicit_trunc);
            if explicit_stalls == 0
                && explicit_trunc == 0
                && fails > 0
                && (err_class.contains("stall")
                    || err_class.contains("timeout")
                    || err_class.contains("reset"))
            {
                entry.stall_count = entry.stall_count.saturating_add(1);
            }
            if explicit_trunc == 0
                && fails > 0
                && (err_class.contains("truncat") || err_class.contains("eof"))
            {
                entry.truncated_responses = entry.truncated_responses.saturating_add(1);
            }
        }
    }

    if let Some(conns) = connections
        .and_then(|v| v.get("connections"))
        .and_then(Value::as_array)
    {
        for conn in conns {
            let Some(outbound) = conn
                .get("chains")
                .and_then(Value::as_array)
                .and_then(|c| c.first())
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let entry = map.entry(outbound.to_string()).or_default();
            entry.handshake_ok = true;
            if let Some(bps) = conn
                .get("speed_bps")
                .or_else(|| conn.get("downloadSpeed"))
                .and_then(Value::as_u64)
            {
                entry.avg_throughput_bps = Some(match entry.avg_throughput_bps {
                    Some(prev) => prev.min(bps),
                    None => bps,
                });
            }
        }
    }

    map
}

pub fn evaluate_priority_with_desync_degradation(
    enabled: bool,
    tiers: &[Vec<String>],
    current_active: &str,
    manual_selected: Option<&str>,
    urltest_healthy: &HashMap<String, bool>,
    telemetry: &HashMap<String, NodeDesyncTelemetry>,
    state: &mut PriorityDesyncFailoverState,
) -> Option<PriorityFailoverDecision> {
    if manual_selected.is_some_and(|m| !m.trim().is_empty()) {
        return None;
    }
    if tiers.is_empty() || current_active.trim().is_empty() {
        return None;
    }

    for tier in tiers {
        for node in tier {
            let ut_ok = urltest_healthy.get(node).copied().unwrap_or(true);
            let desync_bad = enabled && telemetry.get(node).is_some_and(is_node_desync_degraded);
            if desync_bad {
                let c = state.consecutive_degraded.entry(node.clone()).or_insert(0);
                *c = c.saturating_add(1);
                state.consecutive_healthy.insert(node.clone(), 0);
            } else {
                state.consecutive_degraded.insert(node.clone(), 0);
                if ut_ok {
                    let h = state.consecutive_healthy.entry(node.clone()).or_insert(0);
                    *h = h.saturating_add(1);
                } else {
                    state.consecutive_healthy.insert(node.clone(), 0);
                }
            }
        }
    }

    let is_eligible = |node: &str| -> bool {
        let ut_ok = urltest_healthy.get(node).copied().unwrap_or(true);
        let confirmed_desync_bad = enabled
            && state.consecutive_degraded.get(node).copied().unwrap_or(0)
                >= DESYNC_DEGRADATION_FAIL_THRESHOLD;
        ut_ok && !confirmed_desync_bad
    };

    let cur_tier = tiers
        .iter()
        .position(|tier| tier.iter().any(|n| n == current_active));

    let mut chosen: Option<(usize, String)> = None;
    for (t_idx, tier) in tiers.iter().enumerate() {
        if cur_tier == Some(t_idx) && is_eligible(current_active) {
            chosen = Some((t_idx, current_active.to_string()));
            break;
        }
        if let Some(first_ok) = tier.iter().find(|n| is_eligible(n)) {
            chosen = Some((t_idx, first_ok.clone()));
            break;
        }
    }

    let (best_tier, best_node) = chosen?;
    if best_node == current_active {
        state.on_backup = cur_tier.is_some_and(|t| t > 0);
        return None;
    }

    let cur_eligible = is_eligible(current_active);
    if let Some(ct) = cur_tier
        && best_tier < ct
        && cur_eligible
    {
        let healthy_streak = state
            .consecutive_healthy
            .get(&best_node)
            .copied()
            .unwrap_or(0);
        if healthy_streak < DESYNC_DEGRADATION_RECOVERY_THRESHOLD {
            return None;
        }
    }

    let cur_ut_ok = urltest_healthy.get(current_active).copied().unwrap_or(true);
    let cur_desync_bad = enabled
        && state
            .consecutive_degraded
            .get(current_active)
            .copied()
            .unwrap_or(0)
            >= DESYNC_DEGRADATION_FAIL_THRESHOLD;

    let reason = if cur_tier.is_some_and(|ct| best_tier > ct) {
        if cur_ut_ok && cur_desync_bad {
            "desync_degradation".to_string()
        } else {
            "failover".to_string()
        }
    } else if cur_tier.is_some_and(|ct| best_tier < ct) {
        "higher_priority_eligible".to_string()
    } else {
        "failover".to_string()
    };

    let on_backup = best_tier > 0;
    state.on_backup = on_backup;
    state.last_reason = Some(reason.clone());
    let old_level = cur_tier.map_or(1, |t| (t + 1) as u32);
    let new_level = (best_tier + 1) as u32;

    Some(PriorityFailoverDecision {
        from: current_active.to_string(),
        to: best_node,
        old_level,
        new_level,
        on_backup,
        reason,
    })
}

fn priority_desync_states()
-> &'static tokio::sync::Mutex<HashMap<String, PriorityDesyncFailoverState>> {
    static STATES: std::sync::OnceLock<
        tokio::sync::Mutex<HashMap<String, PriorityDesyncFailoverState>>,
    > = std::sync::OnceLock::new();
    STATES.get_or_init(|| tokio::sync::Mutex::new(HashMap::new()))
}

impl CoreManager {
    pub async fn tick_priority_desync_failover(&self) {
        let (enabled, sections) = {
            let d = self.state.data.read().await;
            (
                d.settings.priority_desync_degradation_failover,
                d.sections.clone(),
            )
        };
        if !enabled {
            return;
        }

        let (anomalies_res, conns_res, proxies_res, failover_res) = tokio::join!(
            self.get_core_anomalies(),
            self.clash_request("GET", "/connections", None),
            self.clash_request("GET", "/proxies", None),
            self.get_core_failover(),
        );

        let telemetry = parse_desync_telemetry_from_anomalies_and_connections(
            anomalies_res.ok().as_ref(),
            conns_res.ok().as_ref(),
        );
        let proxies_map = proxies_res
            .as_ref()
            .ok()
            .and_then(|v| v.get("proxies"))
            .and_then(Value::as_object);
        let Some(groups) = failover_res.get("groups").and_then(Value::as_array) else {
            return;
        };

        let mut states_guard = priority_desync_states().lock().await;
        for group in groups {
            let mode = group.get("mode").and_then(Value::as_str).unwrap_or("");
            if !matches!(mode, "priority" | "failover" | "fallback") {
                continue;
            }
            let Some(group_tag) = group.get("tag").and_then(Value::as_str) else {
                continue;
            };
            let Some(current_active) = group
                .get("current")
                .or_else(|| group.get("now"))
                .and_then(Value::as_str)
            else {
                continue;
            };

            let mut tiers: Vec<Vec<String>> = Vec::new();
            if let Some(raw_tiers) = group.get("tiers").and_then(Value::as_array) {
                for tier in raw_tiers {
                    if let Some(arr) = tier.as_array() {
                        let items: Vec<String> = arr
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect();
                        if !items.is_empty() {
                            tiers.push(items);
                        }
                    }
                }
            }
            if tiers.is_empty() {
                continue;
            }

            let manual_selected = sections
                .iter()
                .find(|s| {
                    s.id == group_tag
                        || format!("sel-{}", s.id) == group_tag
                        || s.balancer_refs.iter().any(|b| b == group_tag)
                })
                .map(|s| s.active_selected_tag.trim().to_string())
                .filter(|t| !t.is_empty());

            let mut urltest_healthy = HashMap::new();
            if let Some(pmap) = proxies_map {
                for tier in &tiers {
                    for node in tier {
                        if let Some(alive) = pmap
                            .get(node)
                            .and_then(|v| v.get("alive"))
                            .and_then(Value::as_bool)
                        {
                            urltest_healthy.insert(node.clone(), alive);
                        }
                    }
                }
            }

            let st = states_guard.entry(group_tag.to_string()).or_default();
            if let Some(decision) = evaluate_priority_with_desync_degradation(
                true,
                &tiers,
                current_active,
                manual_selected.as_deref(),
                &urltest_healthy,
                &telemetry,
                st,
            ) {
                let encoded = crate::store::url_encode_component(group_tag);
                let payload = json!({ "name": decision.to }).to_string();
                let _ = self
                    .clash_request("PUT", &format!("/proxies/{encoded}"), Some(&payload))
                    .await;
                let primary = tiers.first().and_then(|t| t.first()).map(String::as_str);
                #[cfg(feature = "switch-history")]
                if let Some(rec) = self.switch_history.get() {
                    rec.record_desync_degradation_switch(
                        crate::store::unix_now_secs().max(0) as u64,
                        group_tag,
                        &decision.from,
                        &decision.to,
                        decision.old_level,
                        decision.new_level,
                        decision.on_backup,
                        primary,
                    );
                }
                #[cfg(not(feature = "switch-history"))]
                let _ = primary;

                self.state.live.write().await.push_event(
                    if decision.on_backup { "warn" } else { "info" },
                    "priority_failover",
                    &format!(
                        "{group_tag}: {} -> {} ({})",
                        decision.from, decision.to, decision.reason
                    ),
                );
            }
        }
    }
}

#[cfg(test)]
mod core_mgr_tests {
    use super::*;
    use crate::store::ParsedProxyNode;

    #[test]
    fn test_subscription_info_uses_literal_provider_key() {
        let listing = json!({
            "providers": {
                "plain": {"subscriptionInfo": {"Upload": 1}},
                "a/b": {"subscriptionInfo": {"Upload": 2}},
                "a~1b": {"subscriptionInfo": {"Upload": 3}},
                "a": {"b": {"subscriptionInfo": {"Upload": 99}}},
                "no_info": {}
            }
        });
        for (id, upload) in [("plain", 1), ("a/b", 2), ("a~1b", 3)] {
            assert_eq!(
                subscription_info_for_source(&listing, id),
                Some(&json!({"Upload": upload}))
            );
        }
        assert!(subscription_info_for_source(&listing, "missing").is_none());
        assert!(subscription_info_for_source(&listing, "no_info").is_none());
        assert!(subscription_info_for_source(&json!({"providers": []}), "0").is_none());
    }

    #[tokio::test]
    async fn refresh_subscription_source_parses_single_node_local_file() {
        let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
        let dir = std::env::temp_dir().join(format!(
            "tachyon_sub_local_file_{}_{}",
            std::process::id(),
            crate::crypto_gen::generate_hex(4)
        ));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let sub_path = dir.join("one.txt");
        std::fs::write(
            &sub_path,
            "vless://11111111-1111-1111-1111-111111111111@198.51.100.1:443?security=reality&sni=example.com&fp=chrome&pbk=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&sid=abcd&type=tcp&flow=xtls-rprx-vision#Denmark%20Node%201",
        )
        .expect("write subscription file");

        let store_path = dir.join("store.json");
        let state = AppState::load_or_create(&store_path).expect("load store");
        {
            let mut d = state.data.write().await;
            d.settings.core_config_path =
                dir.join("core-config.json").to_string_lossy().into_owned();
            d.settings.core_bin_path = dir.join("no-such-core").to_string_lossy().into_owned();
            d.outbound_sources.push(crate::store::OutboundSource {
                id: "sub_local_file".to_string(),
                enabled: true,
                source_type: "subscription".to_string(),
                subscription_urls: vec![sub_path.to_string_lossy().into_owned()],
                ..Default::default()
            });
        }
        let core = CoreManager::new(Arc::clone(&state));
        boxed_fut(|| core.refresh_subscription_source("sub_local_file"))
            .await
            .expect("refresh");
        {
            let d = state.data.read().await;
            let src = d
                .outbound_sources
                .iter()
                .find(|s| s.id == "sub_local_file")
                .expect("source present");
            assert_eq!(
                src.cached_nodes.len(),
                1,
                "single-node local subscription file must be cached, last_error={:?}",
                src.sub_last_error
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn subscription_due_respects_interval_and_empty_cache_retry() {
        let mut src = crate::store::OutboundSource {
            id: "sub_due".to_string(),
            enabled: true,
            source_type: "subscription".to_string(),
            subscription_urls: vec!["https://example.org/sub".to_string()],
            subscription_update_enabled: true,
            subscription_update_interval: "1h".to_string(),
            last_updated_unix: 1_000,
            ..Default::default()
        };
        // No cached nodes: the retry window is capped at 15 minutes.
        assert!(!subscription_source_is_due(&src, 0, 1_899));
        assert!(subscription_source_is_due(&src, 0, 1_900));

        src.cached_nodes.push(ParsedProxyNode {
            tag: "node".to_string(),
            ..Default::default()
        });
        assert!(!subscription_source_is_due(&src, 0, 4_599));
        assert!(subscription_source_is_due(&src, 0, 4_600));
        // A completed attempt brings the source back under the interval even
        // when the body did not change.
        assert!(!subscription_source_is_due(&src, 4_600, 4_601));

        src.subscription_update_enabled = false;
        assert!(!subscription_source_is_due(&src, 0, 100_000));
    }

    #[tokio::test]
    async fn refresh_due_subscriptions_prunes_retired_attempts() {
        let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
        let dir = std::env::temp_dir().join(format!(
            "tachyon_subscription_retired_{}_{}",
            std::process::id(),
            crate::crypto_gen::generate_hex(4)
        ));
        let state = AppState::load_or_create(dir.join("store.json")).expect("load store");
        {
            let mut data = state.data.write().await;
            data.outbound_sources = vec![
                crate::store::OutboundSource {
                    id: "disabled".into(),
                    source_type: "subscription".into(),
                    enabled: false,
                    ..Default::default()
                },
                crate::store::OutboundSource {
                    id: "converted".into(),
                    source_type: "proxy_links".into(),
                    ..Default::default()
                },
            ];
        }
        let core = CoreManager::new(Arc::clone(&state));
        {
            let mut attempts = core.sub_last_attempt.lock().await;
            attempts.insert("disabled".into(), 100);
            attempts.insert("converted".into(), 200);
            attempts.insert("deleted".into(), 300);
        }

        assert_eq!(core.refresh_due_subscriptions(None).await.unwrap(), 0);
        {
            let attempts = core.sub_last_attempt.lock().await;
            assert_eq!(attempts.len(), 1);
            assert_eq!(attempts.get("disabled"), Some(&100));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn subscription_refresh_snapshot_keeps_only_fetch_inputs_and_merge_dependencies() {
        let cached_node = ParsedProxyNode {
            tag: "cached-node".to_string(),
            ..Default::default()
        };
        let mut store = crate::store::RouterStoreData::default();
        store.settings.download_lists_via_proxy = true;
        store.settings.download_lists_via_proxy_section = "main".to_string();
        store.sections.push(crate::store::RoutingSection {
            id: "main".to_string(),
            enabled: true,
            mixed_proxy_enabled: true,
            mixed_proxy_port: 7890,
            ..Default::default()
        });
        store.outbound_sources = vec![
            crate::store::OutboundSource {
                id: "sub-main".to_string(),
                enabled: true,
                source_type: "subscription".to_string(),
                merged_subscription_ids: vec!["dep-a".to_string()],
                subscription_update_interval: "6h".to_string(),
                subscription_update_jitter: "10%".to_string(),
                subscription_engine: "tachyon-core".to_string(),
                subscription_insecure: true,
                sub_title: "Subscription".to_string(),
                sub_support_url: "https://example.org/support".to_string(),
                sub_web_page_url: "https://example.org".to_string(),
                sub_announce: "Notice".to_string(),
                subscription_filter_include_keywords: vec!["keep".to_string()],
                subscription_filter_exclude_keywords: vec!["drop".to_string()],
                subscription_update_enabled: true,
                download_via_proxy_enabled: true,
                download_via_proxy_section: "main".to_string(),
                auto_user_agent: false,
                user_agent: "custom-agent".to_string(),
                auto_hwid: true,
                hwid: "test-hwid".to_string(),
                custom_device_headers: true,
                device_os: "linux".to_string(),
                ver_os: "1".to_string(),
                device_model: "router".to_string(),
                device_locale: "en".to_string(),
                app_version: "2".to_string(),
                accept_language: "en-US".to_string(),
                sub_preferred_user_agent: "preferred-agent".to_string(),
                sub_upload_bytes: 1,
                sub_download_bytes: 2,
                sub_total_bytes: 3,
                sub_expire_unix: 4,
                cached_nodes: vec![cached_node.clone()],
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "dep-a".to_string(),
                source_type: "proxy_links".to_string(),
                merged_subscription_ids: vec!["dep-b".to_string()],
                cached_nodes: vec![cached_node.clone()],
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "dep-b".to_string(),
                source_type: "proxy_links".to_string(),
                cached_nodes: vec![cached_node.clone()],
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "unrelated".to_string(),
                source_type: "proxy_links".to_string(),
                cached_nodes: vec![cached_node],
                ..Default::default()
            },
        ];

        let snapshot = build_subscription_refresh_snapshot(&store, "sub-main");
        assert_eq!(snapshot.sources.len(), 1);
        assert_eq!(snapshot.sources[0].id, "sub-main");
        assert!(snapshot.sources[0].cached_nodes.is_empty());
        assert!(subscription_request_unchanged(
            snapshot.sources[0].as_ref(),
            &store.outbound_sources[0]
        ));
        assert_eq!(snapshot.merged_sources.len(), 2);
        assert_eq!(snapshot.merged_sources["dep-a"].cached_nodes.len(), 1);
        assert_eq!(snapshot.merged_sources["dep-b"].cached_nodes.len(), 1);
        assert!(!snapshot.merged_sources.contains_key("unrelated"));
        assert_eq!(snapshot.section_proxy_ports.get("main"), Some(&7890));
        assert!(snapshot.download_lists_via_proxy);
        assert_eq!(snapshot.download_lists_via_proxy_section, "main");

        let mut edited = store.outbound_sources[0].clone();
        edited.user_agent = "changed-agent".to_string();
        assert!(!subscription_request_unchanged(
            snapshot.sources[0].as_ref(),
            &edited
        ));
    }

    #[tokio::test]
    async fn refresh_due_subscriptions_skips_source_refreshed_while_waiting_for_lock() {
        let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
        let dir = std::env::temp_dir().join(format!(
            "tachyon_sub_due_lock_{}_{}",
            std::process::id(),
            crate::crypto_gen::generate_hex(4)
        ));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let sub_path = dir.join("one.txt");
        std::fs::write(
            &sub_path,
            "vless://11111111-1111-1111-1111-111111111111@198.51.100.1:443?security=reality&sni=example.com&fp=chrome&pbk=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&sid=abcd&type=tcp&flow=xtls-rprx-vision#Denmark%20Node%201",
        )
        .expect("write subscription file");

        let store_path = dir.join("store.json");
        let state = AppState::load_or_create(&store_path).expect("load store");
        {
            let mut d = state.data.write().await;
            d.settings.core_config_path =
                dir.join("core-config.json").to_string_lossy().into_owned();
            d.settings.core_bin_path = dir.join("no-such-core").to_string_lossy().into_owned();
            d.outbound_sources.push(crate::store::OutboundSource {
                id: "sub_wait".to_string(),
                enabled: true,
                source_type: "subscription".to_string(),
                subscription_urls: vec![sub_path.to_string_lossy().into_owned()],
                subscription_update_enabled: true,
                subscription_update_interval: "1h".to_string(),
                last_updated_unix: unix_now_secs().saturating_sub(7_200),
                cached_nodes: vec![ParsedProxyNode {
                    tag: "cached".to_string(),
                    ..Default::default()
                }],
                ..Default::default()
            });
        }
        let core = CoreManager::new(Arc::clone(&state));

        let guard = core.sub_refresh_lock.lock().await;
        let task = tokio::spawn({
            let core = Arc::clone(&core);
            async move { core.refresh_due_subscriptions(None).await }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        // Simulate a concurrent tick that finished its refresh while this one
        // was waiting for the lock.
        {
            let mut d = state.data.write().await;
            if let Some(src) = d.outbound_sources.iter_mut().find(|s| s.id == "sub_wait") {
                src.last_updated_unix = unix_now_secs();
            }
        }
        drop(guard);

        let updated = task.await.expect("join").expect("refresh_due");
        assert_eq!(
            updated, 0,
            "a source refreshed while another tick waited for the lock must not be fetched twice"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_subscription_request_unchanged_rejects_source_edits() {
        let original = crate::store::OutboundSource {
            id: "fixture".into(),
            source_type: "subscription".into(),
            enabled: true,
            subscription_urls: vec!["https://example.invalid/a".into()],
            ..Default::default()
        };
        assert!(subscription_request_unchanged(&original, &original));

        let mut changed = original.clone();
        changed.subscription_urls = vec!["https://example.invalid/b".into()];
        assert!(!subscription_request_unchanged(&original, &changed));
        changed = original.clone();
        changed.hwid = "different".into();
        assert!(!subscription_request_unchanged(&original, &changed));
        changed = original.clone();
        changed.user_agent = "different".into();
        assert!(!subscription_request_unchanged(&original, &changed));
        changed = original.clone();
        changed.enabled = false;
        assert!(!subscription_request_unchanged(&original, &changed));
        changed = original.clone();
        changed.download_via_proxy_section = "other".into();
        assert!(!subscription_request_unchanged(&original, &changed));
        changed = original.clone();
        changed.subscription_insecure = true;
        assert!(!subscription_request_unchanged(&original, &changed));
        changed = original.clone();
        changed.device_model = "different".into();
        assert!(!subscription_request_unchanged(&original, &changed));
        changed = original.clone();
        changed.subscription_filter_exclude_keywords = vec!["other".into()];
        assert!(!subscription_request_unchanged(&original, &changed));
        changed = original.clone();
        changed.id = "other".into();
        assert!(!subscription_request_unchanged(&original, &changed));
        changed = original.clone();
        changed.source_type = "proxy_links".into();
        assert!(!subscription_request_unchanged(&original, &changed));
    }

    #[test]
    fn test_subscription_request_unchanged_ignores_response_telemetry() {
        let original = crate::store::OutboundSource {
            id: "fixture".into(),
            source_type: "subscription".into(),
            ..Default::default()
        };
        let mut updated = original.clone();
        updated.sub_title = "new metadata".into();
        updated.sub_upload_bytes = 12;
        updated.sub_download_bytes = 34;
        updated.sub_last_error = "old error".into();
        updated.sub_guard_status = "kept_lkg_empty".into();
        updated.sub_guard_reason = "reason".into();
        updated.sub_impacted_sections = vec!["Main".into()];
        updated.last_updated_unix = 123;
        assert!(subscription_request_unchanged(&original, &updated));
    }

    #[test]
    fn test_extract_semver_token_and_short_id_ignore() {
        assert_eq!(
            extract_semver_token("tachyon-core version v0.5.1\n").as_deref(),
            Some("0.5.1")
        );
        let mk = |sid: &str| ParsedProxyNode {
            tag: "de-1".to_string(),
            protocol: "vless".to_string(),
            server: "1.2.3.4".to_string(),
            server_port: 443,
            country: "DE".to_string(),
            raw_uri: String::new(),
            outbound_json: json!({
                "type": "vless",
                "server": "1.2.3.4",
                "server_port": 443,
                "tls": { "enabled": true, "reality": { "enabled": true, "short_id": sid } }
            }),
        };
        assert!(nodes_materially_equal(&[mk("abcd")], &[mk("ef01")]));
        let mut changed = mk("ef01");
        changed.server_port = 8443;
        assert!(!nodes_materially_equal(&[mk("abcd")], &[changed]));
    }

    #[test]
    fn test_parse_subscription_payload_json_and_base64_json() {
        let singbox_json = json!({
            "outbounds": [
                {
                    "type": "vless",
                    "tag": "🇳🇱 Amsterdam",
                    "server": "198.51.100.10",
                    "server_port": 443,
                    "uuid": "22222222-2222-4222-8222-222222222222"
                }
            ]
        })
        .to_string();
        let plain_nodes = CoreManager::parse_subscription_payload(&singbox_json);
        assert_eq!(plain_nodes.len(), 1);
        assert_eq!(plain_nodes[0].tag, "🇳🇱 Amsterdam");
        assert_eq!(plain_nodes[0].country, "NL");

        let b64_payload = B64_STD.encode(singbox_json.as_bytes());
        let b64_nodes = CoreManager::parse_subscription_payload(&b64_payload);
        assert_eq!(b64_nodes.len(), 1);
        assert_eq!(b64_nodes[0].tag, "🇳🇱 Amsterdam");
    }

    #[derive(Default)]
    struct MockClashState {
        up_total: PortableAtomicU64,
        down_total: PortableAtomicU64,
        conns_count: std::sync::atomic::AtomicUsize,
        conn_hits: std::sync::atomic::AtomicUsize,
        dev_hits: std::sync::atomic::AtomicUsize,
        put_hits: std::sync::atomic::AtomicUsize,
        put_in_flight: std::sync::atomic::AtomicUsize,
        put_max_in_flight: std::sync::atomic::AtomicUsize,
        put_delay: Duration,
    }

    async fn spawn_test_mock_clash_server(
        mock: Arc<MockClashState>,
    ) -> (u16, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock clash port");
        let port = listener.local_addr().unwrap().port();
        let handle = tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let mock = Arc::clone(&mock);
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = match sock.read(&mut buf).await {
                        Ok(n) if n > 0 => n,
                        _ => return,
                    };
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");
                    let mut parts = first_line.split_whitespace();
                    let method = parts.next().unwrap_or("");
                    let path = parts.next().unwrap_or("");

                    if method == "PUT" && path.starts_with("/configs") {
                        let cur = mock
                            .put_in_flight
                            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                            + 1;
                        mock.put_max_in_flight
                            .fetch_max(cur, std::sync::atomic::Ordering::SeqCst);
                        mock.put_hits
                            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        if !mock.put_delay.is_zero() {
                            tokio::time::sleep(mock.put_delay).await;
                        }
                        mock.put_in_flight
                            .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                        let _ = sock
                            .write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                            .await;
                        return;
                    }

                    let body = if method == "GET" && path == "/connections" {
                        mock.conn_hits
                            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        let cnt = mock.conns_count.load(std::sync::atomic::Ordering::SeqCst);
                        let connections = vec![json!({"id": "c"}); cnt];
                        json!({
                            "uploadTotal": mock.up_total.load(std::sync::atomic::Ordering::SeqCst),
                            "downloadTotal": mock.down_total.load(std::sync::atomic::Ordering::SeqCst),
                            "connections": connections
                        })
                        .to_string()
                    } else if method == "GET" && path == "/tachyon/devices" {
                        mock.dev_hits
                            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        json!({
                            "devices": [{
                                "ip": "192.168.1.50",
                                "mac": "AA:BB:CC:DD:EE:01",
                                "hostname": "workstation",
                                "upload": 5000,
                                "download": 9000,
                                "upload_bps": 800,
                                "download_bps": 1600,
                                "connections": 2
                            }]
                        })
                        .to_string()
                    } else {
                        "{}".to_string()
                    };

                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });
        (port, handle)
    }

    fn spawn_dummy_long_process() -> Child {
        #[cfg(windows)]
        let mut cmd = {
            let mut c = Command::new("ping");
            c.args(["-n", "30", "127.0.0.1"]);
            c
        };
        #[cfg(not(windows))]
        let mut cmd = {
            let mut c = Command::new("sleep");
            c.arg("30");
            c
        };
        cmd.stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("spawn dummy long-lived child")
    }

    #[tokio::test]
    async fn test_telemetry_interval_uses_missed_tick_behavior_skip_and_rate_math() {
        let prod_iv = telemetry_poll_interval();
        assert_eq!(
            prod_iv.missed_tick_behavior(),
            tokio::time::MissedTickBehavior::Skip
        );

        let period = Duration::from_millis(80);
        let mut iv = telemetry_poll_interval_with(period);
        let t1 = iv.tick().await;
        // Miss >3 periods while busy: the late poll falls back to the missed
        // grid slot, and the next poll waits for a FUTURE boundary instead of
        // replaying the remaining missed slots (no catch-up burst).
        tokio::time::sleep(Duration::from_millis(260)).await;
        let t2 = iv.tick().await;
        assert_eq!(
            t2.duration_since(t1),
            period,
            "late poll must return exactly one missed slot"
        );
        let polled_at = tokio::time::Instant::now();
        let t3 = iv.tick().await;
        assert!(
            t3.duration_since(t2).as_millis() % period.as_millis() == 0,
            "ticks must stay on the grid"
        );
        assert!(
            t3 >= polled_at,
            "Skip must wait for a future boundary, not replay stale slots"
        );

        assert_eq!(compute_rate_bps(1000, 7000, Duration::from_secs(6)), 1000);
        assert_eq!(compute_rate_bps(1000, 500, Duration::from_secs(3)), 0);
        assert_eq!(compute_rate_bps(0, 3000, Duration::from_millis(10)), 0);
    }

    #[tokio::test]
    async fn test_adaptive_telemetry_throttling_real_delta_and_state_cleanup() {
        let mock = Arc::new(MockClashState {
            up_total: PortableAtomicU64::new(10_000),
            down_total: PortableAtomicU64::new(20_000),
            conns_count: std::sync::atomic::AtomicUsize::new(3),
            ..Default::default()
        });
        let (port, srv_handle) = spawn_test_mock_clash_server(Arc::clone(&mock)).await;

        let dir = std::env::temp_dir().join(format!("tachyon_tele_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let cfg_file = dir.join("tele-core-cfg.json");
        let _ = std::fs::write(
            &cfg_file,
            json!({
                "experimental": {
                    "clash_api": {
                        "external_controller": format!("127.0.0.1:{port}"),
                        "secret": ""
                    }
                }
            })
            .to_string(),
        );
        let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
        {
            let mut d = state.data.write().await;
            d.settings.clash_api_addr = format!("127.0.0.1:{port}");
            d.settings.clash_api_secret.clear();
            d.settings.core_config_path = cfg_file.to_string_lossy().to_string();
            d.settings.proxy_mode = "socks".to_string();
            d.settings.enable_watchdog = false;
            d.settings.lite_mode = false;
        }

        let mgr = CoreManager::new(Arc::clone(&state));
        let child = spawn_dummy_long_process();
        let pid1 = child.id().expect("child pid");
        *mgr.proc.lock().await = Some((child, Instant::now()));

        // 1. UI idle (last_telemetry_access_ts == 0): must NOT poll `:9090`.
        mgr.poll_telemetry_and_reconcile_boxed(5).await;
        assert_eq!(mock.conn_hits.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert_eq!(mock.dev_hits.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert!(state.live.read().await.core_running);

        // 2. UI active: tick 5 establishes baseline without division by hardcoded 3.
        state.touch_telemetry_access();
        mgr.poll_telemetry_and_reconcile_boxed(5).await;
        assert_eq!(mock.conn_hits.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(mock.dev_hits.load(std::sync::atomic::Ordering::SeqCst), 1);
        {
            let live = state.live.read().await;
            assert_eq!(live.total_up_bytes, 10_000);
            assert_eq!(live.total_down_bytes, 20_000);
            assert_eq!(live.total_up_bps, 0);
            assert_eq!(live.total_down_bps, 0);
            let dev = live
                .lan_devices
                .iter()
                .find(|d| d.ip == "192.168.1.50")
                .expect("mock lan device present");
            assert_eq!(dev.upload_bps, 800);
        }

        // Wait ~200ms real Instant delta -> bps (~10_000 / ~30_000 B/s) must reflect real elapsed time, NOT /3s (666 / 2000).
        tokio::time::sleep(Duration::from_millis(200)).await;
        mock.up_total
            .store(12_000, std::sync::atomic::Ordering::SeqCst);
        mock.down_total
            .store(26_000, std::sync::atomic::Ordering::SeqCst);
        mgr.poll_telemetry_and_reconcile_boxed(6).await;
        assert_eq!(mock.conn_hits.load(std::sync::atomic::Ordering::SeqCst), 2);
        {
            let live = state.live.read().await;
            assert_eq!(live.total_up_bytes, 12_000);
            assert_eq!(live.total_down_bytes, 26_000);
            assert!(
                live.total_up_bps >= 1_500 && live.total_up_bps <= 15_000,
                "expected real-delta up_bps (>=1500, !=666), got {}",
                live.total_up_bps
            );
            assert!(
                live.total_down_bps >= 4_500 && live.total_down_bps <= 45_000,
                "expected real-delta down_bps (>=4500, !=2000), got {}",
                live.total_down_bps
            );
        }

        // 3. UI transitions back to idle (>15s ago): zero fake instantaneous bps, preserve cumulative totals.
        state.last_telemetry_access_ts.store(
            crate::store::unix_now_u64().saturating_sub(30),
            std::sync::atomic::Ordering::Release,
        );
        mgr.poll_telemetry_and_reconcile_boxed(10).await;
        assert_eq!(mock.conn_hits.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert_eq!(mock.dev_hits.load(std::sync::atomic::Ordering::SeqCst), 1);
        {
            let live = state.live.read().await;
            assert!(live.core_running);
            assert_eq!(live.total_up_bytes, 12_000);
            assert_eq!(live.total_down_bytes, 26_000);
            assert_eq!(live.total_up_bps, 0);
            assert_eq!(live.total_down_bps, 0);
            let dev = live
                .lan_devices
                .iter()
                .find(|d| d.ip == "192.168.1.50")
                .expect("mock lan device preserved on idle");
            assert_eq!(dev.upload_bytes, 5_000);
            assert_eq!(dev.upload_bps, 0);
            assert_eq!(dev.download_bps, 0);
            let last_pt = live.throughput.last().expect("throughput point");
            assert_eq!((last_pt.tx_bps, last_pt.rx_bps), (0, 0));
        }

        // 4. Process PID change resets stale baseline instead of computing bogus diff.
        if let Some((mut old_child, _)) = mgr.proc.lock().await.take() {
            let _ = old_child.kill().await;
            let _ = old_child.wait().await;
        }
        let child2 = spawn_dummy_long_process();
        let pid2 = child2.id().expect("child2 pid");
        assert_ne!(pid1, pid2);
        *mgr.proc.lock().await = Some((child2, Instant::now()));
        state.touch_telemetry_access();
        mock.up_total
            .store(2_000, std::sync::atomic::Ordering::SeqCst);
        mock.down_total
            .store(4_000, std::sync::atomic::Ordering::SeqCst);
        mgr.poll_telemetry_and_reconcile_boxed(11).await;
        {
            let live = state.live.read().await;
            assert_eq!(live.core_pid, Some(pid2));
            assert_eq!(live.total_up_bytes, 2_000);
            assert_eq!(live.total_up_bps, 0);
        }

        // 5. Core stops/crashes -> all runtime counters & speeds cleared cleanly.
        if let Some((mut old_child, _)) = mgr.proc.lock().await.take() {
            let _ = old_child.kill().await;
            let _ = old_child.wait().await;
        }
        mgr.poll_telemetry_and_reconcile_boxed(12).await;
        {
            let live = state.live.read().await;
            assert!(!live.core_running);
            assert_eq!(live.core_pid, None);
            assert_eq!(live.total_up_bytes, 0);
            assert_eq!(live.total_down_bytes, 0);
            assert_eq!(live.total_up_bps, 0);
            assert_eq!(live.total_down_bps, 0);
            assert_eq!(live.active_connections, 0);
        }

        srv_handle.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_apply_or_reload_serialization_and_start_fallbacks_no_deadlock() {
        let mock = Arc::new(MockClashState {
            put_delay: Duration::from_millis(60),
            ..Default::default()
        });
        let (port, srv_handle) = spawn_test_mock_clash_server(Arc::clone(&mock)).await;

        let dir = std::env::temp_dir().join(format!("tachyon_reload_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
        {
            let mut d = state.data.write().await;
            d.settings.clash_api_addr = format!("127.0.0.1:{port}");
            d.settings.clash_api_secret.clear();
            d.settings.core_config_path = dir.join("core-cfg.json").to_string_lossy().to_string();
            d.settings.core_bin_path = dir
                .join("missing-tachyon-core")
                .to_string_lossy()
                .to_string();
            d.settings.proxy_mode = "socks".to_string();
            d.settings.enable_watchdog = false;
        }
        let mut dummy = spawn_dummy_long_process();
        let dummy_pid = dummy.id().expect("dummy pid");
        {
            let mut live = state.live.write().await;
            live.core_running = true;
            live.core_pid = Some(dummy_pid);
        }

        let mgr = CoreManager::new(Arc::clone(&state));

        // 1. Four concurrent apply_or_reload calls serialize strictly on reload_lock.
        let batch = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(
                Box::pin(mgr.apply_or_reload()),
                Box::pin(mgr.apply_or_reload()),
                Box::pin(mgr.apply_or_reload()),
                Box::pin(mgr.apply_or_reload()),
            )
        })
        .await
        .expect("concurrent apply_or_reload timed out");
        assert!(batch.0.is_ok() && batch.1.is_ok() && batch.2.is_ok() && batch.3.is_ok());
        assert_eq!(mock.put_hits.load(std::sync::atomic::Ordering::SeqCst), 4);
        assert_eq!(
            mock.put_max_in_flight
                .load(std::sync::atomic::Ordering::SeqCst),
            1
        );

        // 2. Fallback into start() when !core_running must drop reload_guard and avoid deadlock.
        {
            let mut live = state.live.write().await;
            live.core_running = false;
            live.core_pid = None;
        }
        let res_stopped =
            tokio::time::timeout(Duration::from_secs(3), Box::pin(mgr.apply_or_reload()))
                .await
                .expect("fallback !core_running deadlocked/timed out");
        assert!(res_stopped.is_err());

        // 3. Fallback into start() when PUT /configs fails must also drop reload_guard cleanly.
        srv_handle.abort();
        let closed_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind closed port");
        let closed_port = closed_listener.local_addr().unwrap().port();
        drop(closed_listener);
        state.data.write().await.settings.clash_api_addr = format!("127.0.0.1:{closed_port}");
        {
            let mut live = state.live.write().await;
            live.core_running = true;
            live.core_pid = Some(dummy_pid);
        }
        let res_put_fail = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(
                Box::pin(mgr.apply_or_reload()),
                Box::pin(mgr.apply_or_reload()),
            )
        })
        .await
        .expect("fallback on PUT error deadlocked/timed out");
        assert!(res_put_fail.0.is_err() && res_put_fail.1.is_err());

        let _ = dummy.kill().await;
        let _ = dummy.wait().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_external_command_timeout_and_kill_on_drop() {
        #[cfg(target_os = "linux")]
        {
            let pid_file =
                std::env::temp_dir().join(format!("tachyon_kill_drop_{}.pid", std::process::id()));
            let _ = std::fs::remove_file(&pid_file);
            let script = format!("echo $$ > '{}'; exec sleep 30", pid_file.display());
            let mut cmd = Command::new("sh");
            cmd.args(["-c", &script]);
            let started = Instant::now();
            let err =
                CoreManager::run_command_output_with_timeout(&mut cmd, Duration::from_millis(250))
                    .await
                    .expect_err("expected slow child to time out");
            assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
            assert!(started.elapsed() < Duration::from_secs(3));

            if let Ok(raw_pid) = std::fs::read_to_string(&pid_file)
                && let Ok(pid) = raw_pid.trim().parse::<u32>()
            {
                let mut exited = false;
                for _ in 0..20 {
                    if !Path::new(&format!("/proc/{pid}")).exists() {
                        exited = true;
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                assert!(exited, "child pid {pid} leaked after timeout/kill_on_drop");
            }
            let _ = std::fs::remove_file(&pid_file);
        }

        #[cfg(not(target_os = "linux"))]
        {
            let mut cmd = Command::new("ping");
            cmd.args(["-n", "30", "127.0.0.1"]);
            let started = Instant::now();
            let err =
                CoreManager::run_command_output_with_timeout(&mut cmd, Duration::from_millis(250))
                    .await
                    .expect_err("expected slow child to time out");
            assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
            assert!(started.elapsed() < Duration::from_secs(3));
        }
    }

    #[test]
    fn test_parse_subscription_payload_mieru_base64_and_clash_yaml() {
        use base64::engine::general_purpose::STANDARD_NO_PAD as B64_STD_NO_PAD;
        let raw_links = concat!(
            "mierus://default:dGVzdFBhc3NNaWVydTEyMzQ1Njc4OQ%3D@198.51.100.47?profile=default&port=2012-2022&protocol=TCP&multiplexing=MULTIPLEXING_HIGH&traffic-pattern=GgQIARAK#Mieru\n",
            "mierus://default:dGVzdFBhc3NNaWVydTEyMzQ1Njc4OQ%3D@198.51.100.48?port=2030-2040&protocol=UDP#Mieru\n"
        );
        let encoded_raw = B64_STD_NO_PAD.encode(raw_links);
        let wrapped = format!("{}\r\n{}", &encoded_raw[..40], &encoded_raw[40..]);
        let b64_nodes = CoreManager::parse_subscription_payload(&wrapped);
        assert_eq!(b64_nodes.len(), 2);
        assert_eq!(b64_nodes[0].tag, "Mieru");
        assert_eq!(b64_nodes[1].tag, "Mieru-1");
        assert_eq!(b64_nodes[1].outbound_json["tag"], "Mieru-1");
        assert_eq!(
            b64_nodes[0].outbound_json["server_ports"],
            json!(["2012-2022"])
        );
        assert!(b64_nodes[0].outbound_json.get("server_port").is_none());
        assert_eq!(
            b64_nodes[0].outbound_json["password"],
            "dGVzdFBhc3NNaWVydTEyMzQ1Njc4OQ="
        );
        assert_eq!(b64_nodes[0].outbound_json["traffic_pattern"], "GgQIARAK");

        let clash_yaml = r#"proxies:
  - name: Mieru
    type: mieru
    server: 198.51.100.47
    port: 0
    port-range: "2012-2022"
    username: default
    password: dGVzdFBhc3NNaWVydTEyMzQ1Njc4OQ=
    protocol: TCP
    multiplexing: MULTIPLEXING_HIGH
    traffic-pattern: GgQIARAK
    handshake-mode: HANDSHAKE_STANDARD
  - name: Mieru
    type: mieru
    server: 198.51.100.48
    ports:
      - 2030-2040
      - 2050
    username: default
    password: dGVzdFBhc3NNaWVydTEyMzQ1Njc4OQ=
    protocol: UDP
"#;
        let yaml_nodes = CoreManager::parse_subscription_payload(clash_yaml);
        assert_eq!(yaml_nodes.len(), 2);
        assert_eq!(yaml_nodes[0].tag, "Mieru");
        assert_eq!(yaml_nodes[0].server_port, 2012);
        assert!(yaml_nodes[0].outbound_json.get("server_port").is_none());
        assert_eq!(
            yaml_nodes[0].outbound_json["server_ports"],
            json!(["2012-2022"])
        );
        assert_eq!(yaml_nodes[0].outbound_json["traffic_pattern"], "GgQIARAK");
        assert_eq!(
            yaml_nodes[0].outbound_json["handshake_mode"],
            "HANDSHAKE_STANDARD"
        );
        assert_eq!(yaml_nodes[1].tag, "Mieru-1");
        assert_eq!(
            yaml_nodes[1].outbound_json["server_ports"],
            json!(["2030-2040", "2050"])
        );
    }

    #[test]
    fn test_subscription_target_resolution_dns_packet_and_interval_helpers() {
        assert_eq!(
            parse_http_url_host_port("https://sub.skytunnel.pw/bb6a9d37678a415a"),
            Some(("sub.skytunnel.pw".to_string(), 443))
        );
        assert_eq!(
            parse_http_url_host_port("http://[::1]:8080/sub"),
            Some(("::1".to_string(), 8080))
        );
        assert_eq!(
            normalize_bootstrap_dns_addr("udp://77.88.8.8"),
            Some("77.88.8.8:53".parse().unwrap())
        );

        let pkt = crate::diagnostics::build_dns_query_packet("sub.skytunnel.pw", 1)
            .expect("dns query packet");
        assert!(pkt.len() > 20);
        // Simulate FakeIP vs Real IP response rejection
        let mut fake_resp = pkt.clone();
        fake_resp[2] = 0x81;
        fake_resp[3] = 0x80;
        fake_resp[7] = 1; // 1 answer
        fake_resp.extend_from_slice(&[
            0xc0, 0x0c, // name ptr
            0x00, 0x01, // A
            0x00, 0x01, // IN
            0x00, 0x00, 0x00, 0x05, // TTL
            0x00, 0x04, // len 4
            198, 18, 0, 7, // FakeIP
        ]);
        let (is_fake, ip, rcode) =
            crate::diagnostics::parse_dns_fakeip_response(&fake_resp, "198.18.0.0/15", "fc00::/18");
        assert_eq!(rcode, 0);
        assert!(is_fake);
        assert_eq!(ip, "198.18.0.7");

        let mut store = crate::store::RouterStoreData::default();
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "sub_sky".to_string(),
            source_type: "subscription".to_string(),
            ..Default::default()
        });
        store.sections.clear();
        store.sections.push(crate::store::RoutingSection {
            id: "Main".to_string(),
            outbound_source_refs: vec!["sub_sky".to_string(), "src_two".to_string()],
            ..Default::default()
        });
        assert_eq!(
            resolve_subscription_target_ids(&store, "sub_sky"),
            Some(HashSet::from(["sub_sky".to_string()]))
        );
        assert_eq!(
            resolve_subscription_target_ids(&store, "Main"),
            Some(HashSet::from([
                "sub_sky".to_string(),
                "src_two".to_string()
            ]))
        );
        assert_eq!(resolve_subscription_target_ids(&store, ""), None);

        assert_eq!(parse_subscription_interval_secs("24h"), 86_400);
        assert_eq!(parse_subscription_interval_secs("30m"), 1_800);
        assert_eq!(parse_subscription_interval_secs("12"), 43_200);
    }

    #[tokio::test]
    async fn test_manual_stop_persists_across_managers_and_blocks_watchdog_restart() {
        let dir =
            std::env::temp_dir().join(format!("tachyon_manual_stop_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let store_path = dir.join("store.json");

        let cli_state = AppState::load_or_create(store_path.clone()).expect("load cli state");
        {
            let mut d = cli_state.data.write().await;
            d.settings.enable_watchdog = true;
            d.settings.proxy_mode = "socks".to_string();
        }
        let cli_mgr = CoreManager::new(Arc::clone(&cli_state));

        // 1. CLI stop sets cross-process manual stop marker and pauses Watchdog.
        cli_mgr.stop().await.expect("cli stop succeeds");
        assert!(cli_mgr.is_manually_stopped());
        assert!(!cli_mgr.is_watchdog_effectively_running().await);

        // 2. Separate daemon CoreManager observes manual stop and MUST NOT auto-restart core on reconcile.
        let daemon_state = AppState::load_or_create(store_path.clone()).expect("load daemon state");
        {
            let mut d = daemon_state.data.write().await;
            d.settings.enable_watchdog = true;
            d.settings.proxy_mode = "socks".to_string();
            d.settings.core_bin_path = dir
                .join("missing-tachyon-core")
                .to_string_lossy()
                .to_string();
        }
        let daemon_mgr = CoreManager::new(Arc::clone(&daemon_state));
        assert!(daemon_mgr.is_manually_stopped());
        assert!(!daemon_mgr.is_watchdog_effectively_running().await);

        daemon_mgr.poll_telemetry_and_reconcile(1).await;
        {
            let live = daemon_state.live.read().await;
            assert!(!live.core_running);
            assert!(
                !live
                    .events
                    .iter()
                    .any(|e| e.subsystem == "watchdog" && e.message.contains("restarting")),
                "watchdog must not attempt core restart after manual stop"
            );
        }

        // 3. Explicit start clears manual stop marker across processes and re-activates Watchdog.
        cli_mgr.set_manual_stop(false);
        assert!(!daemon_mgr.is_manually_stopped());
        assert!(daemon_mgr.is_watchdog_effectively_running().await);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_trs_magic_validation_reason_normalization_and_fakeip6_drift() {
        let reason = "config: route: max_idle_timeout: json: unknown field \"bad_key\"";
        assert_eq!(
            CoreManager::normalize_unknown_field_reason(reason),
            "config: route.max_idle_timeout: json: unknown field \"bad_key\""
        );

        let mut valid_trs = b"TSRS".to_vec();
        valid_trs.resize(32, 0x01);
        assert!(CoreManager::bytes_have_valid_trs_magic(&valid_trs));
        assert!(!CoreManager::bytes_have_valid_trs_magic(b"SRS\x02tiny"));
        assert!(!CoreManager::bytes_have_valid_trs_magic(b"TSRS"));

        let dir =
            std::env::temp_dir().join(format!("tachyon_fakeip6_drift_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create dir");
        let cfg_path = dir.join("config.json");

        let mut store = crate::store::RouterStoreData::default();
        store.settings.fakeip_enabled = true;
        let v6_on = crate::store::EffectiveIpv6State::Full;
        let v6_off = crate::store::EffectiveIpv6State::Disabled;

        std::fs::write(
            &cfg_path,
            r#"{"dns":{"servers":[{"type":"fakeip","tag":"dns-fakeip","inet4_range":"198.18.0.0/15"}]}}"#,
        )
        .unwrap();
        assert!(!CoreManager::core_config_ipv6_matches(
            &cfg_path, &store, v6_on
        ));
        assert!(CoreManager::core_config_ipv6_matches(
            &cfg_path, &store, v6_off
        ));

        std::fs::write(
            &cfg_path,
            r#"{"dns":{"servers":[{"type":"fakeip","tag":"dns-fakeip","inet4_range":"198.18.0.0/15","inet6_range":"fc00::/18"}]}}"#,
        )
        .unwrap();
        assert!(CoreManager::core_config_ipv6_matches(
            &cfg_path, &store, v6_on
        ));
        assert!(!CoreManager::core_config_ipv6_matches(
            &cfg_path, &store, v6_off
        ));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_subscription_zero_interval_loopback_filter_and_telemetry_diff() {
        // Zero / disabled intervals must fall back to 6h instead of clamping to 5m (300s).
        assert_eq!(parse_subscription_interval_secs("0"), 6 * 3600);
        assert_eq!(parse_subscription_interval_secs("0h"), 6 * 3600);
        assert_eq!(parse_subscription_interval_secs("0m"), 6 * 3600);
        assert_eq!(parse_subscription_interval_secs("off"), 6 * 3600);

        // User-defined interval must not be overwritten by core metadata update_interval_hours.
        let mut src = crate::store::OutboundSource {
            subscription_update_interval: "6h".to_string(),
            ..Default::default()
        };
        let meta_1h = crate::store::OutboundSource {
            subscription_update_interval: "1h".to_string(),
            ..Default::default()
        };
        merge_sub_source_metadata(&mut src, &meta_1h);
        assert_eq!(src.subscription_update_interval, "6h");
        src.subscription_update_interval.clear();
        let meta_4h = crate::store::OutboundSource {
            subscription_update_interval: "4h".to_string(),
            ..Default::default()
        };
        merge_sub_source_metadata(&mut src, &meta_4h);
        assert_eq!(src.subscription_update_interval, "4h");

        // Loopback/unspecified banner pseudo-nodes must be dropped from remote subscriptions.
        let payload = concat!(
            "vless://11111111-1111-4111-8111-111111111111@127.0.0.1:443#Remaining%2015GB\n",
            "vless://11111111-1111-4111-8111-111111111111@0.0.0.0:80#Expire%2020d\n",
            "vless://11111111-1111-4111-8111-111111111111@198.51.100.10:443#DE%20Frankfurt%20%5B15d%20%7C%2010GB%5D\n",
            "vless://11111111-1111-4111-8111-111111111111@198.51.100.11:443#FI%20Helsinki\n",
        );
        let parsed = CoreManager::parse_subscription_payload(payload);
        assert_eq!(parsed.len(), 2);
        assert!(
            parsed
                .iter()
                .all(|n| n.server != "127.0.0.1" && n.server != "0.0.0.0")
        );

        // Dynamic telemetry suffix changes or shuffled order must not trigger core hot-reload.
        let payload_reordered = concat!(
            "vless://11111111-1111-4111-8111-111111111111@198.51.100.11:443#FI%20Helsinki\n",
            "vless://11111111-1111-4111-8111-111111111111@198.51.100.10:443#DE%20Frankfurt%20%5B14d%20%7C%209.5GB%5D\n",
        );
        let parsed_reordered = CoreManager::parse_subscription_payload(payload_reordered);
        assert!(nodes_materially_equal(&parsed, &parsed_reordered));
    }

    #[cfg(feature = "config-history")]
    #[tokio::test]
    async fn test_auto_rollback_marks_failed_revision_and_restores_working_config() {
        #[inline(never)]
        fn clone_store_boxed(
            src: &crate::store::RouterStoreData,
        ) -> Box<crate::store::RouterStoreData> {
            Box::new(src.clone())
        }

        Box::pin(async move {
            let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
            let dir = std::env::temp_dir().join(format!("tachyon_auto_rb_{}", std::process::id()));
            let hist_dir = dir.join("history");
            let _ = std::fs::remove_dir_all(&dir);
            let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
            let mgr = CoreManager::new(Arc::clone(&state));
            mgr.set_manual_stop(true);

            // Commit a working configuration (tun_mtu = 1420) and mark it working.
            let mut s1 = {
                let guard = state.data.read().await;
                clone_store_boxed(&guard)
            };
            s1.settings.tun_mtu = 1420;
            transaction::commit_transaction_boxed_in_history_dir(
                &state,
                s1,
                "save",
                Some(hist_dir.clone()),
            )
            .await
            .expect("commit s1");
            let rev1_id = state.live.read().await.active_revision_id.clone();
            assert!(!rev1_id.is_empty());
            crate::config_history::mark_revision_status_in(
                &hist_dir,
                Some(&rev1_id),
                "working",
                "Проверен",
            )
            .expect("mark rev1 working");

            // Commit a faulty configuration (tun_mtu = 1360) with distinct source to avoid 3s coalescing.
            let mut s2 = {
                let guard = state.data.read().await;
                clone_store_boxed(&guard)
            };
            s2.settings.tun_mtu = 1360;
            transaction::commit_transaction_boxed_in_history_dir(
                &state,
                s2,
                "rollback",
                Some(hist_dir.clone()),
            )
            .await
            .expect("commit s2");
            let rev2_id = state.live.read().await.active_revision_id.clone();
            assert_ne!(rev2_id, rev1_id);
            assert_eq!(state.data.read().await.settings.tun_mtu, 1360);

            let ok = mgr
                .auto_rollback_to_working_config("Сбой проверки конфига", Some(hist_dir.clone()))
                .await
                .expect("auto rollback succeeds");
            assert!(ok);
            assert_eq!(state.data.read().await.settings.tun_mtu, 1420);
            {
                let live = state.live.read().await;
                assert!(!live.lkg_observing);
                assert_eq!(live.last_auto_rollback_reason, "Сбой проверки конфига");
            }

            let list = crate::config_history::list_revisions_in(&hist_dir);
            let failed_rev = list.iter().find(|r| r.id == rev2_id).unwrap();
            assert_eq!(failed_rev.status, "failed");
            assert_eq!(failed_rev.status_reason, "Сбой проверки конфига");

            let rb_rev = list
                .iter()
                .find(|r| r.source == "auto_rollback")
                .expect("auto_rollback revision recorded");
            assert_eq!(rb_rev.status, "working");

            let _ = std::fs::remove_dir_all(&dir);
        })
        .await;
    }

    #[test]
    fn test_core_subscription_custom_headers_and_remote_entry_classification() {
        let mut src = crate::store::OutboundSource {
            id: "sub_test".to_string(),
            source_type: "subscription".to_string(),
            auto_hwid: true,
            hwid: "custom-router-hwid-42".to_string(),
            ..Default::default()
        };
        // Default: no X-HWID or default device headers injected via -H (tachyon-core manages them natively).
        let headers = CoreManager::build_core_subscription_custom_headers(&src);
        assert!(
            headers.is_empty(),
            "expected no extra -H headers by default, got {headers:?}"
        );

        src.custom_device_headers = true;
        src.device_os = "CustomOS".to_string();
        src.accept_language = "en-US".to_string();
        let headers2 = CoreManager::build_core_subscription_custom_headers(&src);
        assert!(
            !headers2
                .iter()
                .any(|(k, _)| k.eq_ignore_ascii_case("x-hwid")),
            "x-hwid must only pass via --hwid, never -H"
        );
        assert!(
            headers2
                .iter()
                .any(|(k, v)| k == "x-device-os" && v == "CustomOS")
        );
        assert!(
            headers2
                .iter()
                .any(|(k, v)| k == "Accept-Language" && v == "en-US")
        );

        assert_eq!(CoreManager::normalize_subscription_user_agent("auto"), "");
        assert_eq!(
            CoreManager::normalize_subscription_user_agent("happ"),
            "Happ/4.6.2"
        );
        assert_eq!(
            CoreManager::normalize_subscription_user_agent("v2rayng"),
            "v2rayNG/2.3.15"
        );
        assert!(CoreManager::is_remote_or_wrapper_sub_entry(
            "happ://add/https://example.com/sub"
        ));
        assert!(CoreManager::is_remote_or_wrapper_sub_entry(
            "https://sub.example.com/m | My Sub"
        ));
        assert!(!CoreManager::is_remote_or_wrapper_sub_entry(
            "vless://uuid@host:443#Node"
        ));
        assert_eq!(
            CoreManager::strip_sub_entry_label("https://sub.example.com/m | My Sub"),
            "https://sub.example.com/m"
        );
        assert!(is_terminal_subscription_fetch_error(
            "HTTP 403 (device limit reached)"
        ));
        assert!(is_terminal_subscription_fetch_error(
            "HTTP 429 Too Many Requests"
        ));
        assert!(!is_terminal_subscription_fetch_error("HTTP 404 Not Found"));

        let mixed_sub = concat!(
            "vless://11111111-1111-4111-8111-111111111111@super-auto.invalid:4659?security=tls#Stub\n",
            "vless://11111111-1111-4111-8111-111111111111@127.0.0.1:443?security=tls#TrafficBanner\n",
            "vless://11111111-1111-4111-8111-111111111111@real.example.org:443?security=tls#RealNode\n",
        );
        let (parsed_nodes, invalid_stubs) =
            CoreManager::parse_subscription_payload_with_stats(mixed_sub);
        assert_eq!(parsed_nodes.len(), 1);
        assert_eq!(parsed_nodes[0].server, "real.example.org");
        assert_eq!(invalid_stubs, 1);
    }

    #[test]
    fn test_custom_local_rulesets_validation_and_sanitize_preservation() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_custom_rs_test_{}",
            crypto_gen::generate_hex(4)
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let valid_json_path = dir.join("media.json");
        std::fs::write(
            &valid_json_path,
            r#"{"version":3,"rules":[{"ip_cidr":["192.0.2.0/24"]}]}"#,
        )
        .unwrap();

        let custom_trs_path = dir.join("user-custom.trs");
        std::fs::write(&custom_trs_path, b"not-a-valid-trs-header").unwrap();

        let bad_json_path = dir.join("broken.json");
        std::fs::write(&bad_json_path, b"{not valid json").unwrap();

        let missing_path = dir.join("does-not-exist.json");

        let mut preserve_cfg = json!({
            "route": {
                "rule_set": [
                    {
                        "tag": "custom-local-user-custom-1234567890ab",
                        "type": "local",
                        "format": "binary",
                        "path": custom_trs_path.to_string_lossy()
                    },
                    {
                        "tag": "custom-local-media-1234567890ab",
                        "type": "local",
                        "format": "source",
                        "path": valid_json_path.to_string_lossy()
                    }
                ]
            }
        });
        CoreManager::sanitize_candidate_local_rulesets(&mut preserve_cfg);
        assert!(
            custom_trs_path.exists(),
            "custom .trs must never be removed"
        );
        assert_eq!(
            preserve_cfg["route"]["rule_set"][0]["path"],
            json!(custom_trs_path.to_string_lossy())
        );

        let ok_cfg = json!({
            "route": {
                "rule_set": [{
                    "tag": "custom-local-media-1234567890ab",
                    "type": "local",
                    "format": "source",
                    "path": valid_json_path.to_string_lossy()
                }]
            }
        });
        assert!(CoreManager::validate_custom_local_rulesets(&ok_cfg).is_ok());

        let missing_cfg = json!({
            "route": {
                "rule_set": [{
                    "tag": "custom-local-missing-1234567890ab",
                    "type": "local",
                    "format": "source",
                    "path": missing_path.to_string_lossy()
                }]
            }
        });
        assert!(CoreManager::validate_custom_local_rulesets(&missing_cfg).is_err());

        let broken_cfg = json!({
            "route": {
                "rule_set": [{
                    "tag": "custom-local-broken-1234567890ab",
                    "type": "local",
                    "format": "source",
                    "path": bad_json_path.to_string_lossy()
                }]
            }
        });
        assert!(CoreManager::validate_custom_local_rulesets(&broken_cfg).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_quarantine_isolates_bad_outbound_and_keeps_siblings() {
        let mut store = crate::store::RouterStoreData::default();
        store.sections.push(crate::store::RoutingSection {
            id: "broken_sec".to_string(),
            label: "Broken".to_string(),
            enabled: true,
            ..Default::default()
        });
        store.sections.push(crate::store::RoutingSection {
            id: "good_sec".to_string(),
            label: "Healthy".to_string(),
            enabled: true,
            ..Default::default()
        });

        let initial_cfg = json!({
            "dns": {
                "servers": [
                    { "type": "udp", "tag": "dns-bootstrap", "server": "77.88.8.8", "server_port": 53 },
                    { "type": "udp", "tag": "dns-remote", "server": "1.1.1.1", "server_port": 53 }
                ],
                "final": "dns-remote"
            },
            "outbounds": [
                { "type": "direct", "tag": "direct" },
                { "type": "vless", "tag": "bad-leaf-1", "server": "bad.example", "server_port": 443 },
                { "type": "vless", "tag": "good-leaf-1", "server": "good.example", "server_port": 443 },
                { "type": "selector", "tag": "sec-broken_sec-out", "outbounds": ["bad-leaf-1"] },
                { "type": "selector", "tag": "sec-good_sec-out", "outbounds": ["good-leaf-1"] }
            ],
            "route": {
                "rules": [
                    { "domain_suffix": ["broken.example"], "outbound": "sec-broken_sec-out" },
                    { "domain_suffix": ["good.example"], "outbound": "sec-good_sec-out" }
                ],
                "final": "direct"
            }
        });

        let (prepared, errs) =
            CoreManager::quarantine_with_checker(&store, initial_cfg, BTreeMap::new(), |cfg| {
                let obs = cfg["outbounds"].as_array().unwrap();
                for (i, ob) in obs.iter().enumerate() {
                    if ob["tag"].as_str() == Some("bad-leaf-1") {
                        return Err(format!("outbounds[{i}]: invalid vless uuid"));
                    }
                }
                Ok(())
            });

        assert!(errs.contains_key("broken_sec"), "errs={errs:?}");
        assert!(!errs.contains_key("good_sec"), "errs={errs:?}");
        assert!(!errs.contains_key("_core_runtime"), "errs={errs:?}");
        let obs = prepared["outbounds"].as_array().unwrap();
        assert!(!obs.iter().any(|o| o["tag"] == "bad-leaf-1"));
        assert!(!obs.iter().any(|o| o["tag"] == "sec-broken_sec-out"));
        assert!(obs.iter().any(|o| o["tag"] == "sec-good_sec-out"));
        let rules = prepared["route"]["rules"].as_array().unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0]["outbound"], json!("sec-good_sec-out"));
    }

    #[test]
    fn test_quarantine_falls_back_to_safe_dns_on_bad_dns() {
        let store = crate::store::RouterStoreData::default();
        let initial_cfg = json!({
            "dns": {
                "servers": [
                    { "type": "https", "tag": "dns-remote", "server": "invalid host", "detour": "broken-sec" }
                ],
                "final": "dns-remote"
            },
            "outbounds": [
                { "type": "direct", "tag": "direct" },
                { "type": "block", "tag": "block" }
            ],
            "route": {
                "rules": [{ "inbound": ["dns-in"], "action": "hijack-dns" }],
                "final": "direct",
                "default_domain_resolver": "dns-remote"
            }
        });

        let (prepared, errs) =
            CoreManager::quarantine_with_checker(&store, initial_cfg, BTreeMap::new(), |cfg| {
                let first_tag = cfg["dns"]["servers"][0]["tag"].as_str().unwrap_or("");
                if first_tag == "dns-remote" {
                    return Err("config: dns.servers[0]: missing host".to_string());
                }
                Ok(())
            });

        assert!(errs.contains_key("_dns"), "errs={errs:?}");
        assert!(!errs.contains_key("_core_runtime"), "errs={errs:?}");
        let servers = prepared["dns"]["servers"].as_array().unwrap();
        assert!(
            servers
                .iter()
                .any(|s| s["tag"] == "dns-bootstrap" && s["server"] == "77.88.8.8")
        );
        assert_eq!(
            prepared["route"]["default_domain_resolver"],
            json!("dns-remote")
        );
    }

    #[test]
    fn test_quarantine_strips_unknown_fields_and_broken_custom_ruleset() {
        let dir =
            std::env::temp_dir().join(format!("tachyon_quarantine_rs_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bad_rs_path = dir.join("broken_custom.json");
        std::fs::write(&bad_rs_path, "{ not json").unwrap();

        let mut store = crate::store::RouterStoreData::default();
        store.sections.push(crate::store::RoutingSection {
            id: "media".to_string(),
            label: "Media".to_string(),
            enabled: true,
            ..Default::default()
        });

        let initial_cfg = json!({
            "outbounds": [
                { "type": "direct", "tag": "direct" },
                { "type": "vless", "tag": "node-1", "tcp_profile": "legacy_bad" },
                { "type": "selector", "tag": "sec-media-out", "outbounds": ["node-1"] }
            ],
            "route": {
                "rule_set": [{
                    "tag": "custom-local-media-1",
                    "type": "local",
                    "format": "source",
                    "path": bad_rs_path.to_string_lossy()
                }],
                "rules": [{
                    "rule_set": ["custom-local-media-1"],
                    "outbound": "sec-media-out"
                }]
            }
        });

        let (prepared, errs) =
            CoreManager::quarantine_with_checker(&store, initial_cfg, BTreeMap::new(), |cfg| {
                if cfg["outbounds"][1].get("tcp_profile").is_some() {
                    return Err("outbounds[1]: json: unknown field \"tcp_profile\"".to_string());
                }
                Ok(())
            });

        assert!(
            prepared["outbounds"][1].get("tcp_profile").is_none(),
            "tcp_profile must be silently stripped"
        );
        assert!(
            errs.contains_key("media"),
            "broken custom local rule_set must be reported against referencing section: {errs:?}"
        );
        assert_eq!(prepared["route"]["rule_set"][0]["format"], json!("source"));
        let stub_path = prepared["route"]["rule_set"][0]["path"].as_str().unwrap();
        let stub_body = std::fs::read_to_string(stub_path).unwrap();
        assert!(stub_body.contains("\"rules\":[]"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_quarantine_falls_back_to_safe_minimal_on_irrecoverable_error() {
        let store = crate::store::RouterStoreData::default();
        let bad_cfg = json!({
            "dns": { "servers": [] },
            "inbounds": [{ "type": "tproxy", "tag": "tproxy-in", "listen": "::", "listen_port": 1602 }],
            "outbounds": [{ "type": "direct", "tag": "direct" }],
            "route": { "rules": [] }
        });

        let (prepared, errs) =
            CoreManager::quarantine_with_checker(&store, bad_cfg, BTreeMap::new(), |cfg| {
                if cfg["dns"]["servers"].as_array().unwrap().len() >= 2 {
                    Ok(())
                } else {
                    Err("fatal experimental error: corrupted store invariant".to_string())
                }
            });

        assert!(errs.contains_key("_core_runtime"), "errs={errs:?}");
        assert_eq!(prepared["route"]["final"], json!("direct"));
        assert_eq!(
            prepared["route"]["default_domain_resolver"],
            json!("dns-remote")
        );
        assert!(prepared["dns"]["servers"].as_array().unwrap().len() >= 3);
        assert!(prepared["experimental"]["clash_api"].is_object());
    }

    #[test]
    fn test_section_errors_persistence_write_read_and_clear() {
        let dir =
            std::env::temp_dir().join(format!("tachyon_sec_err_persist_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let err_path = dir.join("section-errors.json");

        let mut map = BTreeMap::new();
        map.insert("_dns".to_string(), "DNS fallback active".to_string());
        map.insert("youtube".to_string(), "Bad key".to_string());
        CoreManager::write_section_errors_to(&err_path, &map);

        let loaded = CoreManager::read_section_errors_from(&err_path);
        assert_eq!(
            loaded.get("_dns").map(String::as_str),
            Some("DNS fallback active")
        );
        assert_eq!(loaded.get("youtube").map(String::as_str), Some("Bad key"));

        CoreManager::write_section_errors_to(&err_path, &BTreeMap::new());
        assert!(CoreManager::read_section_errors_from(&err_path).is_empty());
        assert!(!err_path.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_resolve_subscription_target_ids_isolates_single_source_and_missing_sentinel() {
        let mut store = crate::store::RouterStoreData::default();
        store.outbound_sources = ["src_a", "src_b", "src_c"]
            .into_iter()
            .map(|id| crate::store::OutboundSource {
                id: id.to_string(),
                source_type: "subscription".to_string(),
                ..Default::default()
            })
            .collect();
        store.sections.push(crate::store::RoutingSection {
            id: "Main".to_string(),
            outbound_source_refs: vec![
                "src_a".to_string(),
                "src_b".to_string(),
                "src_c".to_string(),
            ],
            ..Default::default()
        });

        let single = resolve_subscription_target_ids(&store, "src_b").expect("single target set");
        assert_eq!(single.len(), 1);
        assert!(single.contains("src_b"));
        assert!(!single.contains("src_a"));
        assert!(!single.contains("src_c"));

        let missing = resolve_subscription_target_ids(&store, "__missing_subscription_index__:99")
            .expect("missing sentinel must stay non-all");
        assert_eq!(missing.len(), 1);
        assert!(missing.contains("__missing_subscription_index__:99"));
        assert!(
            store
                .outbound_sources
                .iter()
                .all(|s| !missing.contains(&s.id))
        );
    }

    #[test]
    fn test_should_tick_lkg_promotion_suppressed_by_safe_minimal_or_drift() {
        let mut live = crate::store::LiveTelemetry {
            lkg_observing: true,
            ..Default::default()
        };
        assert!(should_tick_lkg_promotion(&live, true, false));

        live.safe_minimal_active = true;
        assert!(!should_tick_lkg_promotion(&live, true, false));

        live.safe_minimal_active = false;
        live.config_drift = true;
        assert!(!should_tick_lkg_promotion(&live, true, false));
    }

    #[tokio::test]
    async fn test_stop_for_shutdown_does_not_write_manual_stop_marker() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_shutdown_stop_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let state = crate::store::AppState::load_or_create(dir.join("tachyon-state.json")).unwrap();
        let core = CoreManager::new(Arc::clone(&state));
        let _ = std::fs::remove_file(core.manual_stop_marker_path());

        core.stop_for_shutdown().await.unwrap();
        assert!(!core.manual_stop_marker_path().exists());
        assert!(!core.is_manually_stopped());

        core.stop().await.unwrap();
        assert!(core.manual_stop_marker_path().exists());
        assert!(core.is_manually_stopped());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_drain_core_log_stream_handles_invalid_utf8_and_long_lines() {
        use tokio::io::AsyncWriteExt as _;
        let dir = std::env::temp_dir().join(format!(
            "tachyon_log_drain_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let state = crate::store::AppState::load_or_create(dir.join("store.json")).unwrap();
        let (mut writer, reader) = tokio::io::duplex(64 * 1024);
        let st_clone = Arc::clone(&state);
        let task = tokio::spawn(CoreManager::drain_core_log_stream_to_file(
            reader, st_clone, None,
        ));

        writer.write_all(b"bad-utf8:\xff\xfe:ok\n").await.unwrap();
        let huge = vec![b'x'; 24 * 1024];
        writer.write_all(&huge).await.unwrap();
        writer.write_all(b"\nafter-huge\n").await.unwrap();
        drop(writer);
        task.await.unwrap();

        let logs = state.live.read().await.recent_logs.clone();
        assert!(
            logs.iter()
                .any(|l| l.contains("bad-utf8:") && l.contains(":ok"))
        );
        assert!(logs.iter().any(|l| l.ends_with("[truncated]")));
        assert!(logs.iter().any(|l| l.contains("after-huge")));
        assert!(!CoreManager::is_allowed_cache_path(Path::new(
            "/tmp/../etc/shadow"
        )));
        assert!(!CoreManager::is_allowed_cache_path(Path::new(
            "relative/cache.db"
        )));
        assert!(CoreManager::is_allowed_cache_path(Path::new(
            "/var/run/tachyon/cache.db"
        )));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_device_limit_zero_ip_stub_counted_as_degraded_and_hwid_strip_headers() {
        let zero_ip_sub = "vless://11111111-1111-4111-8111-111111111111@0.0.0.0:1?security=none#%D0%9B%D0%B8%D0%BC%D0%B8%D1%82\n";
        let (nodes, stubs) = CoreManager::parse_subscription_payload_with_stats(zero_ip_sub);
        assert!(nodes.is_empty());
        assert_eq!(stubs, 1);

        let src = crate::store::OutboundSource {
            id: "sub_hwid".to_string(),
            source_type: "subscription".to_string(),
            auto_hwid: true,
            ..Default::default()
        };
        let custom_hdrs = CoreManager::build_core_subscription_custom_headers(&src);
        assert!(!custom_hdrs.iter().any(|(k, _)| {
            matches!(
                k.as_str(),
                "x-hwid" | "x-device-os" | "x-ver-os" | "x-device-model"
            )
        }));
    }

    #[test]
    fn test_quarantine_skips_single_broken_node_and_preserves_multi_node_section() {
        let mut store = crate::store::RouterStoreData::default();
        store.sections.clear();
        store.sections.push(crate::store::RoutingSection {
            id: "Gneral".to_string(),
            label: "General".to_string(),
            enabled: true,
            ..Default::default()
        });

        let initial_cfg = json!({
            "dns": {
                "servers": [
                    { "type": "udp", "tag": "dns-bootstrap", "server": "77.88.8.8", "server_port": 53 },
                    { "type": "udp", "tag": "dns-remote", "server": "1.1.1.1", "server_port": 53 }
                ],
                "final": "dns-remote"
            },
            "outbounds": [
                { "type": "direct", "tag": "direct" },
                { "type": "vless", "tag": "PROM Good", "server": "198.51.100.1", "server_port": 443 },
                { "type": "vless", "tag": "PROM Bad", "server": "198.51.100.2", "server_port": 443 },
                {
                    "type": "selector",
                    "tag": "sel-Gneral",
                    "default": "PROM Bad",
                    "outbounds": ["PROM Bad", "PROM Good"]
                }
            ],
            "route": {
                "rules": [
                    { "rule_set": ["trs-geoblock"], "outbound": "sel-Gneral" }
                ],
                "final": "direct"
            }
        });

        let (prepared, errs) =
            CoreManager::quarantine_with_checker(&store, initial_cfg, BTreeMap::new(), |cfg| {
                let obs = cfg["outbounds"].as_array().unwrap();
                for (i, ob) in obs.iter().enumerate() {
                    if ob["tag"].as_str() == Some("PROM Bad") {
                        return Err(format!(
                            "check: initialize outbound[{i}] vless[PROM Bad]: invalid public_key"
                        ));
                    }
                }
                Ok(())
            });

        assert!(
            !errs.contains_key("Gneral"),
            "working section must not be marked broken when only 1 leaf is skipped: {errs:?}"
        );
        let obs = prepared["outbounds"].as_array().unwrap();
        assert!(!obs.iter().any(|o| o["tag"] == "PROM Bad"));
        assert!(obs.iter().any(|o| o["tag"] == "PROM Good"));
        let sel = obs
            .iter()
            .find(|o| o["tag"] == "sel-Gneral")
            .expect("sel-Gneral must stay active");
        assert_eq!(sel["outbounds"], json!(["PROM Good"]));
        assert_eq!(sel["default"], json!("PROM Good"));
        assert_eq!(
            prepared["route"]["rules"][0]["outbound"],
            json!("sel-Gneral")
        );
    }

    #[test]
    fn test_rotate_core_log_on_start_moves_previous_log_and_writes_header() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_core_log_rot_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let log_path = dir.join("tachyon-core.log");
        let prev_path = dir.join("tachyon-core.log.prev");
        std::fs::write(&log_path, "2026-11-22 stale entry\n").unwrap();

        let created = CoreManager::rotate_core_log_on_start(&dir);
        assert_eq!(created, log_path);
        assert!(prev_path.exists());
        assert_eq!(
            std::fs::read_to_string(&prev_path).unwrap(),
            "2026-11-22 stale entry\n"
        );
        let cur = std::fs::read_to_string(&log_path).unwrap();
        assert!(cur.contains("tachyon-core started"));
        assert!(!cur.contains("stale entry"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_service_autostart_enabled_for_openwrt_and_entware() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_autostart_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let rc_d = dir.join("rc.d");
        std::fs::create_dir_all(&rc_d).unwrap();
        let init_script = dir.join("S99tachyon");

        // OpenWrt: requires S*tachyon in rc.d
        assert!(!CoreManager::service_autostart_enabled_for(
            crate::platform::PlatformKind::OpenWrt,
            &init_script,
            &rc_d
        ));
        std::fs::write(rc_d.join("S99tachyon"), "#!/bin/sh\n").unwrap();
        assert!(CoreManager::service_autostart_enabled_for(
            crate::platform::PlatformKind::OpenWrt,
            &init_script,
            &rc_d
        ));

        // Entware: requires init_script file (and executable on Unix)
        assert!(!CoreManager::service_autostart_enabled_for(
            crate::platform::PlatformKind::KeeneticEntware,
            &init_script,
            &rc_d
        ));
        std::fs::write(&init_script, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&init_script, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert!(!CoreManager::service_autostart_enabled_for(
                crate::platform::PlatformKind::KeeneticEntware,
                &init_script,
                &rc_d
            ));
            std::fs::set_permissions(&init_script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert!(CoreManager::service_autostart_enabled_for(
            crate::platform::PlatformKind::KeeneticEntware,
            &init_script,
            &rc_d
        ));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_subscription_bom_comments_double_b64_utf16_wg_and_unwrap() {
        use base64::engine::general_purpose::{
            STANDARD_NO_PAD as B64_STD_NO_PAD, URL_SAFE_NO_PAD as B64_URL,
        };
        // 1. UTF-8 BOM + metadata comments with `://` before Base64 payload
        let inner_uris = "vless://11111111-1111-4111-8111-111111111111@de.example.org:443?security=REALITY&pbk=YWJjZGVmZ2hpamtsbW5vcHFyc3R1dnd4eXowMTIzNDU=&flow=xtls-rprx-vision-udp443#DE%2BNode\n\
                          ss://YWVzLTI1Ni1nY206dGVzdCt4eXo=@198.51.100.7:8388#SS+2022";
        let b64_inner = B64_STD.encode(inner_uris.as_bytes());
        let with_bom_and_comments = format!(
            "\u{feff}#profile-title: base64:{}\n#support-url: https://t.me/test\n#subscription-userinfo: upload=10; download=20; total=100; expire=1900000000\n\n{}\n# footer comment",
            B64_STD.encode("TestSub".as_bytes()),
            b64_inner
        );
        let parsed = CoreManager::parse_subscription_payload(&with_bom_and_comments);
        assert_eq!(
            parsed.len(),
            2,
            "BOM + comment headers must not break Base64"
        );
        assert_eq!(parsed[0].tag, "DE+Node");
        assert_eq!(parsed[0].outbound_json["flow"], "xtls-rprx-vision");
        assert_eq!(parsed[0].outbound_json["tls"]["reality"]["enabled"], true);
        assert_eq!(parsed[1].outbound_json["password"], "test+xyz");

        // 2. URL-safe Base64 without padding, double Base64, percent-encoded Base64
        let urlsafe_nopad = B64_URL.encode(inner_uris.as_bytes());
        assert_eq!(
            CoreManager::parse_subscription_payload(&urlsafe_nopad).len(),
            2
        );
        let double_b64 = B64_STD_NO_PAD.encode(urlsafe_nopad.as_bytes());
        assert_eq!(
            CoreManager::parse_subscription_payload(&double_b64).len(),
            2
        );
        let pct_b64 = b64_inner
            .replace('+', "%2B")
            .replace('/', "%2F")
            .replace('=', "%3D");
        assert_eq!(CoreManager::parse_subscription_payload(&pct_b64).len(), 2);

        // 3. UTF-16 LE BOM
        let mut utf16_bytes = vec![0xFFu8, 0xFEu8];
        for unit in inner_uris.encode_utf16() {
            utf16_bytes.extend_from_slice(&unit.to_le_bytes());
        }
        let utf16_text = decode_text_lossy_with_bom(&utf16_bytes);
        assert_eq!(
            CoreManager::parse_subscription_payload(&utf16_text).len(),
            2
        );

        // 4. WireGuard / AmneziaWG .conf INI
        let wg_conf = "[Interface]\nPrivateKey = AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\nAddress = 10.8.0.2/32\nJc = 4\n[Peer]\nPublicKey = BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=\nEndpoint = wg.example.org:51820\n";
        let wg_nodes = CoreManager::parse_subscription_payload(wg_conf);
        assert_eq!(wg_nodes.len(), 1);
        assert_eq!(wg_nodes[0].protocol, "wireguard");
        assert_eq!(wg_nodes[0].outbound_json["jc"], 4);

        // 5. Deep-link unwrap formats
        assert_eq!(
            CoreManager::unwrap_subscription_entry("happ://add/https%3A%2F%2Fsub.example.com%2Fx"),
            "https://sub.example.com/x"
        );
        assert_eq!(
            CoreManager::unwrap_subscription_entry("v2raytun://import/https://sub.example.com/v"),
            "https://sub.example.com/v"
        );
        assert_eq!(
            CoreManager::unwrap_subscription_entry("incy://add/https://sub.example.com/i"),
            "https://sub.example.com/i"
        );
        assert_eq!(
            CoreManager::unwrap_subscription_entry("hiddify://import/https://sub.example.com/h"),
            "https://sub.example.com/h"
        );
        assert_eq!(
            CoreManager::unwrap_subscription_entry(
                "clash://install-config?url=https%3A%2F%2Fsub.example.com%2Fc"
            ),
            "https://sub.example.com/c"
        );
        assert_eq!(
            CoreManager::unwrap_subscription_entry(
                "sing-box://import-remote-profile?url=https%3A%2F%2Fsub.example.com%2Fsb"
            ),
            "https://sub.example.com/sb"
        );
        assert_eq!(
            CoreManager::unwrap_subscription_entry("ssconf://outline.example.com/key"),
            "https://outline.example.com/key"
        );
        let sub_b64 = format!("sub://{}", B64_URL.encode(b"https://sub.example.com/s"));
        assert_eq!(
            CoreManager::unwrap_subscription_entry(&sub_b64),
            "https://sub.example.com/s"
        );
        assert_eq!(
            CoreManager::unwrap_subscription_entry("https://sub.example.com/m | My Sub"),
            "https://sub.example.com/m"
        );

        // 6. Chained LF HTTP response headers
        let chained = b"HTTP/1.1 200 Connection established\n\nHTTP/1.1 302 Found\nLocation: https://b\n\nHTTP/1.1 403 Forbidden\nX-Hwid-Not-Supported: true\n\nblocked";
        let (hdrs, body, code) = split_http_response_bytes(chained);
        assert_eq!(code, 403);
        assert_eq!(body, b"blocked");
        assert!(hdrs.contains("X-Hwid-Not-Supported: true"));

        // 7. Unsupported client banner stubs counted
        let stub_sub = "vless://11111111-1111-4111-8111-111111111111@stub.example.org:443#%D0%9A%D0%BB%D0%B8%D0%B5%D0%BD%D1%82%20%D0%BD%D0%B5%20%D0%BF%D0%BE%D0%B4%D0%B4%D0%B5%D1%80%D0%B6%D0%B8%D0%B2%D0%B0%D0%B5%D1%82%D1%81%D1%8F\nvless://11111111-1111-4111-8111-111111111111@127.0.0.1:443#%D0%A1%D0%BA%D0%B0%D1%87%D0%B0%D0%B9%D1%82%D0%B5%20Happ";
        let (kept, dropped) = CoreManager::parse_subscription_payload_with_stats(stub_sub);
        assert!(kept.is_empty());
        assert_eq!(dropped, 2);

        // 8. Selectel/Remnawave `#App not supported` stub on both 0.0.0.0:1 and dummy host
        let app_stub_b64 = "dmxlc3M6Ly8wMDAwMDAwMC0wMDAwLTAwMDAtMDAwMC0wMDAwMDAwMDAwMDBAMC4wLjAuMDoxP2VuY3J5cHRpb249bm9uZSZ0eXBlPXRjcCZzZWN1cml0eT1ub25lI0FwcCUyMG5vdCUyMHN1cHBvcnRlZA==";
        let (kept_app_stub, dropped_app_stub) =
            CoreManager::parse_subscription_payload_with_stats(app_stub_b64);
        assert!(kept_app_stub.is_empty());
        assert_eq!(dropped_app_stub, 1);

        let dummy_host_app_stub = "vless://00000000-0000-0000-0000-000000000000@stub.example.org:443?encryption=none&type=tcp&security=none#App%20not%20supported";
        let (kept_dummy_stub, dropped_dummy_stub) =
            CoreManager::parse_subscription_payload_with_stats(dummy_host_app_stub);
        assert!(kept_dummy_stub.is_empty());
        assert_eq!(dropped_dummy_stub, 1);
    }

    #[test]
    fn test_effective_core_memory_limit_mb_issue_487() {
        assert_eq!(
            CoreManager::effective_core_memory_limit_mb(200, Some(128 * 1024)),
            200
        );
        assert_eq!(
            CoreManager::effective_core_memory_limit_mb(0, Some(64 * 1024)),
            64
        );
        assert_eq!(
            CoreManager::effective_core_memory_limit_mb(0, Some(128 * 1024)),
            64
        );
        assert_eq!(
            CoreManager::effective_core_memory_limit_mb(0, Some(256 * 1024)),
            128
        );
        assert_eq!(
            CoreManager::effective_core_memory_limit_mb(0, Some(319 * 1024)),
            159
        );
        assert_eq!(
            CoreManager::effective_core_memory_limit_mb(0, Some(485 * 1024)),
            135
        );
        assert_eq!(
            CoreManager::effective_core_memory_limit_mb(0, Some(512 * 1024)),
            143
        );
        assert_eq!(
            CoreManager::effective_core_memory_limit_mb(0, Some(1024 * 1024)),
            0
        );
        assert_eq!(CoreManager::effective_core_memory_limit_mb(0, None), 0);

        let mut cmd = tokio::process::Command::new("tachyon-core");
        CoreManager::configure_core_spawn_command(&mut cmd, true, 128);
        let envs: Vec<(String, Option<String>)> = cmd
            .as_std()
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|val| val.to_string_lossy().into_owned()),
                )
            })
            .collect();
        assert!(envs.contains(&("TACHYON_MEMLIMIT_MB".to_string(), Some("128".to_string()))));
        assert!(!envs.iter().any(|(k, _)| k == "GOMEMLIMIT"));
    }

    #[test]
    fn test_clash_selector_candidates_skips_urltest_and_fallback_pr_510() {
        let proxies = json!({
            "proxies": {
                "sel-Main": { "type": "Selector", "all": ["bal-Main-auto", "NodeA"] },
                "bal-Main-auto": { "type": "URLTest", "all": ["NodeA", "NodeB"] },
                "Main": { "type": "Fallback", "all": ["NodeA", "NodeB"] }
            }
        });
        assert_eq!(
            CoreManager::clash_selector_candidates("Main", &["auto".to_string()], Some(&proxies)),
            vec!["sel-Main".to_string()]
        );
        assert_eq!(
            CoreManager::clash_selector_candidates("Main", &["auto".to_string()], None),
            vec![
                "sel-Main".to_string(),
                "Main".to_string(),
                "Main-out".to_string(),
            ]
        );

        let proxies_with_sel_bal = json!({
            "proxies": {
                "sel-Main": { "type": "Selector", "all": ["bal-Main-sel", "NodeA", "NodeB"] },
                "bal-Main-sel": { "type": "Selector", "all": ["NodeA", "NodeB"] }
            }
        });
        assert_eq!(
            CoreManager::clash_selector_candidates(
                "Main",
                &["sel".to_string()],
                Some(&proxies_with_sel_bal)
            ),
            vec!["sel-Main".to_string(), "bal-Main-sel".to_string()]
        );
    }

    #[test]
    fn adopt_runtime_selector_state_takes_selection_from_core_runtime() {
        // External PUT /proxies/sel-* changed only the Core runtime; the store
        // still holds the old tag. Apply must adopt the runtime value instead
        // of regenerating the config with the stale one.
        let mut d = crate::store::RouterStoreData::default();
        d.sections.clear();
        d.sections.push(crate::store::RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            active_selected_tag: "OldNode".to_string(),
            ..Default::default()
        });
        d.sections.push(crate::store::RoutingSection {
            id: "Off".to_string(),
            enabled: false,
            active_selected_tag: "KeepMe".to_string(),
            ..Default::default()
        });
        let proxies = json!({
            "proxies": {
                "sel-Main": { "type": "Selector", "now": "NewNode", "all": ["NewNode", "OldNode"] },
                "sel-Off": { "type": "Selector", "now": "OtherNode", "all": ["OtherNode"] }
            }
        });

        let changed = CoreManager::adopt_runtime_selector_state(&mut d, &proxies);
        assert_eq!(
            changed,
            vec![("Main".to_string(), "NewNode".to_string())],
            "enabled section must adopt the runtime selection"
        );
        assert_eq!(d.sections[0].active_selected_tag, "NewNode");
        assert_eq!(
            d.sections[1].active_selected_tag, "KeepMe",
            "disabled sections must not be touched"
        );

        // No divergence -> no changes, no writes.
        let again = CoreManager::adopt_runtime_selector_state(&mut d, &proxies);
        assert!(again.is_empty(), "idempotent sync must report no changes");

        // Non-selector groups and missing entries are ignored.
        let not_selector = json!({"proxies": {"Main": {"type": "Fallback", "now": "X"}}});
        let mut d2 = crate::store::RouterStoreData::default();
        d2.sections.clear();
        d2.sections.push(crate::store::RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            active_selected_tag: "OldNode".to_string(),
            ..Default::default()
        });
        let unchanged = CoreManager::adopt_runtime_selector_state(&mut d2, &not_selector);
        assert!(unchanged.is_empty());
        assert_eq!(d2.sections[0].active_selected_tag, "OldNode");
    }

    #[test]
    fn adopt_runtime_selector_state_ignores_stale_renamed_masque_tag() {
        const PRIV1: &str = "MHcCAQEEIOd1qcwKASKZvJb1uDMVnmaIysWqdGoALfrCSnbKcuDIoAoGCCqGSM49AwEHoUQDQgAE2GhRYmZqGqYy6FMv1Lm8GFLFFP3wiGLd81r8+JguIDITzOL293GUkdrLQdBAdu43GY89iH40I/Me72aCh8GKQw==";
        const PUB1: &str = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE2GhRYmZqGqYy6FMv1Lm8GFLFFP3wiGLd81r8+JguIDITzOL293GUkdrLQdBAdu43GY89iH40I/Me72aCh8GKQw==";
        const PRIV2: &str = "MHcCAQEEIMNOrLCYlFD7TROC2drDrarmI6DnrLDCzqJJ7zYlIBGcoAoGCCqGSM49AwEHoUQDQgAEY2H4RoLQA0qtqxrrSYcx8OqFI6wpLm2ecrC/zRzftjh/tzMatJ3j8IcQ73OgGlz0/sxZIfAonBZ2FvKGDZwpxA==";
        const PUB2: &str = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEY2H4RoLQA0qtqxrrSYcx8OqFI6wpLm2ecrC/zRzftjh/tzMatJ3j8IcQ73OgGlz0/sxZIfAonBZ2FvKGDZwpxA==";

        let mk_entry = |name: &str, ip: &str, priv_k: &str, pub_k: &str| {
            serde_json::json!({
                "name": name,
                "server": ip,
                "server_port": 4443,
                "profile": "cloudflare",
                "private_key": priv_k,
                "public_key": pub_k,
                "ip": "172.16.0.2/32",
                "mtu": 1280,
                "vhttp": "auto"
            })
            .to_string()
        };

        let mut d = crate::store::RouterStoreData::default();
        d.sections.clear();
        d.outbound_sources.push(crate::store::OutboundSource {
            id: "src_mq".to_string(),
            enabled: true,
            name: "MASQUE".to_string(),
            source_type: "masque".to_string(),
            masque_configs: vec![
                mk_entry("Edge-AMS-Renamed", "162.159.198.1", PRIV1, PUB1),
                mk_entry("warp-FRA", "162.159.198.2", PRIV2, PUB2),
            ],
            ..Default::default()
        });
        d.sections.push(crate::store::RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            outbound_source_refs: vec!["src_mq".to_string()],
            active_selected_tag: "Edge-AMS-Renamed".to_string(),
            ..Default::default()
        });

        // Old running Core still reports the pre-rename tag "SingleScalar".
        let stale_proxies = json!({
            "proxies": {
                "sel-Main": {
                    "type": "Selector",
                    "now": "SingleScalar",
                    "all": ["SingleScalar", "warp-FRA"]
                }
            }
        });
        let changed = CoreManager::adopt_runtime_selector_state(&mut d, &stale_proxies);
        assert!(
            changed.is_empty(),
            "stale pre-rename runtime tag must not overwrite renamed active_selected_tag"
        );
        assert_eq!(d.sections[0].active_selected_tag, "Edge-AMS-Renamed");

        // When runtime reports a tag that actually exists in the new selector, adopt it normally.
        let valid_proxies = json!({
            "proxies": {
                "sel-Main": {
                    "type": "Selector",
                    "now": "warp-FRA",
                    "all": ["Edge-AMS-Renamed", "warp-FRA"]
                }
            }
        });
        let changed_valid = CoreManager::adopt_runtime_selector_state(&mut d, &valid_proxies);
        assert_eq!(
            changed_valid,
            vec![("Main".to_string(), "warp-FRA".to_string())]
        );
        assert_eq!(d.sections[0].active_selected_tag, "warp-FRA");
    }

    #[tokio::test]
    async fn test_clash_request_raw_and_restore_saved_selectors_skip_unready_or_unchanged() {
        let mock = Arc::new(MockClashState::default());
        let (port, srv_handle) = spawn_test_mock_clash_server(Arc::clone(&mock)).await;

        let dir = std::env::temp_dir().join(format!(
            "tachyon_raw_sel_test_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let cfg_file = dir.join("core-cfg.json");
        std::fs::write(
            &cfg_file,
            json!({
                "experimental": {
                    "clash_api": {
                        "external_controller": format!("127.0.0.1:{port}"),
                        "secret": ""
                    }
                }
            })
            .to_string(),
        )
        .expect("write cfg");
        let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
        {
            let mut d = state.data.write().await;
            d.settings.clash_api_addr = format!("127.0.0.1:{port}");
            d.settings.clash_api_secret.clear();
            d.settings.core_config_path = cfg_file.to_string_lossy().to_string();
            d.sections[0].enabled = true;
            d.sections[0].active_selected_tag = "NodeA".to_string();
        }
        let mgr = CoreManager::new(Arc::clone(&state));
        let raw = mgr
            .clash_request_raw("GET", "/connections", None)
            .await
            .expect("clash_request_raw GET /connections");
        let parsed: Value = serde_json::from_str(&raw).expect("valid raw json");
        assert!(parsed.get("connections").is_some());

        // When Clash API is unreachable, restore_saved_selectors must abort instead of blasting PUTs.
        let closed_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind closed port");
        let closed_port = closed_listener.local_addr().unwrap().port();
        drop(closed_listener);
        let closed_cfg = dir.join("closed-cfg.json");
        std::fs::write(
            &closed_cfg,
            json!({
                "experimental": {
                    "clash_api": {
                        "external_controller": format!("127.0.0.1:{closed_port}"),
                        "secret": ""
                    }
                }
            })
            .to_string(),
        )
        .expect("write closed cfg");
        {
            let mut d = state.data.write().await;
            d.settings.clash_api_addr = format!("127.0.0.1:{closed_port}");
            d.settings.core_config_path = closed_cfg.to_string_lossy().to_string();
        }
        CoreManager::invalidate_clash_cred_cache();
        let snap = state.data.read().await.clone();
        let started = Instant::now();
        mgr.restore_saved_selectors(&snap).await;
        assert!(started.elapsed() < Duration::from_secs(3));

        // Startup IPv6 resync helper triggers only when effective state changed AND config does not match.
        assert!(!CoreManager::should_resync_startup_ipv6(
            crate::store::EffectiveIpv6State::TunnelOverV4,
            crate::store::EffectiveIpv6State::TunnelOverV4,
            false
        ));
        assert!(!CoreManager::should_resync_startup_ipv6(
            crate::store::EffectiveIpv6State::Disabled,
            crate::store::EffectiveIpv6State::Full,
            true
        ));
        assert!(CoreManager::should_resync_startup_ipv6(
            crate::store::EffectiveIpv6State::Disabled,
            crate::store::EffectiveIpv6State::Full,
            false
        ));

        srv_handle.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_net_stack_fingerprint_stable_across_non_net_changes_and_fast_kill() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_fp_kill_test_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
        let mgr = CoreManager::new(Arc::clone(&state));
        let d1 = state.data.read().await.clone();
        let mut d2 = d1.clone();
        d2.sections[0].active_selected_tag = "NodeX".to_string();
        assert_eq!(
            CoreManager::compute_net_stack_fingerprint(&d1, false, false),
            CoreManager::compute_net_stack_fingerprint(&d2, false, false),
        );
        d2.settings.tcp_bbr = !d1.settings.tcp_bbr;
        assert_ne!(
            CoreManager::compute_net_stack_fingerprint(&d1, false, false),
            CoreManager::compute_net_stack_fingerprint(&d2, false, false),
        );

        let child = spawn_dummy_long_process();
        *mgr.proc.lock().await = Some((child, Instant::now()));
        assert!(mgr.has_spawned_child().await);
        mgr.force_kill_spawned_child_fast().await;
        assert!(!mgr.has_spawned_child().await);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_resolve_warp_registration_transports_and_curl_args() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_warp_transports_test_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let cfg_path = dir.join("core-config.json");
        std::fs::write(
            &cfg_path,
            json!({
                "inbounds": [
                    { "tag": "service-mixed-in", "listen_port": 4534 },
                    { "tag": "warp-reg-in", "listen_port": 4536 }
                ]
            })
            .to_string(),
        )
        .expect("write cfg");

        let mut store = crate::store::RouterStoreData::default();
        store.sections.push(crate::store::RoutingSection {
            id: "sec_vpn".to_string(),
            enabled: true,
            label: "VPN".to_string(),
            action: "proxy".to_string(),
            mixed_proxy_enabled: true,
            mixed_proxy_port: 10808,
            ..Default::default()
        });
        store.sections.push(crate::store::RoutingSection {
            id: "sec_wg".to_string(),
            enabled: true,
            label: "WG".to_string(),
            action: "interface".to_string(),
            output_interface: "wg0".to_string(),
            mixed_proxy_enabled: true,
            mixed_proxy_port: 10809,
            ..Default::default()
        });

        // 1. Section with warp-reg-in and mixed_proxy_port
        store.settings.warp_proxy_section = "sec_vpn".to_string();
        let (try_direct, transports) = resolve_warp_registration_transports(&store, &cfg_path);
        assert!(!try_direct);
        assert_eq!(
            transports,
            vec![
                WarpRegTransport::Proxy("http://127.0.0.1:4536".to_string()),
                WarpRegTransport::Proxy("http://127.0.0.1:10808".to_string()),
            ]
        );

        // 2. Config without warp-reg-in uses section mixed_proxy_port + interface
        store.settings.warp_proxy_section = "sec_wg".to_string();
        let cfg_no_warp_in = dir.join("core-config-no-warp.json");
        std::fs::write(
            &cfg_no_warp_in,
            json!({
                "inbounds": [
                    { "tag": "service-mixed-in", "listen_port": 4534 }
                ]
            })
            .to_string(),
        )
        .expect("write cfg2");
        let (try_direct2, transports2) =
            resolve_warp_registration_transports(&store, &cfg_no_warp_in);
        assert!(!try_direct2);
        assert_eq!(
            transports2,
            vec![
                WarpRegTransport::Proxy("http://127.0.0.1:10809".to_string()),
                WarpRegTransport::Interface("wg0".to_string()),
            ]
        );

        // 3. Explicit OS network interface (netif:awg0)
        store.settings.warp_proxy_section = "netif:awg0".to_string();
        let (try_direct3, transports3) =
            resolve_warp_registration_transports(&store, &cfg_no_warp_in);
        assert!(!try_direct3);
        assert_eq!(
            transports3,
            vec![WarpRegTransport::Interface("awg0".to_string())]
        );

        // 4. Empty setting -> direct core API + service-mixed-in + up to 2 section proxies + Direct
        store.settings.warp_proxy_section.clear();
        let (try_direct4, transports4) =
            resolve_warp_registration_transports(&store, &cfg_no_warp_in);
        assert!(try_direct4);
        assert_eq!(
            transports4,
            vec![
                WarpRegTransport::Proxy("http://127.0.0.1:4534".to_string()),
                WarpRegTransport::Proxy("http://127.0.0.1:10808".to_string()),
                WarpRegTransport::Proxy("http://127.0.0.1:10809".to_string()),
                WarpRegTransport::Direct,
            ]
        );

        // 5. Explicit direct
        store.settings.warp_proxy_section = "direct".to_string();
        let (try_direct5, transports5) =
            resolve_warp_registration_transports(&store, &cfg_no_warp_in);
        assert!(try_direct5);
        assert_eq!(transports5, vec![WarpRegTransport::Direct]);

        let proxy_args = build_warp_curl_args(
            "{}",
            "https://api.cloudflareclient.com/v0a5641/reg",
            &WarpRegTransport::Proxy("http://127.0.0.1:4536".to_string()),
        );
        assert!(
            proxy_args
                .windows(2)
                .any(|w| w == ["--proxy", "http://127.0.0.1:4536"])
        );
        assert_eq!(
            proxy_args.last().map(String::as_str),
            Some("https://api.cloudflareclient.com/v0a5641/reg")
        );

        let iface_args = build_warp_curl_args(
            "{}",
            "https://api.cloudflareclient.com/v0a2158/reg",
            &WarpRegTransport::Interface("wg0".to_string()),
        );
        assert!(iface_args.windows(2).any(|w| w == ["--interface", "wg0"]));

        let direct_args = build_warp_curl_args(
            "{}",
            "https://api.cloudflareclient.com/v0a2158/reg",
            &WarpRegTransport::Direct,
        );
        assert!(
            !direct_args
                .iter()
                .any(|a| a == "--proxy" || a == "--interface")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_should_force_restart_after_hot_reload_on_stale_core_digest() {
        assert!(should_force_restart_after_hot_reload(
            "core-old",
            Some("core-old"),
            "desired-old",
            "desired-new",
        ));
        assert!(!should_force_restart_after_hot_reload(
            "core-old",
            Some("core-new"),
            "desired-old",
            "desired-new",
        ));
        assert!(!should_force_restart_after_hot_reload(
            "core-old",
            Some("core-old"),
            "desired-same",
            "desired-same",
        ));
        assert!(!should_force_restart_after_hot_reload(
            "core-old",
            None,
            "desired-old",
            "desired-new",
        ));
    }

    #[test]
    fn test_parse_connections_summary_json_matches_value_dom_across_edge_cases() {
        let reference = |raw: &str| -> Result<(u64, u64, usize), ()> {
            let v: Value = serde_json::from_str(raw).map_err(|_| ())?;
            Ok((
                v.get("uploadTotal").and_then(Value::as_u64).unwrap_or(0),
                v.get("downloadTotal").and_then(Value::as_u64).unwrap_or(0),
                v.get("connections")
                    .and_then(Value::as_array)
                    .map(Vec::len)
                    .unwrap_or(0),
            ))
        };

        let samples = [
            "",
            "{",
            "{\"uploadTotal\":12",
            "null",
            "[]",
            "\"str\"",
            "42",
            "{}",
            "{\"uploadTotal\":null,\"downloadTotal\":null,\"connections\":null}",
            "{\"uploadTotal\":\"bad\",\"downloadTotal\":true,\"connections\":123}",
            "{\"uploadTotal\":-5,\"downloadTotal\":12.5,\"connections\":{\"a\":1},\"extra\":[1,2]}",
            "{\"uploadTotal\":100,\"uploadTotal\":555,\"downloadTotal\":200,\"downloadTotal\":777,\"connections\":[{\"id\":\"1\"},{\"id\":\"2\"}]}",
            "{\"connections\":[{\"rule\":\"Кириллица 🛡️ \\\"quoted\\\" [brackets]\"}],\"downloadTotal\":999,\"uploadTotal\":111}",
        ];
        for raw in samples {
            let got = try_parse_connections_summary_json(raw).map_err(|_| ());
            let exp = reference(raw);
            assert_eq!(got, exp, "differential mismatch on input: {raw}");
            assert_eq!(
                parse_connections_summary_json(raw),
                exp.unwrap_or((0, 0, 0))
            );
        }

        // Large 1000-connection synthetic payload differential check
        let mut big = String::from(
            "{\"uploadTotal\":123456789,\"downloadTotal\":987654321,\"connections\":[",
        );
        for i in 0..1000 {
            if i > 0 {
                big.push(',');
            }
            big.push_str(&format!(
                "{{\"id\":\"c-{i}\",\"chains\":[\"sec_000\"],\"metadata\":{{\"host\":\"h-{i}.example\",\"port\":\"443\"}}}}"
            ));
        }
        big.push_str("]}");
        assert_eq!(
            try_parse_connections_summary_json(&big).expect("1000-conn parse"),
            reference(&big).expect("1000-conn reference")
        );
    }

    #[test]
    fn test_malformed_connections_json_triggers_poll_err_and_preserves_totals_downstream() {
        let t0 = TokioInstant::now();
        let mut prev = None;
        let mut live = crate::store::LiveTelemetry::default();
        live.lan_devices.push(crate::sys_info::LanDevice {
            ip: "192.168.1.10".into(),
            upload_bps: 111,
            download_bps: 222,
            active_sessions: 3,
            ..Default::default()
        });

        let ok1 = CoreManager::build_connections_sample_from_raw(
            Ok(
                "{\"uploadTotal\":1000,\"downloadTotal\":2000,\"connections\":[{\"id\":\"1\"}]}"
                    .into(),
            ),
            &mut prev,
            Some(42),
            t0,
        );
        CoreManager::apply_connections_sample(&mut live, ok1, false);
        assert_eq!(live.total_up_bytes, 1000);
        assert_eq!(live.total_down_bytes, 2000);
        assert_eq!(live.active_connections, 1);

        // Malformed or empty 200 OK body must produce PollErr, zero instantaneous bps, and retain
        // cumulative counters & prev_totals baseline for the next valid sample.
        for bad in ["", "{\"uploadTotal\":12"] {
            let err_sample = CoreManager::build_connections_sample_from_raw(
                Ok(bad.to_string()),
                &mut prev,
                Some(42),
                t0 + Duration::from_secs(1),
            );
            assert_eq!(err_sample, ConnectionsSample::PollErr);
            let pts = CoreManager::apply_connections_sample(&mut live, err_sample, false);
            assert_eq!(pts, (0, 0));
            assert_eq!(live.total_up_bytes, 1000);
            assert_eq!(live.total_down_bytes, 2000);
            assert_eq!(live.total_up_bps, 0);
            assert_eq!(live.total_down_bps, 0);
            assert_eq!(live.active_connections, 0);
            assert_eq!(live.lan_devices[0].upload_bps, 0);
            assert_eq!(live.lan_devices[0].download_bps, 0);
            assert_eq!(live.lan_devices[0].active_sessions, 3);
        }

        // Next valid sample resumes delta calculation from t0 baseline cleanly.
        let ok2 = CoreManager::build_connections_sample_from_raw(
            Ok("{\"uploadTotal\":3000,\"downloadTotal\":6000,\"connections\":[{\"id\":\"1\"},{\"id\":\"2\"}]}".into()),
            &mut prev,
            Some(42),
            t0 + Duration::from_secs(2),
        );
        let (up_bps, down_bps) = CoreManager::apply_connections_sample(&mut live, ok2, false);
        assert_eq!(up_bps, 1000);
        assert_eq!(down_bps, 2000);
        assert_eq!(live.total_up_bytes, 3000);
        assert_eq!(live.total_down_bytes, 6000);
        assert_eq!(live.active_connections, 2);

        // When pid_changed is true on PollErr, cumulative totals and active_sessions reset.
        let err_pid_changed = CoreManager::build_connections_sample_from_raw(
            Ok("truncated".into()),
            &mut prev,
            Some(99),
            t0 + Duration::from_secs(3),
        );
        CoreManager::apply_connections_sample(&mut live, err_pid_changed, true);
        assert_eq!(live.total_up_bytes, 0);
        assert_eq!(live.total_down_bytes, 0);
        assert_eq!(live.lan_devices[0].active_sessions, 0);
    }

    #[test]
    fn test_parse_connections_summary_json_generative_10000_differential() {
        let reference = |raw: &str| -> Result<(u64, u64, usize), ()> {
            let v: Value = serde_json::from_str(raw).map_err(|_| ())?;
            Ok((
                v.get("uploadTotal").and_then(Value::as_u64).unwrap_or(0),
                v.get("downloadTotal").and_then(Value::as_u64).unwrap_or(0),
                v.get("connections")
                    .and_then(Value::as_array)
                    .map(Vec::len)
                    .unwrap_or(0),
            ))
        };

        let gen_val = |seed: &mut u64, depth: usize| -> String {
            let mut next = || -> u64 {
                *seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                *seed >> 16
            };
            match next() % if depth >= 3 { 9 } else { 13 } {
                0 => "null".to_string(),
                1 => "true".to_string(),
                2 => "false".to_string(),
                3 => format!("{}", next() % 10_000_000),
                4 => format!("-{}", 1 + (next() % 1000)),
                5 => format!("{}.{}", next() % 500, 1 + (next() % 9)),
                6 => format!("{}", u64::MAX - (next() % 3)),
                7 => "18446744073709551616".to_string(),
                8 => "\"тест-\\u0020-\\\"q\\\"\"".to_string(),
                9 => {
                    let len = (next() % 5) as usize;
                    let elems: Vec<String> = (0..len)
                        .map(|j| format!("{{\"id\":\"{j}\",\"ok\":true}}"))
                        .collect();
                    format!("[{}]", elems.join(","))
                }
                10 => "[]".to_string(),
                11 => format!("{{\"k\":{},\"nested\":[1,false,null]}}", next() % 99),
                _ => "{}".to_string(),
            }
        };

        let keys = [
            "uploadTotal",
            "downloadTotal",
            "connections",
            "extra",
            "memory",
            "dup\\nkey",
        ];

        let next_rng = |s: &mut u64| -> u64 {
            *s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            *s >> 16
        };

        for case_idx in 0..10_500u64 {
            let mut rng = case_idx.wrapping_add(0x9e37_79b9_7f4a_7c15);

            let mut raw = if case_idx % 25 == 0 {
                gen_val(&mut rng, 0)
            } else {
                let n_fields = (next_rng(&mut rng) % 8) as usize;
                let mut pairs = Vec::with_capacity(n_fields);
                for _ in 0..n_fields {
                    let k = keys[(next_rng(&mut rng) % keys.len() as u64) as usize];
                    let v = gen_val(&mut rng, 0);
                    pairs.push(format!("\"{k}\":{v}"));
                }
                format!("{{{}}}", pairs.join(","))
            };

            // Inject controlled mutations (truncation, trailing garbage, nesting, whitespace)
            match case_idx % 10 {
                0 if raw.len() > 2 => {
                    let cut = 1 + ((next_rng(&mut rng) as usize) % (raw.len() - 1));
                    let mut c = cut;
                    while c > 0 && !raw.is_char_boundary(c) {
                        c -= 1;
                    }
                    raw.truncate(c);
                }
                1 => raw.push_str(",}"),
                2 => raw = format!("  \n\t{raw}  "),
                3 if case_idx % 30 == 3 => {
                    // Nesting near (within) serde_json::Value's 128-frame recursion cap
                    let depth = 100 + ((next_rng(&mut rng) % 24) as usize);
                    raw = format!(
                        "{{\"uploadTotal\":77,\"extra\":{}{},\"downloadTotal\":88}}",
                        "[".repeat(depth),
                        "]".repeat(depth)
                    );
                }
                _ => {}
            }

            let got = try_parse_connections_summary_json(&raw).map_err(|_| ());
            let exp = reference(&raw);
            assert_eq!(got, exp, "generative mismatch at case {case_idx}: {raw}");
            assert_eq!(
                parse_connections_summary_json(&raw),
                exp.unwrap_or((0, 0, 0)),
                "lossy mismatch at case {case_idx}: {raw}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn test_core_log_rotating_writer_rotates_recovers_deletion_and_handles_errors() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_log_rot_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let log_path = dir.join("tachyon-core.log");
        let prev_path = dir.join("tachyon-core.log.prev");

        let mut writer = CoreLogRotatingWriter::new(log_path.clone());
        let line = "x".repeat(1023); // + '\n' == 1024 bytes

        // Write 512 KiB using a single open handle (open_count == 1)
        for _ in 0..512 {
            writer.append_line(&line);
        }
        assert_eq!(writer.open_count, 1);
        assert_eq!(
            std::fs::metadata(&log_path).unwrap().len(),
            CoreManager::MAX_CORE_LOG_BYTES
        );
        assert!(!prev_path.exists());

        // Next write triggers rotation into .prev and opens new file (open_count == 2)
        writer.append_line("after-first-rot");
        assert_eq!(writer.open_count, 2);
        assert!(prev_path.exists());
        assert_eq!(
            std::fs::metadata(&prev_path).unwrap().len(),
            CoreManager::MAX_CORE_LOG_BYTES
        );
        assert_eq!(
            std::fs::read_to_string(&log_path).unwrap(),
            "after-first-rot\n"
        );

        // Overwrite .prev on second rotation
        for _ in 0..512 {
            writer.append_line(&line);
        }
        writer.append_line("after-second-rot");
        assert!(std::fs::metadata(&prev_path).unwrap().len() >= CoreManager::MAX_CORE_LOG_BYTES);
        assert_eq!(
            std::fs::read_to_string(&log_path).unwrap(),
            "after-second-rot\n"
        );

        // External deletion during runtime triggers clean reopen on next append
        std::fs::remove_file(&log_path).unwrap();
        assert!(!log_path.exists());
        writer.append_line("recovered-after-delete");
        assert_eq!(
            std::fs::read_to_string(&log_path).unwrap(),
            "recovered-after-delete\n"
        );

        // External rename (e.g. mv log log.ext) must reopen new file at original path rather than writing into moved inode
        let moved_path = dir.join("tachyon-core.log.moved");
        std::fs::rename(&log_path, &moved_path).unwrap();
        writer.append_line("written-after-external-rename");
        assert_eq!(
            std::fs::read_to_string(&moved_path).unwrap(),
            "recovered-after-delete\n"
        );
        assert_eq!(
            std::fs::read_to_string(&log_path).unwrap(),
            "written-after-external-rename\n"
        );

        // External atomic replace (same path, new inode, nlink==1 on both old and new!) must switch to new inode
        let replace_tmp = dir.join("replace.tmp");
        std::fs::write(&replace_tmp, "replaced-header\n").unwrap();
        std::fs::rename(&replace_tmp, &log_path).unwrap();
        writer.append_line("appended-to-replaced-inode");
        assert_eq!(
            std::fs::read_to_string(&log_path).unwrap(),
            "replaced-header\nappended-to-replaced-inode\n"
        );

        // External truncate (same inode, smaller len) syncs written_bytes cleanly without premature rotation
        {
            let f = std::fs::OpenOptions::new()
                .write(true)
                .open(&log_path)
                .unwrap();
            f.set_len(0).unwrap();
        }
        writer.append_line("after-external-truncate");
        assert_eq!(
            std::fs::read_to_string(&log_path).unwrap(),
            "after-external-truncate\n"
        );
        assert!(writer.written_bytes < CoreManager::MAX_CORE_LOG_BYTES);

        // Recreated full-size file followed by one more append still rotates cleanly into .prev
        std::fs::write(
            &log_path,
            "y".repeat(CoreManager::MAX_CORE_LOG_BYTES as usize),
        )
        .unwrap();
        writer.append_line("triggers-rotation-from-external-size");
        assert_eq!(
            std::fs::read_to_string(&log_path).unwrap(),
            "triggers-rotation-from-external-size\n"
        );

        // Unwritable directory path does not panic
        let bad_path = dir.join("nonexistent_subdir").join("tachyon-core.log");
        let mut bad_writer = CoreLogRotatingWriter::new(bad_path.clone());
        bad_writer.append_line("should-not-panic");
        assert!(!bad_path.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "current_thread")]
    async fn test_core_log_concurrent_stdout_stderr_and_restart_stale_drain_tasks() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_log_restart_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store_path = dir.join("tachyon.json");
        let state = crate::store::AppState::load_or_create(store_path).unwrap();
        let core_mgr = CoreManager::new(Arc::clone(&state));
        let log_dir = dir.join("logs");

        // Instance 1: start log + shared writer + concurrent stdout/stderr streams
        let log_path_1 = CoreManager::rotate_core_log_on_start(&log_dir);
        let writer_1 = core_mgr.shared_log_writer_for(log_path_1.clone());
        let (tx_out_1, rx_out_1) = tokio::io::duplex(4096);
        let (tx_err_1, rx_err_1) = tokio::io::duplex(4096);
        let h_out_1 = tokio::spawn(CoreManager::drain_core_log_stream_to_writer(
            rx_out_1,
            Arc::clone(&state),
            Some(Arc::clone(&writer_1)),
        ));
        let h_err_1 = tokio::spawn(CoreManager::drain_core_log_stream_to_writer(
            rx_err_1,
            Arc::clone(&state),
            Some(Arc::clone(&writer_1)),
        ));

        use tokio::io::AsyncWriteExt as _;
        let mut tx_out_1 = tx_out_1;
        let mut tx_err_1 = tx_err_1;
        tx_out_1.write_all(b"core1 stdout line 1\n").await.unwrap();
        tx_err_1.write_all(b"core1 stderr line 1\n").await.unwrap();
        tokio::time::sleep(Duration::from_millis(30)).await;

        // Simulate Core restart BEFORE old drain tasks finish: rotate creates a NEW inode at log_path
        let log_path_2 = CoreManager::rotate_core_log_on_start(&log_dir);
        let writer_2 = core_mgr.shared_log_writer_for(log_path_2.clone());
        assert!(Arc::ptr_eq(&writer_1, &writer_2));

        let (mut tx_out_2, rx_out_2) = tokio::io::duplex(4096);
        let h_out_2 = tokio::spawn(CoreManager::drain_core_log_stream_to_writer(
            rx_out_2,
            Arc::clone(&state),
            Some(writer_2),
        ));

        // Now BOTH stale core1 drain tasks and new core2 drain task flush lines after restart
        tx_out_1
            .write_all(b"core1 stale trailing line\n")
            .await
            .unwrap();
        drop(tx_out_1);
        drop(tx_err_1);
        tx_out_2
            .write_all(b"core2 fresh stdout line\n")
            .await
            .unwrap();
        drop(tx_out_2);

        h_out_1.await.unwrap();
        h_err_1.await.unwrap();
        h_out_2.await.unwrap();

        let prev_body = std::fs::read_to_string(log_dir.join("tachyon-core.log.prev")).unwrap();
        assert!(prev_body.contains("core1 stdout line 1"));
        assert!(prev_body.contains("core1 stderr line 1"));

        let cur_body = std::fs::read_to_string(&log_path_2).unwrap();
        assert!(cur_body.contains("tachyon-core started"));
        assert!(cur_body.contains("core2 fresh stdout line"));
        assert!(cur_body.contains("core1 stale trailing line"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_bug006_manual_stop_waits_for_reload_lock() {
        let dir = std::env::temp_dir().join(format!("tachyon_bug006_lock_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
        {
            let mut d = state.data.write().await;
            d.settings.proxy_mode = "socks".to_string();
            d.settings.core_bin_path = dir
                .join("missing-tachyon-core")
                .to_string_lossy()
                .to_string();
        }
        let mgr = Arc::new(CoreManager::new(state));
        mgr.set_manual_stop(true);

        let guard = mgr.reload_lock.lock().await;
        let mgr_start = Arc::clone(&mgr);
        let start_handle = tokio::spawn(async move {
            let _ = mgr_start.start().await;
        });
        tokio::time::sleep(Duration::from_millis(80)).await;
        assert!(
            mgr.is_manually_stopped(),
            "start() cleared manual_stop before acquiring reload_lock"
        );
        start_handle.abort();
        drop(guard);

        mgr.set_manual_stop(false);
        let guard2 = mgr.reload_lock.lock().await;
        let mgr_stop = Arc::clone(&mgr);
        let stop_handle = tokio::spawn(async move {
            let _ = mgr_stop.stop().await;
        });
        tokio::time::sleep(Duration::from_millis(80)).await;
        assert!(
            !mgr.is_manually_stopped(),
            "stop() set manual_stop before acquiring reload_lock"
        );
        drop(guard2);
        let _ = stop_handle.await;
        assert!(mgr.is_manually_stopped());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_bug006_should_sigkill_verified_pid_checks_identity() {
        assert!(!CoreManager::should_sigkill_verified_pid(4242, |_| false));
        assert!(CoreManager::should_sigkill_verified_pid(4242, |p| p == 4242));
    }

    #[test]
    fn test_clash_request_read_timeout_address_check() {
        assert_eq!(
            clash_request_read_timeout("GET", "/tachyon/health", None),
            Duration::from_secs(2)
        );
        assert_eq!(
            clash_request_read_timeout(
                "POST",
                "/tachyon/address-check",
                Some("{\"host\":\"youtube.com\"}")
            ),
            Duration::from_secs(30)
        );
        assert_eq!(
            clash_request_read_timeout(
                "POST",
                "/tachyon/address-check",
                Some("{\"host\":\"youtube.com\",\"timeout_ms\":10000}")
            ),
            Duration::from_secs(40)
        );
    }

    #[test]
    fn test_subscription_auto_hwid_delegates_to_native_core_without_override() {
        let auto_src = crate::store::OutboundSource {
            auto_hwid: true,
            hwid: String::new(),
            ..Default::default()
        };
        assert_eq!(
            CoreManager::resolve_subscription_hwid_args(&auto_src),
            (true, None)
        );

        let custom_src = crate::store::OutboundSource {
            auto_hwid: true,
            hwid: "  custom-hwid-777  ".to_string(),
            ..Default::default()
        };
        assert_eq!(
            CoreManager::resolve_subscription_hwid_args(&custom_src),
            (true, Some("custom-hwid-777".to_string()))
        );

        let disabled_src = crate::store::OutboundSource {
            auto_hwid: false,
            hwid: String::new(),
            ..Default::default()
        };
        assert_eq!(
            CoreManager::resolve_subscription_hwid_args(&disabled_src),
            (false, None)
        );
    }

    #[test]
    fn test_resolve_subscription_user_agent_reuses_preferred_in_auto_mode() {
        let explicit_src = crate::store::OutboundSource {
            auto_user_agent: false,
            user_agent: "CustomAgent/1.0".to_string(),
            sub_preferred_user_agent: "Happ/4.6.2".to_string(),
            ..Default::default()
        };
        assert_eq!(
            CoreManager::resolve_subscription_user_agent(&explicit_src).as_deref(),
            Some("CustomAgent/1.0")
        );

        let auto_with_preferred = crate::store::OutboundSource {
            auto_user_agent: true,
            user_agent: "IgnoredManual/1.0".to_string(),
            sub_preferred_user_agent: "Happ/4.6.2".to_string(),
            ..Default::default()
        };
        assert_eq!(
            CoreManager::resolve_subscription_user_agent(&auto_with_preferred).as_deref(),
            Some("Happ/4.6.2")
        );

        let auto_fresh = crate::store::OutboundSource {
            auto_user_agent: true,
            user_agent: String::new(),
            sub_preferred_user_agent: String::new(),
            ..Default::default()
        };
        assert_eq!(
            CoreManager::resolve_subscription_user_agent(&auto_fresh),
            None
        );
    }

    #[test]
    fn test_core_subscription_selector_exposed_urltest_members_remain_visible() {
        let outbounds = vec![
            json!({
                "type": "urltest",
                "tag": "auto",
                "outbounds": ["DE-1", "NL-2"]
            }),
            json!({
                "type": "vless",
                "tag": "DE-1",
                "server": "de1.example.net",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111"
            }),
            json!({
                "type": "vless",
                "tag": "NL-2",
                "server": "nl2.example.net",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111112"
            }),
        ];
        // Case 1: Panel selector exposes auto + DE-1 + NL-2 -> all 3 visible with default flags
        let exposed_primary =
            HashSet::from(["auto".to_string(), "DE-1".to_string(), "NL-2".to_string()]);
        let nodes_exposed =
            CoreManager::normalize_core_subscription_outbounds(&outbounds, &exposed_primary);
        let src_exposed = crate::store::OutboundSource {
            id: "sub_sb".to_string(),
            enabled: true,
            source_type: "subscription".to_string(),
            include_urltest_groups: true,
            hide_urltest_group_outbounds: true,
            cached_nodes: nodes_exposed,
            ..Default::default()
        };
        let built_exposed = config_gen::build_source_outbounds(&src_exposed);
        let visible_exposed: Vec<&str> = built_exposed
            .iter()
            .filter(|(_, _, vis)| *vis)
            .map(|(tag, _, _)| tag.as_str())
            .collect();
        assert!(visible_exposed.contains(&"auto"));
        assert!(visible_exposed.contains(&"DE-1"));
        assert!(visible_exposed.contains(&"NL-2"));

        // Case 2: Panel selector only exposes urltest group ("auto") -> DE-1 & NL-2 remain hidden
        let group_only_primary = HashSet::from(["auto".to_string()]);
        let nodes_hidden =
            CoreManager::normalize_core_subscription_outbounds(&outbounds, &group_only_primary);
        let src_hidden = crate::store::OutboundSource {
            cached_nodes: nodes_hidden,
            ..src_exposed
        };
        let built_hidden = config_gen::build_source_outbounds(&src_hidden);
        let visible_hidden: Vec<&str> = built_hidden
            .iter()
            .filter(|(_, _, vis)| *vis)
            .map(|(tag, _, _)| tag.as_str())
            .collect();
        assert_eq!(visible_hidden, vec!["auto"]);
    }

    #[test]
    fn test_ensure_no_safe_minimal_downgrade_preserves_reason() {
        let mut quarantined = BTreeMap::new();
        quarantined.insert(
            "_core_runtime".to_string(),
            "tachyon-core check timed out after 15s".to_string(),
        );
        assert!(CoreManager::ensure_no_safe_minimal_downgrade(&quarantined, false).is_ok());

        let err = CoreManager::ensure_no_safe_minimal_downgrade(&quarantined, true)
            .expect_err("reject_safe_minimal=true must reject _core_runtime quarantine");
        let msg = err.to_string();
        assert!(
            msg.contains("config downgraded to safe_minimal during reload")
                && msg.contains("timed out after 15s"),
            "unexpected error message: {msg}"
        );

        let mut partial = BTreeMap::new();
        partial.insert(
            "outbound:sub_1".to_string(),
            "one invalid node skipped".to_string(),
        );
        assert!(CoreManager::ensure_no_safe_minimal_downgrade(&partial, true).is_ok());
    }

    #[test]
    fn test_append_deduped_subscription_nodes_keeps_standalone_after_hidden_urltest_members() {
        let make_hy2 = |tag: &str, raw_uri: &str| ParsedProxyNode {
            tag: tag.to_string(),
            protocol: "hysteria2".to_string(),
            server: "edge.example.org".to_string(),
            server_port: 8443,
            country: "DE".to_string(),
            raw_uri: raw_uri.to_string(),
            outbound_json: json!({
                "type": "hysteria2",
                "tag": tag,
                "server": "edge.example.org",
                "server_port": 8443,
                "password": "secret-hy2-password",
                "tls": { "enabled": true, "server_name": "edge.example.org" }
            }),
        };
        let make_vless = |tag: &str, raw_uri: &str| ParsedProxyNode {
            tag: tag.to_string(),
            protocol: "vless".to_string(),
            server: "edge.example.org".to_string(),
            server_port: 443,
            country: "DE".to_string(),
            raw_uri: raw_uri.to_string(),
            outbound_json: json!({
                "type": "vless",
                "tag": tag,
                "server": "edge.example.org",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111",
                "tls": { "enabled": true, "server_name": "edge.example.org" },
                "transport": { "type": "xhttp", "path": "/x" }
            }),
        };
        let make_batch = || {
            vec![
                ParsedProxyNode {
                    tag: "Автовыбор".to_string(),
                    protocol: "urltest".to_string(),
                    server: String::new(),
                    server_port: 0,
                    country: String::new(),
                    raw_uri: "json:urltest|Автовыбор".to_string(),
                    outbound_json: json!({
                        "type": "urltest",
                        "tag": "Автовыбор",
                        "outbounds": ["bal-1-hysteria", "bal-1-vless"]
                    }),
                },
                make_hy2("bal-1-hysteria", "json:hidden|"),
                make_vless("bal-1-vless", "json:hidden|"),
                make_hy2("DE Hysteria2", "json:standalone"),
                make_vless("DE VLESS", "json:standalone"),
                // Exact duplicate standalone profile must still be deduplicated.
                make_vless("DE VLESS Duplicate", "json:standalone"),
            ]
        };

        // Run twice to verify repeat refresh produces identical surviving nodes.
        for _ in 0..2 {
            let mut out = Vec::new();
            let mut seen_node_keys = HashSet::new();
            let mut seen_hidden_keys = HashSet::new();
            let mut taken_tags = HashSet::new();
            CoreManager::append_deduped_subscription_nodes(
                make_batch(),
                &mut out,
                &mut seen_node_keys,
                &mut seen_hidden_keys,
                &mut taken_tags,
            );
            let tags: Vec<&str> = out.iter().map(|n| n.tag.as_str()).collect();
            assert_eq!(
                tags,
                vec![
                    "Автовыбор",
                    "bal-1-hysteria",
                    "bal-1-vless",
                    "DE Hysteria2",
                    "DE VLESS"
                ],
                "hidden urltest members must not evict standalone profiles, while exact standalone duplicates still dedup"
            );
        }
    }

    #[test]
    fn test_build_warp_outbound_source_persists_dual_stack_and_awg_obfuscation() {
        let prov = WarpProvisioned {
            payload: json!({"ok": true}),
            access_token: "tok-123".to_string(),
            endpoint: "162.159.192.1:2408".to_string(),
            server: "162.159.192.1".to_string(),
            server_port: 2408,
            private_key: "PRIVKEY==".to_string(),
            peer_public_key: "PUBKEY==".to_string(),
            dev_id: "dev-warp-1".to_string(),
            ipv4: "172.16.0.2/32".to_string(),
            ipv6: "2606:4700:110:8a36::1/128".to_string(),
            reserved_csv: "12,34,56".to_string(),
        };
        let src = CoreManager::build_warp_outbound_source(&prov, 1_796_400_000);
        assert_eq!(src.source_type, "warp");
        assert_eq!(
            src.wg_local_address,
            "172.16.0.2/32, 2606:4700:110:8a36::1/128"
        );
        assert_eq!(src.warp_ipv4, "172.16.0.2/32");
        assert_eq!(src.warp_ipv6, "2606:4700:110:8a36::1/128");
        assert_eq!(src.warp_reserved, "12,34,56");
        assert_eq!(src.wg_reserved, "12,34,56");
        assert_eq!(src.awg_jc, 4);
        assert_eq!(src.awg_jmin, 40);
        assert_eq!(src.awg_jmax, 70);
        assert_eq!(src.awg_s1, 0);
        assert_eq!(src.awg_s2, 0);
        assert_eq!(src.awg_h1, "1");
        assert_eq!(src.awg_h2, "2");
        assert_eq!(src.awg_h3, "3");
        assert_eq!(src.awg_h4, "4");
    }

    #[test]
    fn test_subscription_expiry_metadata_renewal_date_change_omitted_and_error() {
        let mut src = crate::store::OutboundSource {
            id: "sub_alisa".to_string(),
            source_type: "subscription".to_string(),
            subscription_update_interval: "6h".to_string(),
            sub_title: "Old Title".to_string(),
            sub_announce: "Old Announce".to_string(),
            sub_upload_bytes: 100,
            sub_download_bytes: 200,
            sub_total_bytes: 1_000,
            sub_expire_unix: 1_796_388_179,
            ..Default::default()
        };

        // 1. Renewal: larger expire timestamp and updated quota must overwrite stale values.
        let renewed = crate::store::OutboundSource {
            sub_title: "Renewed Title".to_string(),
            sub_announce: "Active".to_string(),
            sub_upload_bytes: 150,
            sub_download_bytes: 500,
            sub_total_bytes: 2_000,
            sub_expire_unix: 1_827_924_179,
            subscription_update_interval: "1h".to_string(),
            ..Default::default()
        };
        apply_refreshed_sub_metadata(&mut src, &renewed, true);
        assert_eq!(src.sub_expire_unix, 1_827_924_179);
        assert_eq!(src.sub_upload_bytes, 150);
        assert_eq!(src.sub_download_bytes, 500);
        assert_eq!(src.sub_total_bytes, 2_000);
        assert_eq!(src.sub_title, "Renewed Title");
        assert_eq!(src.sub_announce, "Active");
        assert_eq!(
            src.subscription_update_interval, "6h",
            "user-defined interval must be preserved"
        );

        // 2. Date change to a different (earlier) expire date must also overwrite.
        let changed = crate::store::OutboundSource {
            sub_title: "Changed Plan".to_string(),
            sub_upload_bytes: 0,
            sub_download_bytes: 50,
            sub_total_bytes: 500,
            sub_expire_unix: 1_810_000_000,
            ..Default::default()
        };
        apply_refreshed_sub_metadata(&mut src, &changed, true);
        assert_eq!(src.sub_expire_unix, 1_810_000_000);
        assert_eq!(src.sub_upload_bytes, 0);
        assert_eq!(src.sub_download_bytes, 50);
        assert_eq!(src.sub_total_bytes, 500);

        // 3. Failed refresh must NOT wipe existing valid metadata.
        let empty_meta = crate::store::OutboundSource::default();
        apply_refreshed_sub_metadata(&mut src, &empty_meta, false);
        assert_eq!(src.sub_expire_unix, 1_810_000_000);
        assert_eq!(src.sub_total_bytes, 500);
        assert_eq!(src.sub_title, "Changed Plan");

        // 4. Successful HTTP 200 without subscription-userinfo must reset expire & quota to 0.
        apply_refreshed_sub_metadata(&mut src, &empty_meta, true);
        assert_eq!(src.sub_expire_unix, 0);
        assert_eq!(src.sub_upload_bytes, 0);
        assert_eq!(src.sub_download_bytes, 0);
        assert_eq!(src.sub_total_bytes, 0);
    }

    #[test]
    fn read_inbound_port_from_config_supports_yaml_listeners() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon-core-mgr-yaml-port-{}-{}",
            std::process::id(),
            crate::store::unix_now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let yaml_path = dir.join("tachyon.yaml");
        std::fs::write(
            &yaml_path,
            "schema: tachyon/v1\nlisteners:\n  - id: service-mixed-in\n    type: mixed\n    listen: 127.0.0.1:4534\n",
        )
        .unwrap();
        assert_eq!(
            read_inbound_port_from_config(&yaml_path.to_string_lossy(), "service-mixed-in"),
            Some(4534)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[inline(never)]
    fn preview_wizard_input_boxed<'a>(
        mgr: &'a CoreManager,
        raw_input: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Value> + Send + 'a>> {
        Box::pin(mgr.preview_wizard_input(raw_input))
    }

    #[inline(never)]
    fn refresh_subscription_source_with_stats_boxed<'a>(
        mgr: &'a CoreManager,
        source_id: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = anyhow::Result<SubscriptionRefreshStats>> + Send + 'a>,
    > {
        Box::pin(mgr.refresh_subscription_source_with_stats(source_id))
    }

    #[tokio::test]
    async fn test_mixed_subscription_preview_and_refresh_stats() {
        let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
        let dir = std::env::temp_dir().join(format!(
            "tachyon-mixed-sub-stats-{}-{}",
            std::process::id(),
            crate::store::unix_now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mixed_uri_and_ini = concat!(
            "vless://11111111-1111-1111-1111-111111111111@198.51.100.10:443?type=tcp#VLESS-1\n",
            "hysteria2://pass123@198.51.100.11:443?sni=hy2.example.com#HY2-1\n",
            "awg://PRIV1@198.51.100.12:51820?publickey=PUB1&address=10.0.0.2/32&jc=4&jmin=40&jmax=70#AWG-URI\n",
            "not_a_valid_proxy_uri_line\n",
            "vless://22222222-2222-2222-2222-222222222222@127.0.0.1:443#Remaining:10GB\n",
            "[Interface]\n",
            "PrivateKey = PRIV_INI\n",
            "Address = 10.0.0.3/32\n",
            "Jc = 5\n",
            "[Peer]\n",
            "PublicKey = PUB_INI\n",
            "Endpoint = 198.51.100.13:51820\n"
        );

        let sub_file = dir.join("mixed_sub.txt");
        std::fs::write(&sub_file, mixed_uri_and_ini).unwrap();

        let state_path = dir.join("store.json");
        let state = AppState::load_or_create(&state_path).unwrap();
        {
            let mut d = state.data.write().await;
            d.settings.core_config_path =
                dir.join("core-config.json").to_string_lossy().into_owned();
            d.settings.core_bin_path = dir
                .join("missing-tachyon-core")
                .to_string_lossy()
                .into_owned();
            d.outbound_sources.push(crate::store::OutboundSource {
                id: "sub_mixed".to_string(),
                enabled: true,
                source_type: "subscription".to_string(),
                subscription_urls: vec![sub_file.to_string_lossy().into_owned()],
                ..Default::default()
            });
        }
        let core = CoreManager::new(Arc::clone(&state));

        // 1. preview_wizard_input on mixed URI + AWG INI + invalid line + loopback stub
        let preview = preview_wizard_input_boxed(&core, mixed_uri_and_ini).await;
        assert_eq!(preview["ok"], true);
        assert_eq!(preview["accepted"], 4, "preview: {preview}");
        assert_eq!(preview["skipped"], 2, "preview: {preview}");

        // 2. double-Base64 mixed VLESS + HY2 + WG
        let plain_mixed = concat!(
            "vless://11111111-1111-1111-1111-111111111111@198.51.100.10:443?type=tcp#VLESS-B64\n",
            "hysteria2://pass123@198.51.100.11:443?sni=hy2.example.com#HY2-B64\n",
            "wg://PRIVW@198.51.100.14:51820?publickey=PUBW&address=10.0.0.4/32#WG-B64\n"
        );
        let b64_once = base64_encode_std(plain_mixed.as_bytes());
        let b64_twice = base64_encode_std(b64_once.as_bytes());
        let preview_b64 = preview_wizard_input_boxed(&core, &b64_twice).await;
        assert_eq!(preview_b64["ok"], true);
        assert_eq!(preview_b64["accepted"], 3, "double-b64: {preview_b64}");
        assert_eq!(preview_b64["skipped"], 0, "double-b64: {preview_b64}");

        // 3. Clash YAML mixed
        let clash_yaml = concat!(
            "proxies:\n",
            "  - name: Clash-VLESS\n",
            "    type: vless\n",
            "    server: 198.51.100.20\n",
            "    port: 443\n",
            "    uuid: 11111111-1111-1111-1111-111111111111\n",
            "  - name: Clash-HY2\n",
            "    type: hysteria2\n",
            "    server: 198.51.100.21\n",
            "    port: 443\n",
            "    password: pw\n",
            "  - name: Clash-WG\n",
            "    type: wireguard\n",
            "    server: 198.51.100.22\n",
            "    port: 51820\n",
            "    ip: 10.0.0.5\n",
            "    private-key: PRIVC\n",
            "    public-key: PUBC\n"
        );
        let preview_clash = preview_wizard_input_boxed(&core, clash_yaml).await;
        assert_eq!(preview_clash["ok"], true);
        assert_eq!(preview_clash["accepted"], 3, "clash: {preview_clash}");

        // 4. sing-box JSON mixed outbounds + endpoints
        let sb_json = serde_json::json!({
            "outbounds": [
                { "type": "vless", "tag": "SB-VLESS", "server": "198.51.100.30", "server_port": 443, "uuid": "11111111-1111-1111-1111-111111111111" },
                { "type": "hysteria2", "tag": "SB-HY2", "server": "198.51.100.31", "server_port": 443, "password": "pw" }
            ],
            "endpoints": [
                {
                    "type": "wireguard",
                    "tag": "SB-AWG",
                    "address": ["10.0.0.6/32"],
                    "private_key": "PRIVSB",
                    "peers": [{ "address": "198.51.100.32", "port": 51820, "public_key": "PUBSB", "allowed_ips": ["0.0.0.0/0"] }]
                }
            ]
        }).to_string();
        let preview_sb = preview_wizard_input_boxed(&core, &sb_json).await;
        assert_eq!(preview_sb["ok"], true);
        assert_eq!(preview_sb["accepted"], 3, "sing-box: {preview_sb}");

        // 5. refresh_subscription_source_with_stats on local mixed file
        let stats = refresh_subscription_source_with_stats_boxed(&core, "sub_mixed")
            .await
            .unwrap();
        assert_eq!(stats.updated_sources, 1);
        assert_eq!(stats.accepted, 4);
        assert_eq!(stats.skipped, 2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_parse_subscription_payload_detailed_counts_malformed_lines() {
        let payload = concat!(
            "vless://11111111-1111-1111-1111-111111111111@203.0.113.10:443?encryption=none#DE1\n",
            "vless://22222222-2222-2222-2222-222222222222@203.0.113.11:443?encryption=none#NL2\n",
            "not_a_proxy_line\n",
            "vmess://not_valid_base64!!!\n",
        );
        let (nodes, stubs, malformed) = CoreManager::parse_subscription_payload_detailed(payload);
        assert_eq!(nodes.len(), 2);
        assert_eq!(stubs, 0);
        assert_eq!(malformed, 2);
    }

    #[test]
    fn test_subscription_shrink_guard_preserves_lkg_and_allows_clean_shrink() {
        let mk_node = |idx: usize| ParsedProxyNode {
            tag: format!("DE-{idx}"),
            protocol: "vless".to_string(),
            server: format!("203.0.113.{}", 10 + idx),
            server_port: 443,
            country: "DE".to_string(),
            raw_uri: format!(
                "vless://11111111-1111-1111-1111-111111111111@203.0.113.{}:443?encryption=none#DE-{idx}",
                10 + idx
            ),
            outbound_json: json!({
                "type": "vless",
                "tag": format!("DE-{idx}"),
                "server": format!("203.0.113.{}", 10 + idx),
                "server_port": 443,
                "uuid": "11111111-1111-1111-1111-111111111111",
            }),
        };

        let cached_six: Vec<ParsedProxyNode> = (1..=6).map(mk_node).collect();
        let mut store = crate::store::RouterStoreData::default();
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "sub_guard".to_string(),
            enabled: true,
            name: "MainSub".to_string(),
            source_type: "subscription".to_string(),
            subscription_urls: vec!["https://example.invalid/sub".to_string()],
            sub_title: "LKG Title".to_string(),
            sub_expire_unix: 1_900_000_000,
            sub_total_bytes: 100_000,
            cached_nodes: cached_six,
            last_updated_unix: 1000,
            ..Default::default()
        });
        store.sections[0].enabled = true;
        store.sections[0].outbound_source_refs = vec!["sub_guard".to_string()];

        let snap = build_subscription_refresh_snapshot(&store, "sub_guard");
        let base_src = Box::new(snap.sources[0].as_ref().clone());

        // 1. Empty return with existing LKG keeps all 6 nodes, LKG metadata, and guard diagnostics
        let mut cand_empty = store.clone();
        assert!(!sub_results_need_persist(
            &cand_empty,
            &snap,
            &[SubFetchResult {
                id: "sub_guard".to_string(),
                nodes: Vec::new(),
                skipped_count: 0,
                parse_issues: 0,
                failed_entries: 1,
                last_fetch_err: Some("HTTP 502".to_string()),
                updated_src: base_src.clone(),
            }]
        ));
        let out_empty = apply_fetched_sub_results(
            &mut cand_empty,
            &snap,
            &[SubFetchResult {
                id: "sub_guard".to_string(),
                nodes: Vec::new(),
                skipped_count: 0,
                parse_issues: 0,
                failed_entries: 1,
                last_fetch_err: Some("HTTP 502".to_string()),
                updated_src: base_src.clone(),
            }],
            2000,
        );
        assert_eq!(out_empty.updated_sources, 0);
        assert!(!out_empty.persist_needed);
        let s_empty = cand_empty
            .outbound_sources
            .iter()
            .find(|s| s.id == "sub_guard")
            .unwrap();
        assert_eq!(s_empty.cached_nodes.len(), 6);
        assert_eq!(s_empty.sub_expire_unix, 1_900_000_000);
        assert_eq!(s_empty.sub_title, "LKG Title");
        assert_eq!(s_empty.sub_guard_status, "kept_lkg_empty");
        #[cfg(feature = "monitoring-full")]
        assert!(!s_empty.sub_impacted_sections.is_empty());
        #[cfg(not(feature = "monitoring-full"))]
        assert!(s_empty.sub_impacted_sections.is_empty());

        // 2. Severe partial/corrupt shrink (6 -> 2 with parse issues) keeps LKG 6 nodes AND LKG metadata (#693 parity)
        let mut partial_meta_src = base_src.clone();
        partial_meta_src.sub_expire_unix = 0;
        partial_meta_src.sub_total_bytes = 0;
        partial_meta_src.sub_title = "Error Page".to_string();
        let mut cand_corrupt = store.clone();
        let corrupt_res = [SubFetchResult {
            id: "sub_guard".to_string(),
            nodes: vec![mk_node(1), mk_node(2)],
            skipped_count: 0,
            parse_issues: 3,
            failed_entries: 0,
            last_fetch_err: None,
            updated_src: partial_meta_src,
        }];
        assert!(!sub_results_need_persist(
            &cand_corrupt,
            &snap,
            &corrupt_res
        ));
        let out_corrupt = apply_fetched_sub_results(&mut cand_corrupt, &snap, &corrupt_res, 2100);
        assert_eq!(out_corrupt.updated_sources, 0);
        assert!(!out_corrupt.persist_needed);
        let s_corrupt = cand_corrupt
            .outbound_sources
            .iter()
            .find(|s| s.id == "sub_guard")
            .unwrap();
        assert_eq!(s_corrupt.cached_nodes.len(), 6);
        assert_eq!(s_corrupt.sub_expire_unix, 1_900_000_000);
        assert_eq!(s_corrupt.sub_total_bytes, 100_000);
        assert_eq!(s_corrupt.sub_title, "LKG Title");
        assert_eq!(s_corrupt.sub_guard_status, "kept_lkg_partial_shrink");
        assert!(
            s_corrupt
                .sub_guard_reason
                .contains("Kept 6 cached LKG nodes")
        );
        #[cfg(feature = "monitoring-full")]
        assert!(!s_corrupt.sub_impacted_sections.is_empty());

        // 3. Clean provider shrink (6 -> 3 with 0 issues) updates cleanly & clears guard fields
        cand_corrupt.outbound_sources.iter_mut().for_each(|s| {
            if s.id == "sub_guard" {
                s.sub_guard_status = "kept_lkg_partial_shrink".to_string();
                s.sub_guard_reason = "old".to_string();
                s.sub_impacted_sections = vec![store.sections[0].id.clone()];
            }
        });
        let clean_res = [SubFetchResult {
            id: "sub_guard".to_string(),
            nodes: vec![mk_node(1), mk_node(2), mk_node(3)],
            skipped_count: 0,
            parse_issues: 0,
            failed_entries: 0,
            last_fetch_err: None,
            updated_src: base_src,
        }];
        assert!(sub_results_need_persist(&cand_corrupt, &snap, &clean_res));
        let out_clean = apply_fetched_sub_results(&mut cand_corrupt, &snap, &clean_res, 2200);
        assert_eq!(out_clean.updated_sources, 1);
        assert!(out_clean.persist_needed);
        assert!(out_clean.core_reload_needed);
        let s_clean = cand_corrupt
            .outbound_sources
            .iter()
            .find(|s| s.id == "sub_guard")
            .unwrap();
        assert_eq!(s_clean.cached_nodes.len(), 3);
        assert!(s_clean.sub_guard_status.is_empty());
        assert!(s_clean.sub_guard_reason.is_empty());
        assert!(s_clean.sub_impacted_sections.is_empty());
    }

    #[tokio::test]
    async fn test_subscription_refresh_preserves_concurrent_save_repeated() {
        let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
        for round in 0..10usize {
            let dir = std::env::temp_dir().join(format!(
                "tachyon_sub_conc_{}_{}_{}",
                std::process::id(),
                round,
                crate::crypto_gen::generate_hex(3)
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("mkdir");
            let sub_file = dir.join("sub.txt");
            std::fs::write(
                &sub_file,
                format!(
                    "vless://11111111-1111-1111-1111-111111111111@203.0.113.20:443?encryption=none#R{round}-A\n\
                     vless://22222222-2222-2222-2222-222222222222@203.0.113.21:443?encryption=none#R{round}-B\n"
                ),
            )
            .expect("write local sub");

            let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
            {
                let mut d = state.data.write().await;
                d.settings.core_config_path =
                    dir.join("tachyon-core.json").to_string_lossy().to_string();
                d.settings.core_bin_path = dir
                    .join("missing-tachyon-core")
                    .to_string_lossy()
                    .to_string();
                d.outbound_sources.push(crate::store::OutboundSource {
                    id: "sub_conc".to_string(),
                    enabled: true,
                    name: "ConcSub".to_string(),
                    source_type: "subscription".to_string(),
                    subscription_urls: vec![sub_file.to_string_lossy().to_string()],
                    ..Default::default()
                });
                d.sections[0].enabled = true;
                d.sections[0].outbound_source_refs = vec!["sub_conc".to_string()];
                d.sections[0].active_selected_tag = format!("R{round}-A");
            }
            let base = { state.data.read().await.clone() };
            transaction::commit_transaction(&state, base)
                .await
                .expect("seed store");

            let mgr = Arc::new(CoreManager::new(Arc::clone(&state)));
            mgr.set_manual_stop(true);
            let mgr_task = Arc::clone(&mgr);
            let state_task = Arc::clone(&state);

            let refresh_fut =
                tokio::spawn(async move { mgr_task.refresh_subscription_source("sub_conc").await });
            let edit_fut = tokio::spawn(async move {
                let mut cand = state_task.data.read().await.clone();
                cand.sections[0].label = format!("EditedLabel-{round}");
                transaction::commit_transaction(&state_task, cand).await
            });

            let (r_res, e_res) = tokio::join!(refresh_fut, edit_fut);
            let updated = r_res.expect("refresh join").expect("refresh ok");
            e_res.expect("edit join").expect("edit ok");

            let final_d = state.data.read().await;
            assert_eq!(
                final_d.sections[0].label,
                format!("EditedLabel-{round}"),
                "concurrent edit lost on round {round}"
            );
            assert_eq!(
                final_d.sections[0].active_selected_tag,
                format!("R{round}-A"),
                "active node selection lost on round {round}"
            );
            let src = final_d
                .outbound_sources
                .iter()
                .find(|s| s.id == "sub_conc")
                .expect("sub present");
            assert_eq!(
                src.cached_nodes.len(),
                2,
                "subscription nodes missing on round {round} (updated={updated})"
            );

            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[tokio::test]
    async fn test_subscription_refresh_noop_and_corrupt_preserve_lkg_without_store_write() {
        let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
        let dir = std::env::temp_dir().join(format!(
            "tachyon_sub_lkg_fast_{}_{}",
            std::process::id(),
            crate::crypto_gen::generate_hex(4)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let sub_file = dir.join("sub.txt");
        let valid_body = concat!(
            "vless://11111111-1111-1111-1111-111111111111@203.0.113.20:443?encryption=none#Node-1\n",
            "vless://22222222-2222-2222-2222-222222222222@203.0.113.21:443?encryption=none#Node-2\n",
            "vless://33333333-3333-3333-3333-333333333333@203.0.113.22:443?encryption=none#Node-3\n",
            "vless://44444444-4444-4444-4444-444444444444@203.0.113.23:443?encryption=none#Node-4\n",
        );
        std::fs::write(&sub_file, valid_body).expect("write valid sub");

        let store_path = dir.join("store.json");
        let state = AppState::load_or_create(&store_path).expect("load state");
        {
            let mut d = state.data.write().await;
            d.settings.core_config_path =
                dir.join("tachyon-core.json").to_string_lossy().to_string();
            d.settings.core_bin_path = dir
                .join("missing-tachyon-core")
                .to_string_lossy()
                .to_string();
            d.outbound_sources.push(crate::store::OutboundSource {
                id: "sub_lkg".to_string(),
                enabled: true,
                name: "LkgSub".to_string(),
                source_type: "subscription".to_string(),
                subscription_urls: vec![sub_file.to_string_lossy().to_string()],
                ..Default::default()
            });
            d.sections[0].enabled = true;
            d.sections[0].outbound_source_refs = vec!["sub_lkg".to_string()];
            d.sections[0].active_selected_tag = "Node-2".to_string();
        }
        let base = { state.data.read().await.clone() };
        transaction::commit_transaction(&state, base)
            .await
            .expect("seed");

        let mgr = Arc::new(CoreManager::new(Arc::clone(&state)));
        mgr.set_manual_stop(true);
        assert_eq!(mgr.refresh_subscription_source("sub_lkg").await.unwrap(), 1);
        let seeded_bytes = std::fs::read(&store_path).expect("read seeded store");

        // No-op refresh with unchanged nodes must succeed without touching store.json on disk.
        assert_eq!(mgr.refresh_subscription_source("sub_lkg").await.unwrap(), 1);
        assert_eq!(std::fs::read(&store_path).unwrap(), seeded_bytes);

        // Corrupt shrink (4 -> 1 + 3 malformed lines) must keep all 4 LKG nodes & active selection without disk write.
        std::fs::write(
            &sub_file,
            concat!(
                "vless://11111111-1111-1111-1111-111111111111@203.0.113.20:443?encryption=none#Node-1\n",
                "bad-line-1\n",
                "bad-line-2\n",
                "bad-line-3\n",
            ),
        )
        .expect("write corrupt sub");
        assert_eq!(mgr.refresh_subscription_source("sub_lkg").await.unwrap(), 0);
        assert_eq!(std::fs::read(&store_path).unwrap(), seeded_bytes);
        {
            let d = state.data.read().await;
            let src = d
                .outbound_sources
                .iter()
                .find(|s| s.id == "sub_lkg")
                .unwrap();
            assert_eq!(src.cached_nodes.len(), 4);
            assert_eq!(src.sub_guard_status, "kept_lkg_partial_shrink");
            assert_eq!(d.sections[0].active_selected_tag, "Node-2");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn base64_encode_std(bytes: &[u8]) -> String {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        STANDARD.encode(bytes)
    }

    #[test]
    fn test_nodes_materially_equal_handles_reorder_and_telemetry_rename() {
        let (nodes_a, _) = CoreManager::parse_subscription_payload_with_stats(concat!(
            "vless://11111111-1111-1111-1111-111111111111@198.51.100.10:443?type=tcp#DE-Node\n",
            "hysteria2://pw@198.51.100.11:443?sni=hy2.example.com#FI-HY2\n",
            "awg://PRIV@198.51.100.12:51820?publickey=PUB&address=10.0.0.2/32&jc=4#AWG-Main\n"
        ));
        let mut nodes_b = nodes_a.clone();
        nodes_b.reverse();
        assert!(nodes_materially_equal(&nodes_a, &nodes_b));
    }

    #[test]
    fn test_priority_desync_degradation_stall_and_hysteresis() {
        let tiers = vec![
            vec!["primary-desync".to_string()],
            vec!["backup-vless".to_string()],
        ];
        let mut urltest_healthy = HashMap::new();
        urltest_healthy.insert("primary-desync".to_string(), true);
        urltest_healthy.insert("backup-vless".to_string(), true);

        let mut st = PriorityDesyncFailoverState::default();

        // Single brief stall glitch -> must NOT switch (hysteresis = 2)
        let mut tel_glitch = HashMap::new();
        tel_glitch.insert(
            "primary-desync".to_string(),
            NodeDesyncTelemetry {
                stall_count: 1,
                truncated_responses: 0,
                avg_throughput_bps: Some(100_000),
                handshake_ok: true,
            },
        );
        assert!(
            evaluate_priority_with_desync_degradation(
                true,
                &tiers,
                "primary-desync",
                None,
                &urltest_healthy,
                &tel_glitch,
                &mut st,
            )
            .is_none()
        );

        // Recovery on next tick resets glitch streak -> still no switch
        let tel_ok = HashMap::new();
        assert!(
            evaluate_priority_with_desync_degradation(
                true,
                &tiers,
                "primary-desync",
                None,
                &urltest_healthy,
                &tel_ok,
                &mut st,
            )
            .is_none()
        );

        // Two consecutive ticks with stall -> confirmed degradation -> switch to backup
        assert!(
            evaluate_priority_with_desync_degradation(
                true,
                &tiers,
                "primary-desync",
                None,
                &urltest_healthy,
                &tel_glitch,
                &mut st,
            )
            .is_none()
        );
        let dec = evaluate_priority_with_desync_degradation(
            true,
            &tiers,
            "primary-desync",
            None,
            &urltest_healthy,
            &tel_glitch,
            &mut st,
        )
        .expect("second consecutive stall tick must trigger failover");
        assert_eq!(dec.from, "primary-desync");
        assert_eq!(dec.to, "backup-vless");
        assert_eq!(dec.old_level, 1);
        assert_eq!(dec.new_level, 2);
        assert!(dec.on_backup);
        assert_eq!(dec.reason, "desync_degradation");
        assert!(st.on_backup);
    }

    #[test]
    fn test_priority_desync_rate_degradation_and_manual_selection_guard() {
        let tiers = vec![
            vec!["primary-desync".to_string()],
            vec!["backup-vless".to_string()],
        ];
        let mut urltest_healthy = HashMap::new();
        urltest_healthy.insert("primary-desync".to_string(), true);
        urltest_healthy.insert("backup-vless".to_string(), true);

        let mut tel_slow = HashMap::new();
        tel_slow.insert(
            "primary-desync".to_string(),
            NodeDesyncTelemetry {
                stall_count: 0,
                truncated_responses: 0,
                avg_throughput_bps: Some(2048),
                handshake_ok: true,
            },
        );

        // 1. Manual selection must NEVER be overridden even on confirmed degradation
        let mut st_manual = PriorityDesyncFailoverState::default();
        for _ in 0..3 {
            assert!(
                evaluate_priority_with_desync_degradation(
                    true,
                    &tiers,
                    "primary-desync",
                    Some("primary-desync"),
                    &urltest_healthy,
                    &tel_slow,
                    &mut st_manual,
                )
                .is_none()
            );
        }

        // 2. When automatic, persistent low throughput with live handshake triggers failover
        let mut st_auto = PriorityDesyncFailoverState::default();
        assert!(
            evaluate_priority_with_desync_degradation(
                true,
                &tiers,
                "primary-desync",
                None,
                &urltest_healthy,
                &tel_slow,
                &mut st_auto,
            )
            .is_none()
        );
        let dec = evaluate_priority_with_desync_degradation(
            true,
            &tiers,
            "primary-desync",
            None,
            &urltest_healthy,
            &tel_slow,
            &mut st_auto,
        )
        .expect("persistent rate degradation must trigger failover");
        assert_eq!(dec.to, "backup-vless");
        assert_eq!(dec.reason, "desync_degradation");
        assert!(dec.on_backup);
    }

    #[test]
    fn subscription_all_wrappers_and_encrypted_schemes_parity() {
        let target = "https://sub.example.com/feed?a=1";
        let enc = "https%3A%2F%2Fsub.example.com%2Ffeed%3Fa%3D1";
        for wrapped in [
            format!("happ://add/{target}"),
            format!("happ://import/{target}"),
            format!("happ://sub/{enc}"),
            format!("v2raytun://import/{enc}"),
            format!("v2raytun://add/{target}"),
            format!("incy://add/{target}"),
            format!("incy://import/{enc}"),
            format!("hiddify://import/{target}"),
            format!("hiddify://add/{target}"),
            format!("clash://install-config?url={enc}"),
            format!("clashmeta://install-config?url={enc}"),
            format!("clash-verge://install-config?url={enc}"),
            format!("mihomo://install-config?url={enc}"),
            format!("flclash://install-config?url={enc}"),
            format!("karing://install-config?url={enc}"),
            format!("sing-box://import-remote-profile?url={enc}"),
            format!("v2rayng://install-config?url={enc}"),
            format!("v2rayng://install-sub?url={enc}"),
            format!("v2rayng://import/{target}"),
            format!("v2rayn://install-sub?url={enc}"),
            format!("shadowrocket://add/{enc}"),
            format!("streisand://import/{target}"),
            format!("nekobox://install-config?url={enc}"),
            format!("nekobox://import/{target}"),
            format!("amnezia://import/{target}"),
            format!("sub://{target}"),
            "ssconf://sub.example.com/feed?a=1".to_string(),
        ] {
            assert!(
                CoreManager::is_remote_or_wrapper_sub_entry(&wrapped),
                "is_remote_or_wrapper_sub_entry failed for {wrapped}"
            );
            let unwrapped = CoreManager::unwrap_subscription_entry(&wrapped);
            assert_eq!(unwrapped, target, "unwrap mismatch for {wrapped}");
        }

        for enc_scheme in [
            "happ://crypt/abc",
            "happ://crypt2/abc",
            "happ://crypt3/abc",
            "happ://crypt4/abc",
            "happ://crypt5/abc",
            "crypt/abc",
            "crypt4/abc",
            "crypt5/abc",
            "v2raytun://crypt/abc",
            "incy://crypt1/abc",
        ] {
            assert!(
                CoreManager::is_remote_or_wrapper_sub_entry(enc_scheme),
                "encrypted link rejected by is_remote_or_wrapper_sub_entry: {enc_scheme}"
            );
        }
    }

    #[tokio::test]
    async fn test_subscription_guard_yaml_persists_and_clears_without_flash_churn() {
        let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
        let dir = std::env::temp_dir().join(format!(
            "tachyon_sub_guard_yaml_{}_{}",
            std::process::id(),
            crate::crypto_gen::generate_hex(4)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let sub_file = dir.join("sub.txt");
        let valid_body = concat!(
            "vless://11111111-1111-1111-1111-111111111111@203.0.113.20:443?encryption=none#Node-1\n",
            "vless://22222222-2222-2222-2222-222222222222@203.0.113.21:443?encryption=none#Node-2\n",
            "vless://33333333-3333-3333-3333-333333333333@203.0.113.22:443?encryption=none#Node-3\n",
            "vless://44444444-4444-4444-4444-444444444444@203.0.113.23:443?encryption=none#Node-4\n",
        );
        std::fs::write(&sub_file, valid_body).expect("write valid sub");

        let yaml_path = dir.join("tachyon.yaml");
        let state = AppState::load_or_create(&yaml_path).expect("load yaml state");
        {
            let mut d = state.data.write().await;
            d.settings.core_config_path =
                dir.join("tachyon-core.json").to_string_lossy().to_string();
            d.settings.core_bin_path = dir
                .join("missing-tachyon-core")
                .to_string_lossy()
                .to_string();
            d.outbound_sources.push(crate::store::OutboundSource {
                id: "sub_yaml_guard".to_string(),
                enabled: true,
                name: "YamlGuardSub".to_string(),
                source_type: "subscription".to_string(),
                subscription_urls: vec![sub_file.to_string_lossy().to_string()],
                ..Default::default()
            });
            d.sections[0].enabled = true;
            d.sections[0].outbound_source_refs = vec!["sub_yaml_guard".to_string()];
            d.sections[0].active_selected_tag = "Node-2".to_string();
        }
        let base = { state.data.read().await.clone() };
        transaction::commit_transaction(&state, base)
            .await
            .expect("seed yaml");

        let mgr = Arc::new(CoreManager::new(Arc::clone(&state)));
        mgr.set_manual_stop(true);
        assert_eq!(
            mgr.refresh_subscription_source("sub_yaml_guard")
                .await
                .unwrap(),
            1
        );
        let seeded_yaml = std::fs::read(&yaml_path).expect("read seeded tachyon.yaml");

        // Corrupt shrink keeps LKG cached_nodes and records guard fields without writing tachyon.yaml.
        std::fs::write(
            &sub_file,
            concat!(
                "vless://11111111-1111-1111-1111-111111111111@203.0.113.20:443?encryption=none#Node-1\n",
                "bad-line-1\n",
                "bad-line-2\n",
                "bad-line-3\n",
            ),
        )
        .expect("write corrupt sub");
        assert_eq!(
            mgr.refresh_subscription_source("sub_yaml_guard")
                .await
                .unwrap(),
            0
        );
        assert_eq!(std::fs::read(&yaml_path).unwrap(), seeded_yaml);

        // Explicit save persists sub_guard_* into tachyon.yaml across cold reload.
        assert!(state.save().await.unwrap());
        let guarded_yaml = std::fs::read_to_string(&yaml_path).unwrap();
        assert!(guarded_yaml.contains("kept_lkg_partial_shrink"));
        let reloaded = AppState::load_or_create(&yaml_path).expect("reload guarded yaml");
        {
            let d = reloaded.data.read().await;
            let src = d
                .outbound_sources
                .iter()
                .find(|s| s.id == "sub_yaml_guard")
                .unwrap();
            assert_eq!(src.cached_nodes.len(), 4);
            assert_eq!(src.sub_guard_status, "kept_lkg_partial_shrink");
            #[cfg(feature = "monitoring-full")]
            assert!(!src.sub_impacted_sections.is_empty());
        }

        // Subsequent clean refresh persists cleared guard fields back into tachyon.yaml.
        std::fs::write(&sub_file, valid_body).expect("restore valid sub");
        let mgr2 = Arc::new(CoreManager::new(Arc::clone(&reloaded)));
        mgr2.set_manual_stop(true);
        assert_eq!(
            mgr2.refresh_subscription_source("sub_yaml_guard")
                .await
                .unwrap(),
            1
        );
        let cleared_yaml = std::fs::read_to_string(&yaml_path).unwrap();
        assert!(!cleared_yaml.contains("sub_guard_status"));
        assert!(!cleared_yaml.contains("sub_guard_reason"));
        assert!(!cleared_yaml.contains("sub_impacted_sections"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "monitoring-full")]
    #[tokio::test]
    async fn test_core_mgr_restore_sync_and_select_override_isolation() {
        Box::pin(async {
            let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
            let dir = std::env::temp_dir().join(format!(
                "tachyon_cm_ov_test_{}_{:08x}",
                std::process::id(),
                rand::random::<u32>()
            ));
            std::fs::create_dir_all(&dir).expect("create temp dir");
            let sec_id = format!("cm_ov_{}_{:06x}", std::process::id(), rand::random::<u32>());

            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind mock clash");
            let port = listener.local_addr().unwrap().port();
            let now_tag = Arc::new(std::sync::Mutex::new("Node-Base".to_string()));
            let now_srv = Arc::clone(&now_tag);
            let sec_srv = sec_id.clone();
            let srv = tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                while let Ok((mut sock, _)) = listener.accept().await {
                    let now_srv = Arc::clone(&now_srv);
                    let sec_srv = sec_srv.clone();
                    tokio::spawn(async move {
                        let mut raw = Vec::with_capacity(1024);
                        let mut tmp = [0u8; 1024];
                        let Some(hdr_end) = (loop {
                            if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                                break Some(pos + 4);
                            }
                            let Ok(n) = sock.read(&mut tmp).await else {
                                break None;
                            };
                            if n == 0 || raw.len() > 65536 {
                                break None;
                            }
                            raw.extend_from_slice(&tmp[..n]);
                        }) else {
                            return;
                        };
                        let (method, path, content_len) = {
                            let hdr_str = String::from_utf8_lossy(&raw[..hdr_end]);
                            let first = hdr_str.lines().next().unwrap_or("");
                            let mut parts = first.split_whitespace();
                            let method = parts.next().unwrap_or("").to_string();
                            let path = parts.next().unwrap_or("").to_string();
                            let content_len = hdr_str
                                .lines()
                                .find_map(|l| {
                                    let (k, v) = l.split_once(':')?;
                                    k.trim()
                                        .eq_ignore_ascii_case("content-length")
                                        .then(|| v.trim().parse::<usize>().ok())
                                        .flatten()
                                })
                                .unwrap_or(0);
                            (method, path, content_len)
                        };
                        while raw.len() < hdr_end + content_len {
                            let Ok(n) = sock.read(&mut tmp).await else {
                                break;
                            };
                            if n == 0 {
                                break;
                            }
                            raw.extend_from_slice(&tmp[..n]);
                        }
                        let raw_body = String::from_utf8_lossy(
                            &raw[hdr_end..raw.len().min(hdr_end + content_len)],
                        );
                        if method == "GET" && path.starts_with("/proxies") {
                            let cur = now_srv.lock().unwrap().clone();
                            let body = json!({
                                "proxies": {
                                    format!("sel-{sec_srv}"): {
                                        "type": "Selector",
                                        "now": cur,
                                        "all": ["Node-Base", "Node-JP", "Node-US"],
                                        "default": "Node-Base"
                                    }
                                }
                            })
                            .to_string();
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                body.len(),
                                body
                            );
                            let _ = sock.write_all(resp.as_bytes()).await;
                        } else if method == "PUT" && path.starts_with("/proxies/") {
                            tokio::time::sleep(Duration::from_millis(15)).await;
                            if let Ok(v) = serde_json::from_str::<Value>(&raw_body)
                                && let Some(next_name) = v.get("name").and_then(Value::as_str)
                            {
                                *now_srv.lock().unwrap() = next_name.to_string();
                            }
                            let _ = sock
                                .write_all(
                                    b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                                )
                                .await;
                        } else {
                            let _ = sock
                                .write_all(
                                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                                )
                                .await;
                        }
                    });
                }
            });

            let cfg_file = dir.join("core-cfg.json");
            std::fs::write(
                &cfg_file,
                json!({
                    "experimental": {
                        "clash_api": {
                            "external_controller": format!("127.0.0.1:{port}"),
                            "secret": ""
                        }
                    }
                })
                .to_string(),
            )
            .expect("write mock core cfg");
            let state = AppState::load_or_create(dir.join("tachyon.json")).expect("load state");
            {
                let mut d = state.data.write().await;
                d.settings.clash_api_addr = format!("127.0.0.1:{port}");
                d.settings.clash_api_secret.clear();
                d.settings.core_config_path = cfg_file.to_string_lossy().to_string();
                d.outbound_sources = vec![crate::store::OutboundSource {
                    id: "src_cm".to_string(),
                    enabled: true,
                    name: "CmNodes".to_string(),
                    source_type: "proxy_links".to_string(),
                    proxy_links: vec![
                        "vless://11111111-2222-4333-8444-555555555555@198.51.100.10:443#Node-Base"
                            .to_string(),
                        "vless://11111111-2222-4333-8444-555555555555@198.51.100.11:443#Node-JP"
                            .to_string(),
                        "vless://11111111-2222-4333-8444-555555555555@198.51.100.12:443#Node-US"
                            .to_string(),
                    ],
                    ..Default::default()
                }];
                d.sections = vec![crate::store::RoutingSection {
                    id: sec_id.clone(),
                    enabled: true,
                    label: "CmSec".to_string(),
                    action: "proxy".to_string(),
                    connection_type: "proxy".to_string(),
                    outbound_source_refs: vec!["src_cm".to_string()],
                    active_selected_tag: "Node-Base".to_string(),
                    ..Default::default()
                }];
            }
            state.live.write().await.core_running = true;
            CoreManager::invalidate_clash_cred_cache();
            let mgr = CoreManager::new(Arc::clone(&state));

            crate::temp_overrides::set_temp_override(&mgr, &sec_id, "Node-JP", 300, "cm_test")
                .await
                .expect("set temp override");
            assert_eq!(*now_tag.lock().unwrap(), "Node-JP");
            assert_eq!(
                state.data.read().await.sections[0].active_selected_tag,
                "Node-Base"
            );

            // 1. sync_active_selectors_from_runtime must NOT overwrite flash baseline with active temp target.
            boxed_fut(|| mgr.sync_active_selectors_from_runtime()).await;
            assert_eq!(
                state.data.read().await.sections[0].active_selected_tag,
                "Node-Base"
            );

            // 2. Simulate core restart falling back to Node-Base; restore_saved_selectors restores Node-JP.
            *now_tag.lock().unwrap() = "Node-Base".to_string();
            let snap = Box::new(state.data.read().await.clone());
            boxed_fut(|| mgr.restore_saved_selectors(&snap)).await;
            assert_eq!(*now_tag.lock().unwrap(), "Node-JP");
            assert_eq!(
                state.data.read().await.sections[0].active_selected_tag,
                "Node-Base"
            );

            // 3. B3 regression: concurrent sync/restore serialize with set_temp_override via selector_op_lock.
            let _ = crate::temp_overrides::cancel_override_for_state(&state, &sec_id);
            *now_tag.lock().unwrap() = "Node-Base".to_string();
            let snap_race = Box::new(state.data.read().await.clone());
            let (set_res, _, _) = tokio::join!(
                Box::pin(crate::temp_overrides::set_temp_override(
                    &mgr, &sec_id, "Node-JP", 300, "b3_race"
                )),
                Box::pin(mgr.sync_active_selectors_from_runtime()),
                Box::pin(mgr.restore_saved_selectors(&snap_race)),
            );
            assert!(set_res.is_ok(), "concurrent set must succeed: {set_res:?}");
            assert_eq!(*now_tag.lock().unwrap(), "Node-JP");
            assert!(
                crate::temp_overrides::list_active_overrides(&state)
                    .await
                    .iter()
                    .any(|o| o.section_id == sec_id && o.target_tag == "Node-JP"),
                "B3: concurrent sync/restore must NOT wipe active override or revert Clash"
            );
            assert_eq!(
                state.data.read().await.sections[0].active_selected_tag,
                "Node-Base"
            );

            // 4. Explicit manual select_section_node cancels temp override and updates flash cleanly.
            mgr.select_section_node(&sec_id, "Node-US")
                .await
                .expect("manual select");
            assert_eq!(*now_tag.lock().unwrap(), "Node-US");
            assert_eq!(
                state.data.read().await.sections[0].active_selected_tag,
                "Node-US"
            );
            assert!(
                crate::temp_overrides::list_active_overrides(&state)
                    .await
                    .into_iter()
                    .all(|o| o.section_id != sec_id)
            );
            let _ = crate::temp_overrides::cancel_override_for_state(&state, &sec_id);

            srv.abort();
            let _ = std::fs::remove_dir_all(&dir);
        })
        .await;
    }

    #[test]
    fn test_effective_core_workers_light_and_64mb() {
        assert_eq!(
            CoreManager::effective_core_workers(true, Some(512 * 1024)),
            Some(1)
        );
        assert_eq!(
            CoreManager::effective_core_workers(false, Some(60 * 1024)),
            Some(1)
        );
        assert_eq!(
            CoreManager::effective_core_workers(false, Some(64 * 1024)),
            Some(1)
        );
        assert_eq!(
            CoreManager::effective_core_workers(false, Some(128 * 1024)),
            None
        );
        assert_eq!(CoreManager::effective_core_workers(false, None), None);
    }

    #[test]
    fn test_probe_tls_and_subscription_benchmark_cli_arg_builders() {
        let p_args = CoreManager::build_probe_tls_args(
            "example.com:8443",
            Some("198.51.100.10"),
            Some("cdn.example.com"),
            Some(443),
            Some("chrome"),
            Some("/health"),
            Some("0x40"),
            Some(3000),
        );
        assert_eq!(
            p_args,
            vec![
                "probe-tls",
                "example.com:8443",
                "--ip",
                "198.51.100.10",
                "--sni",
                "cdn.example.com",
                "--port",
                "443",
                "--fingerprint",
                "chrome",
                "--http-get",
                "/health",
                "--routing-mark",
                "0x40",
                "--timeout-ms",
                "3000",
                "--format",
                "json",
            ]
        );

        let b_args = CoreManager::build_subscription_benchmark_args(
            "https://sub.example.com/list",
            Some("https://cp.cloudflare.com/generate_204"),
            Some(3),
            Some(2500),
            Some(4),
            None,
            None,
            Some(5),
        );
        assert_eq!(
            b_args,
            vec![
                "subscription",
                "benchmark",
                "https://sub.example.com/list",
                "--url",
                "https://cp.cloudflare.com/generate_204",
                "--rounds",
                "3",
                "--timeout",
                "2500",
                "--concurrency",
                "4",
                "--top",
                "5",
                "--format",
                "json",
            ]
        );
    }

    #[test]
    fn test_chapters_1_3_clash_api_modes_metrics_link_reload_plan_and_tailscale_ping() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("build tokio rt");
        rt.block_on(boxed_fut(|| async {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            use tokio::net::TcpListener;

            let dir = std::env::temp_dir().join(format!(
                "tachyon_ch1_3_core_{}_{:08x}",
                std::process::id(),
                rand::random::<u32>()
            ));
            std::fs::create_dir_all(&dir).expect("create temp dir");
            let cfg_file = dir.join("config.json");
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let port = listener.local_addr().unwrap().port();
            std::fs::write(
                &cfg_file,
                json!({
                    "experimental": {
                        "clash_api": {
                            "external_controller": format!("127.0.0.1:{port}"),
                            "secret": ""
                        }
                    }
                })
                .to_string(),
            )
            .expect("write cfg");

            let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
            {
                let mut d = state.data.write().await;
                d.settings.core_config_path = cfg_file.to_string_lossy().to_string();
                d.settings.clash_api_addr = format!("127.0.0.1:{port}");
                d.settings.clash_api_secret.clear();
            }
            {
                let mut live = state.live.write().await;
                live.core_running = true;
            }
            let mgr = CoreManager::new(Arc::clone(&state));
            CoreManager::invalidate_clash_cred_cache();

            let active_mode = Arc::new(std::sync::Mutex::new("rule".to_string()));
            let mode_srv = Arc::clone(&active_mode);
            let srv = tokio::spawn(async move {
                while let Ok((mut stream, _)) = listener.accept().await {
                    let mode_srv = Arc::clone(&mode_srv);
                    tokio::spawn(async move {
                        let mut buf = vec![0u8; 16384];
                        let n = stream.read(&mut buf).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let mut lines = req.lines();
                        let line0 = lines.next().unwrap_or("");
                        let mut parts = line0.split_whitespace();
                        let method = parts.next().unwrap_or("");
                        let path = parts.next().unwrap_or("");
                        let body = req.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");
                        let resp = match (method, path) {
                            ("POST", "/tachyon/reload-plan") => {
                                let json_body = json!({
                                    "mode": "in_place",
                                    "in_place": true,
                                    "changed": true,
                                    "reasons": [],
                                    "changed_sections": ["route"]
                                })
                                .to_string();
                                format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                    json_body.len(),
                                    json_body
                                )
                            }
                            ("GET", "/configs") => {
                                let cur = mode_srv.lock().unwrap().clone();
                                let json_body = json!({
                                    "mode": cur,
                                    "mode-list": ["rule", "global", "direct", "work"]
                                })
                                .to_string();
                                format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                    json_body.len(),
                                    json_body
                                )
                            }
                            ("PATCH", "/configs") => {
                                if let Ok(v) = serde_json::from_str::<Value>(body)
                                    && let Some(m) = v.get("mode").and_then(Value::as_str)
                                {
                                    *mode_srv.lock().unwrap() = m.to_string();
                                }
                                "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                            }
                            ("GET", "/metrics") => {
                                let prom = "# TYPE tachyon_connections gauge\ntachyon_connections 4\n";
                                format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain; version=0.0.4\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                    prom.len(),
                                    prom
                                )
                            }
                            ("GET", "/proxies/edge-1/link") => {
                                let json_body = json!({
                                    "name": "edge-1",
                                    "type": "vless",
                                    "link": "vless://aaa@198.51.100.1:443#edge-1"
                                })
                                .to_string();
                                format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                    json_body.len(),
                                    json_body
                                )
                            }
                            ("GET", "/tailscale") => {
                                let json_body = json!({
                                    "endpoints": [{
                                        "tag": "ts-main",
                                        "peers": [{
                                            "tailscale_ips": ["100.64.0.2"],
                                            "active": true,
                                            "online": true
                                        }]
                                    }]
                                })
                                .to_string();
                                format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                    json_body.len(),
                                    json_body
                                )
                            }
                            ("GET", p) if p.starts_with("/tailscale/ts-main/ping?") => {
                                let json_body = json!({ "latency": 12.4 }).to_string();
                                format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                    json_body.len(),
                                    json_body
                                )
                            }
                            _ => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(),
                        };
                        let _ = stream.write_all(resp.as_bytes()).await;
                    });
                }
            });

            let snap = Box::new(state.data.read().await.clone());
            let plan = boxed_fut(|| mgr.preview_reload_plan_for_store(&snap)).await;
            assert_eq!(plan["mode"], json!("in_place"));
            assert_eq!(plan["zero_downtime"], json!(true));

            let modes_before = mgr.get_clash_mode_info().await;
            assert_eq!(modes_before["mode"], json!("rule"));
            assert!(
                modes_before["mode_list"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|m| m == "work")
            );
            let set_res = mgr.set_clash_mode("work").await.expect("set_clash_mode");
            assert_eq!(set_res["mode"], json!("work"));
            assert_eq!(state.data.read().await.settings.clash_mode, "work");
            let modes_after = mgr.get_clash_mode_info().await;
            assert_eq!(modes_after["mode"], json!("work"));

            let metrics = mgr.get_core_metrics().await.expect("get_core_metrics");
            assert!(metrics.contains("tachyon_connections 4"));

            let link = mgr.get_proxy_link("edge-1").await.expect("get_proxy_link");
            assert_eq!(link["link"], json!("vless://aaa@198.51.100.1:443#edge-1"));

            let ping = mgr
                .ping_tailscale_peer("", "100.64.0.2", 3000)
                .await
                .expect("ping_tailscale_peer");
            assert_eq!(ping["latency"], json!(12.4));
            assert_eq!(ping["direct"], json!(true));
            assert_eq!(ping["path"], json!("direct"));

            srv.abort();
            let _ = std::fs::remove_dir_all(&dir);
        }));
    }

    #[test]
    fn test_extract_bracket_index_handles_unclosed_dns_servers_format() {
        assert_eq!(
            CoreManager::extract_bracket_index(
                "run: dns section: dns.servers[10: dns server type \"openconnect\" not implemented yet",
                "servers"
            ),
            Some(10)
        );
        assert_eq!(
            CoreManager::extract_bracket_index(
                "route.rules[3].ip_is_local: json: unknown field \"ip_is_local\"",
                "rules"
            ),
            Some(3)
        );
        assert_eq!(
            CoreManager::extract_bracket_index("dns.servers[abc: bad", "servers"),
            None
        );
    }

    #[test]
    fn test_strip_optional_unknown_fields_handles_rc6_route_fields_and_unimplemented_dns() {
        let mut cfg = json!({
            "dns": {
                "servers": [
                    { "type": "openconnect", "tag": "dns-oc-corp", "endpoint": "corp-oc" },
                    { "type": "udp", "tag": "dns-remote", "server": "1.1.1.1", "server_port": 53 }
                ],
                "rules": [
                    { "action": "route", "domain_suffix": ["corp.internal"], "server": "dns-oc-corp" },
                    { "action": "route", "domain_suffix": ["example.com"], "server": "dns-remote" }
                ]
            },
            "route": {
                "rules": [
                    {
                        "action": "resolve",
                        "inbound": ["srv-1"],
                        "server": "dns-remote",
                        "reject_unresolved_direct": true
                    },
                    {
                        "action": "reject",
                        "inbound": ["srv-1"],
                        "ip_is_local": true
                    },
                    {
                        "action": "reject",
                        "inbound": ["srv-1"],
                        "ip_is_local": true,
                        "ip_cidr": ["10.0.0.0/8"]
                    }
                ]
            }
        });

        assert!(CoreManager::strip_optional_unknown_fields(
            &mut cfg,
            "run: dns section: dns.servers[0: dns server type \"openconnect\" not implemented yet"
        ));
        let dns_servers = cfg["dns"]["servers"].as_array().unwrap();
        assert_eq!(dns_servers.len(), 1);
        assert_eq!(dns_servers[0]["tag"], json!("dns-remote"));
        let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
        assert_eq!(dns_rules.len(), 1);
        assert_eq!(dns_rules[0]["server"], json!("dns-remote"));

        assert!(CoreManager::strip_optional_unknown_fields(
            &mut cfg,
            "route.rules[0].reject_unresolved_direct: unknown field \"reject_unresolved_direct\""
        ));
        assert!(
            cfg["route"]["rules"][0]
                .get("reject_unresolved_direct")
                .is_none()
        );
        assert_eq!(cfg["route"]["rules"][0]["action"], json!("resolve"));
        assert_eq!(cfg["route"]["rules"][0]["server"], json!("dns-remote"));

        assert!(CoreManager::strip_optional_unknown_fields(
            &mut cfg,
            "route.rules[1].ip_is_local: json: unknown field \"ip_is_local\""
        ));
        let route_rules = cfg["route"]["rules"].as_array().unwrap();
        // Standalone `{action: reject, inbound: [srv-1], ip_is_local: true}` must be removed whole
        // (never turned into catch-all reject), while the rule that also has `ip_cidr` stays.
        assert_eq!(route_rules.len(), 2);
        assert_eq!(route_rules[0]["action"], json!("resolve"));
        assert!(route_rules[1].get("ip_is_local").is_none());
        assert_eq!(route_rules[1]["ip_cidr"], json!(["10.0.0.0/8"]));
    }

    #[test]
    fn test_strip_broken_ruleset_removes_remote_only_fields() {
        let mut cfg = json!({
            "route": {
                "rule_set": [{
                    "tag": "trs-youtube",
                    "type": "remote",
                    "format": "binary",
                    "url": "https://example.org/youtube.trs",
                    "initial_path": "/tmp/youtube.trs",
                    "http_client": "tachyon-direct-download",
                    "update_interval": "1d",
                    "delta_update": true,
                    "mmap": true,
                    "cache_interval": "1h",
                    "cache_file": true,
                    "mode": "mmap"
                }]
            }
        });

        assert!(CoreManager::strip_broken_entity_from_cfg(
            &mut cfg,
            "route.rule_set[0]: failed to fetch"
        ));
        let rs = cfg["route"]["rule_set"][0].as_object().unwrap();
        assert_eq!(rs.get("type"), Some(&json!("local")));
        assert_eq!(rs.get("format"), Some(&json!("source")));
        assert!(rs.get("path").is_some());
        for removed in [
            "url",
            "download_detour",
            "http_client",
            "update_interval",
            "delta_update",
            "initial_path",
            "mmap",
            "cache_interval",
            "cache_file",
            "mode",
        ] {
            assert!(
                !rs.contains_key(removed),
                "field {removed} must be stripped"
            );
        }
    }

    #[test]
    fn test_should_probe_clash_proxy_entry_allows_system_direct_only() {
        assert!(CoreManager::should_probe_clash_proxy_entry(
            "direct", "Direct", false
        ));
        assert!(CoreManager::should_probe_clash_proxy_entry(
            "direct", "direct", false
        ));
        assert!(!CoreManager::should_probe_clash_proxy_entry(
            "lo-direct-out",
            "direct",
            false
        ));
        assert!(!CoreManager::should_probe_clash_proxy_entry(
            "lan-direct-out",
            "direct",
            false
        ));
        assert!(!CoreManager::should_probe_clash_proxy_entry(
            "iface-wan",
            "direct",
            false
        ));
        assert!(!CoreManager::should_probe_clash_proxy_entry(
            "iface-wan",
            "vless",
            false
        ));
        assert!(!CoreManager::should_probe_clash_proxy_entry(
            "sel-Main", "Selector", true
        ));
        assert!(!CoreManager::should_probe_clash_proxy_entry(
            "bal-Main-prio",
            "Priority",
            false
        ));
        assert!(!CoreManager::should_probe_clash_proxy_entry(
            "block-out",
            "Block",
            false
        ));
        assert!(!CoreManager::should_probe_clash_proxy_entry(
            "reject-out",
            "reject",
            false
        ));
        assert!(!CoreManager::should_probe_clash_proxy_entry(
            "dns-out", "dns", false
        ));
        assert!(CoreManager::should_probe_clash_proxy_entry(
            "de-node-1",
            "VLESS",
            false
        ));
    }

    #[test]
    fn test_apply_quarantine_failure_step_isolates_runtime_endpoint_without_dropping_other_outbounds()
     {
        let store = crate::store::RouterStoreData::empty_base();
        let mut cfg = json!({
            "endpoints": [
                { "type": "openvpn-client", "tag": "ovpn-broken", "server": "1.2.3.4", "server_port": 1194 }
            ],
            "outbounds": [
                { "type": "direct", "tag": "direct" },
                { "type": "vless", "tag": "vless-ok", "server": "5.6.7.8", "server_port": 443 },
                { "type": "selector", "tag": "sel-main", "outbounds": ["ovpn-broken", "vless-ok"] }
            ],
            "route": {
                "final": "direct",
                "rules": [
                    { "domain": ["a.example"], "outbound": "ovpn-broken" },
                    { "domain": ["b.example"], "outbound": "vless-ok" }
                ]
            }
        });
        let mut quarantined = BTreeMap::new();
        let reason = "tachyon-core exited immediately with exit status: 1: run: endpoints[0]: openvpn mode tls is not implemented yet";
        let changed =
            CoreManager::apply_quarantine_failure_step(&store, &mut cfg, &mut quarantined, reason);
        assert!(changed, "endpoints[0] runtime error must be isolated");
        assert!(
            cfg["endpoints"].as_array().unwrap().is_empty(),
            "broken endpoint must be removed"
        );
        let obs = cfg["outbounds"].as_array().unwrap();
        assert!(
            obs.iter().any(|o| o["tag"] == "vless-ok") && obs.iter().any(|o| o["tag"] == "direct"),
            "unrelated healthy outbounds must stay untouched: {obs:?}"
        );
        assert!(
            !obs.iter().find(|o| o["tag"] == "sel-main").unwrap()["outbounds"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == "ovpn-broken"),
            "selector must not keep dangling tag to stripped endpoint"
        );
    }
}
