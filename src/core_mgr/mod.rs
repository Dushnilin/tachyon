//! `tachyon-core` process lifecycle manager, Clash API & `/tachyon/*` client,
//! Autonomous Watchdog + Reconciler loop, subscription fetcher, and parallel RTT prober.

use crate::store::JsonMapExt;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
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

mod clash_http;
#[cfg(test)]
#[path = "tests.rs"]
mod core_mgr_tests;
mod desync_failover;
mod subscriptions;
mod warp_and_telemetry;

#[allow(unused_imports)]
use clash_http::*;
#[allow(unused_imports)]
pub(crate) use clash_http::{read_inbound_port_from_config, split_http_response_bytes};
#[allow(unused_imports)]
use desync_failover::*;
#[allow(unused_imports)]
pub use desync_failover::{
    DESYNC_ACTIVE_DEMAND_MIN_AGE_MS, DESYNC_ACTIVE_DEMAND_MIN_BYTES, DESYNC_BACKUP_IDLE_MAX_BPS,
    DESYNC_BACKUP_IDLE_TICKS_REQUIRED, DESYNC_DEGRADATION_FAIL_THRESHOLD,
    DESYNC_DEGRADATION_HEALTHY_PROBE_BACKOFF_SECS, DESYNC_DEGRADATION_MIN_BPS,
    DESYNC_DEGRADATION_PROBE_COOLDOWN_SECS, DESYNC_DEGRADATION_RECOVERY_THRESHOLD,
    DESYNC_DEGRADATION_RESET_STALLED_MS, DESYNC_HEALTHY_BULK_BPS, DESYNC_HEALTHY_STEP_RESET_SECS,
    DESYNC_QUARANTINE_LADDER_SECS, DESYNC_RECOVERY_DEFERRAL_CAP_SECS,
    DESYNC_RECOVERY_SHAPED_MIN_BPS, DESYNC_RECOVERY_SHAPED_MIN_RTT_MS, DESYNC_STALL_MAX_BYTES,
    DESYNC_STALL_MIN_BYTES, DesyncProbeVerdict, NodeDesyncTelemetry, PriorityDesyncFailoverState,
    PriorityFailoverDecision, classify_desync_probe_outcome,
    classify_desync_recovery_probe_outcome, evaluate_priority_with_desync_degradation,
    is_node_desync_degraded, parse_desync_telemetry_from_anomalies_and_connections,
};
#[allow(unused_imports)]
pub(crate) use desync_failover::{
    active_desync_selector_overrides, cancel_diverged_desync_overrides,
    check_or_cancel_desync_override_for_section, collect_blocked_outbound_tags,
    filter_anomalies_payload, lookup_desync_recipe_id,
};
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use desync_failover::{
    classify_desync_probe_outcome_with_bulk_hosts, reset_priority_desync_runtime_state,
};
#[allow(unused_imports)]
use warp_and_telemetry::*;
#[allow(unused_imports)]
pub use warp_and_telemetry::{DEFAULT_WARP_AWG_I1, WarpAccountBundle};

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
    self_weak: std::sync::Weak<Self>,
    pub state: Arc<AppState>,
    proc: Mutex<Option<(Child, Instant)>>,
    pub(crate) reload_lock: Mutex<()>,
    sub_refresh_lock: Mutex<()>,
    sub_last_attempt: Mutex<HashMap<String, i64>>,
    prev_totals: Mutex<Option<TrafficSampleBaseline>>,
    last_net_stack_fingerprint: Mutex<Option<String>>,
    last_proxy_mode: Mutex<Option<String>>,
    last_synced_network_id: Mutex<Option<String>>,
    intentional_stop: AtomicBool,
    shutting_down: AtomicBool,
    auto_rollback_in_flight: AtomicBool,
    desync_tick_in_flight: AtomicBool,
    desync_confirm_in_flight: AtomicBool,
    desync_eval_lock: Mutex<()>,
    last_ipv6_resync_ts: PortableAtomicU64,
    boot_recovery_attempts: AtomicU32,
    last_boot_recovery_ts: PortableAtomicU64,
    pub(crate) in_verify_fix: AtomicBool,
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
    } else if method == "POST"
        && (path == "/tachyon/route-check"
            || path.starts_with("/tachyon/route-check/")
            || path.starts_with("/tachyon/route-check?"))
    {
        // Match tachyon-core clash_api.rs: TCP probes default to enabled with a
        // 5000ms budget clamped to 200..=15000ms.
        let parsed = body.and_then(|b| serde_json::from_str::<Value>(b).ok());
        let probe_ms = parsed
            .as_ref()
            .filter(|v| {
                let is_udp = v
                    .get("network")
                    .and_then(Value::as_str)
                    .is_some_and(|n| n.trim().eq_ignore_ascii_case("udp"));
                let want_probe = v.get("probe").and_then(Value::as_bool).unwrap_or(!is_udp);
                want_probe && !is_udp
            })
            .map(|v| {
                v.get("timeout")
                    .and_then(Value::as_u64)
                    .unwrap_or(5_000)
                    .clamp(200, 15_000)
            })
            .unwrap_or(0);
        Duration::from_millis(probe_ms.saturating_add(2000).min(30_000))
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
    } else if path.starts_with("/tachyon/desync/probe") {
        Duration::from_secs(10)
    } else if path.starts_with("/tachyon/desync/diagnose") {
        Duration::from_secs(15)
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

    #[cfg(test)]
    pub(crate) fn test_clash_cred_lock() -> &'static tokio::sync::Mutex<()> {
        static LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
        LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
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
        Arc::new_cyclic(|weak| Self {
            self_weak: weak.clone(),
            state,
            proc: Mutex::new(None),
            reload_lock: Mutex::new(()),
            sub_refresh_lock: Mutex::new(()),
            sub_last_attempt: Mutex::new(HashMap::new()),
            prev_totals: Mutex::new(None),
            last_net_stack_fingerprint: Mutex::new(None),
            last_proxy_mode: Mutex::new(None),
            last_synced_network_id: Mutex::new(None),
            intentional_stop: AtomicBool::new(false),
            shutting_down: AtomicBool::new(false),
            auto_rollback_in_flight: AtomicBool::new(false),
            desync_tick_in_flight: AtomicBool::new(false),
            desync_confirm_in_flight: AtomicBool::new(false),
            desync_eval_lock: Mutex::new(()),
            last_ipv6_resync_ts: PortableAtomicU64::new(0),
            boot_recovery_attempts: AtomicU32::new(0),
            last_boot_recovery_ts: PortableAtomicU64::new(0),
            in_verify_fix: AtomicBool::new(false),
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

    pub fn mark_shutting_down(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
    }

    pub fn is_shutting_down(&self) -> bool {
        self.shutting_down.load(Ordering::SeqCst)
    }

    pub async fn is_watchdog_effectively_running(&self) -> bool {
        let enabled = { self.state.data.read().await.settings.enable_watchdog };
        enabled && !self.is_shutting_down() && !self.is_manually_stopped()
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
                    obj.set_str("format", "source");
                    obj.set_val("path", json!(json_path.to_string_lossy()));
                } else {
                    let fallback_json = Self::write_empty_ruleset_stub(&tag, Some(&rs_path_str));
                    obj.set_str("format", "source");
                    obj.set_val("path", json!(fallback_json.to_string_lossy()));
                }
                continue;
            }
            #[cfg(not(feature = "adguard-hosts"))]
            if is_adguard {
                let _ = std::fs::remove_file(rs_path);
                let fallback_json = Self::write_empty_ruleset_stub(&tag, Some(&rs_path_str));
                obj.set_str("format", "source");
                obj.set_val("path", json!(fallback_json.to_string_lossy()));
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
            obj.set_str("format", "source");
            obj.set_val("path", json!(fallback_json.to_string_lossy()));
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
        store_snapshot: &crate::store::RouterStoreData,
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
                let Some(sec_id) =
                    Self::extract_section_id_from_tag_with_store(out_tag, store_snapshot)
                else {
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
                    obj.set_str("format", "source");
                    obj.set_val("path", json!(fallback_json.to_string_lossy()));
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
            || configured == "/etc/tachyon/tachyon.yaml"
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
            let removals: Vec<&str> = crate::yaml_codec::DATA_PLANE_TOP_KEYS
                .iter()
                .copied()
                .filter(|k| !dp_map.contains_key(*k))
                .collect();
            let existing_raw = std::fs::read_to_string(path).ok();
            let parsed_existing = existing_raw
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .and_then(|s| crate::yaml_codec::parse_yaml(s).ok());
            let has_cp_in_existing = parsed_existing
                .as_ref()
                .and_then(Value::as_object)
                .is_some_and(|m| m.keys().any(|k| crate::yaml_codec::is_control_plane_key(k)));

            let yaml = if let (Some(existing), Some(Value::Object(existing_map))) =
                (existing_raw.as_deref(), parsed_existing.as_ref())
                && has_cp_in_existing
            {
                crate::yaml_codec::patch_yaml_sections(existing, &dp_map, &removals).unwrap_or_else(
                    |_| {
                        let mut merged = existing_map.clone();
                        for rem in &removals {
                            merged.remove(*rem);
                        }
                        for (k, v) in &dp_map {
                            merged.insert(k.clone(), v.clone());
                        }
                        crate::yaml_codec::to_yaml_string(&Value::Object(merged))
                    },
                )
            } else {
                let lkg_cp = if path.file_name().and_then(|s| s.to_str()) == Some("tachyon.yaml") {
                    let lkg_path = path.with_file_name("tachyon.known_good.yaml");
                    std::fs::read_to_string(&lkg_path)
                        .ok()
                        .and_then(|s| crate::yaml_codec::parse_yaml(&s).ok())
                        .and_then(|v| v.as_object().cloned())
                } else {
                    None
                };
                if let Some(lkg_map) = lkg_cp
                    && lkg_map
                        .keys()
                        .any(|k| crate::yaml_codec::is_control_plane_key(k))
                {
                    let mut merged = dp_map;
                    for (k, v) in lkg_map {
                        if crate::yaml_codec::is_control_plane_key(&k) {
                            merged.insert(k, v);
                        }
                    }
                    crate::yaml_codec::to_yaml_string(&Value::Object(merged))
                } else {
                    crate::yaml_codec::to_yaml_string(&v1)
                }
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

    fn extract_section_id_from_tag_with_store(
        tag: &str,
        store: &crate::store::RouterStoreData,
    ) -> Option<String> {
        let t = tag.trim();
        for prefix in ["sec-", "bal-", "urltest-", "pri-", "sel-", "desync-"] {
            if let Some(rest) = t.strip_prefix(prefix) {
                let trimmed = rest
                    .strip_suffix("-out")
                    .or_else(|| rest.strip_suffix("-mix"))
                    .unwrap_or(rest);
                if let Some(best) = store
                    .sections
                    .iter()
                    .filter(|s| {
                        !s.id.is_empty()
                            && (trimmed == s.id
                                || trimmed
                                    .strip_prefix(s.id.as_str())
                                    .is_some_and(|tail| tail.starts_with('-')))
                    })
                    .max_by_key(|s| s.id.len())
                {
                    return Some(best.id.clone());
                }
            }
        }
        Self::extract_section_id_from_tag(t)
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
        if let Some(sec_id) = Self::extract_section_id_from_tag_with_store(tag, store)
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
                    && let Some(sec_id) =
                        Self::extract_section_id_from_tag_with_store(group_tag, store)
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
                    && let Some(sec_id) =
                        Self::extract_section_id_from_tag_with_store(out_tag, store)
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
        Self::extract_section_id_from_tag_with_store(tag, store)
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
                    format!("Секция '{n}'")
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
            if matches!(
                tag,
                "tproxy-in" | "ebpf-in" | "tun-in" | "mixed-in" | "dns-in"
            ) {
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
                    if matches!(
                        tag,
                        "direct" | "block" | "tproxy-in" | "ebpf-in" | "tun-in" | "dns-in"
                    ) {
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
                            map.set_val("default", json!(first));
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
                    map.set_str("detour", "direct");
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
                route_map.set_str("default_domain_resolver", "dns-remote");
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
            && !matches!(
                tag.as_str(),
                "tproxy-in" | "ebpf-in" | "tun-in" | "mixed-in" | "dns-in"
            )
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
            rs_obj.set_str("type", "local");
            rs_obj.set_str("format", "source");
            rs_obj.set_val("path", json!(fallback_json.to_string_lossy()));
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

    pub(crate) fn apply_quarantine_failure_step(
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
        Self::sanitize_broken_custom_local_rulesets(store_snapshot, &mut cfg, &mut quarantined);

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

    pub(crate) async fn run_core_check_with_ext_and_overlay(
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
        #[cfg(unix)]
        {
            let extra_high_fds =
                crate::platform::collect_open_high_fds(crate::platform::PRE_EXEC_LOW_FD_MAX + 1);
            // SAFETY: `close_inherited_fds_async_signal_safe` calls only async-signal-safe
            // `fcntl` and `close` without heap allocations or locks after `fork()`, ensuring
            // `tachyon-core` never inherits procd locks (such as `fd 1000`) or parent sockets.
            unsafe {
                cmd.pre_exec(move || {
                    crate::platform::close_inherited_fds_async_signal_safe(&extra_high_fds);
                    Ok(())
                });
            }
        }
    }

    async fn spawn_and_verify_core(
        bin_path: &str,
        cfg_path: &Path,
        memory_limit_mb: u32,
        overlay_path: Option<&str>,
        adaptive_checkpoint_paths: Option<&str>,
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
        if let Some(ckpt_paths) = adaptive_checkpoint_paths
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            cmd.env(crate::adaptive_checkpoints::CHECKPOINT_ENV_VAR, ckpt_paths);
        }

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
        wan6_available: bool,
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
            Self::sanitize_broken_custom_local_rulesets(store_snapshot, &mut cfg, &mut quarantined);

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

        crate::keenetic_policy::validate(store_snapshot)?;
        let ipv6_active =
            crate::store::resolve_effective_ipv6_state(&store_snapshot.settings, wan6_available)
                .is_active();
        crate::keenetic_policy::validate_listeners(
            &store_snapshot.settings,
            &prepared_cfg,
            ipv6_active,
        )?;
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
        let mut store_snapshot = Box::new(self.state.data.read().await.clone());
        let veto = boxed_fut(|| net_stack::hold_kill_switch(&store_snapshot)).await;
        boxed_fut(|| self.stop_locked()).await;
        boxed_fut(Self::stop_and_disable_stock_core_service).await;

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
        boxed_fut(|| self.resolve_uncached_sources_via_core(&mut store_snapshot)).await;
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
                startup_wan6.wan6_available,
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
        net_stack::set_ebpf_runtime_fallback_active(false);
        *self.last_synced_network_id.lock().await = None;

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
        let adaptive_ckpt_env =
            crate::adaptive_checkpoints::build_core_restore_env_value(&store_snapshot);
        if let Some(ec_addr) = prepared_cfg
            .get("experimental")
            .and_then(|e| e.get("clash_api"))
            .and_then(|c| c.get("external_controller"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            && !Self::wait_for_tcp_port_release(ec_addr, Duration::from_millis(1200)).await
        {
            boxed_fut(Self::stop_and_disable_stock_core_service).await;
            boxed_fut(|| self.stop_locked()).await;
            let _ = Self::wait_for_tcp_port_release(ec_addr, Duration::from_millis(2000)).await;
        }
        let mut child = match boxed_fut(|| {
            Self::spawn_and_verify_core(
                &bin_path,
                &cfg_path,
                mem_limit,
                overlay_path,
                adaptive_ckpt_env.as_deref(),
            )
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
                        Self::spawn_and_verify_core(
                            &bin_path,
                            &cfg_path,
                            mem_limit,
                            overlay_path,
                            adaptive_ckpt_env.as_deref(),
                        )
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
                        Self::spawn_and_verify_core(
                            &bin_path,
                            &cfg_path,
                            mem_limit,
                            overlay_path,
                            adaptive_ckpt_env.as_deref(),
                        )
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
            self.maybe_flush_conntrack_after_mode_switch(&store_snapshot.settings.proxy_mode)
                .await;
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
        if store_snapshot.settings.proxy_mode == "ebpf" {
            let _ = self
                .sync_ebpf_policy_live(&store_snapshot, post_net_wan6.wan6_available)
                .await;
            boxed_fut(|| self.reconcile_ebpf_runtime_fallback(&store_snapshot)).await;
        }
        let nft_ok =
            net_stack::check_nft_table_active_for_mode(&store_snapshot.settings.proxy_mode).await;

        {
            let mut live = self.state.live.write().await;
            live.core_running = true;
            live.core_pid = Some(pid);
            live.core_identity = identity;
            live.nft_table_active = nft_ok;
            live.safe_minimal_active = safe_minimal_active;
            live.emergency_bypass_active = false;
            live.emergency_bypass_since = 0;
            live.emergency_bypass_reason.clear();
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
        {
            let mut wd = self.watchdog.lock().await;
            wd.emergency_bypass_active = false;
            wd.emergency_bypass_since = 0;
            wd.emergency_bypass_reason.clear();
        }
        boxed_fut(|| self.restore_saved_selectors(&store_snapshot)).await;
        boxed_fut(|| self.reapply_device_rate_limits(&store_snapshot)).await;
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
                    post_net_wan6.wan6_available,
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
                    Self::invalidate_clash_cred_cache();
                    boxed_fut(|| self.restore_saved_selectors(&store_snapshot)).await;
                    boxed_fut(|| self.reapply_device_rate_limits(&store_snapshot)).await;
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
        let _ = boxed_fut(|| self.sync_network_state("startup")).await;
        Ok(())
    }

    pub(crate) fn should_resync_startup_ipv6(
        startup_ipv6_state: crate::store::EffectiveIpv6State,
        post_ipv6_state: crate::store::EffectiveIpv6State,
        cfg_matches: bool,
    ) -> bool {
        post_ipv6_state != startup_ipv6_state && !cfg_matches
    }

    pub(crate) fn should_flush_conntrack_on_mode_switch(
        prev_mode: Option<&str>,
        next_mode: &str,
    ) -> bool {
        prev_mode.is_some_and(|p| p.trim().eq_ignore_ascii_case("ebpf"))
            && next_mode.trim().eq_ignore_ascii_case("tproxy")
    }

    async fn maybe_flush_conntrack_after_mode_switch(&self, next_mode: &str) {
        let next_norm = next_mode.trim().to_ascii_lowercase();
        let prev = {
            let mut guard = self.last_proxy_mode.lock().await;
            guard.replace(next_norm.clone())
        };
        if Self::should_flush_conntrack_on_mode_switch(prev.as_deref(), &next_norm) {
            let flushed = net_stack::flush_conntrack_best_effort().await;
            let msg = if flushed {
                "ebpf -> tproxy: flushed conntrack table to prevent ct mark == 0 flow bypass"
            } else {
                "ebpf -> tproxy: conntrack flush skipped (utility missing or unavailable)"
            };
            self.state
                .live
                .write()
                .await
                .push_event("info", "net_stack", msg);
        }
    }

    fn compute_net_stack_fingerprint(
        store: &crate::store::RouterStoreData,
        safe_minimal_active: bool,
        wan6_available: bool,
    ) -> String {
        let mut hasher = Sha256::new();
        hasher.update(store.settings.proxy_mode.as_bytes());
        if store.settings.selected_policies() {
            hasher.update(b"keenetic-selected");
            for id in &store.settings.keenetic_policy_ids {
                hasher.update(id.as_bytes());
            }
            hasher.update(store.settings.entware_dns_port.to_le_bytes());
        }
        hasher.update([
            u8::from(safe_minimal_active),
            u8::from(wan6_available),
            u8::from(
                store.settings.proxy_mode == "ebpf" && net_stack::ebpf_runtime_fallback_active(),
            ),
        ]);
        hasher.update([
            u8::from(store.settings.tcp_bbr),
            u8::from(store.settings.smart_queue),
            u8::from(store.settings.dont_touch_dhcp),
            u8::from(store.settings.enable_yacd),
            u8::from(store.settings.server_subscription_enabled),
            u8::from(store.settings.server_sub_wan_enabled),
        ]);
        hasher.update(store.settings.server_sub_wan_port.to_le_bytes());
        hasher.update(store.settings.tcp_profile.as_bytes());
        hasher.update(store.settings.sqm_interface.as_bytes());
        hasher.update(store.settings.sqm_upload_kbps.to_le_bytes());
        hasher.update(store.settings.sqm_download_kbps.to_le_bytes());
        #[cfg(feature = "server-inbounds")]
        for srv in &store.servers {
            hasher.update(srv.id.as_bytes());
            hasher.update([
                u8::from(srv.enabled),
                u8::from(srv.open_firewall_port),
                u8::from(srv.trusttunnel_quic),
            ]);
            hasher.update(srv.listen.as_bytes());
            hasher.update(srv.listen_port.to_le_bytes());
            hasher.update(srv.listen_port_range.as_bytes());
            hasher.update(srv.protocol.as_bytes());
            hasher.update(srv.transport.as_bytes());
            hasher.update(srv.mieru_transport.as_bytes());
            hasher.update(srv.wdtt_raw_port.to_le_bytes());
            hasher.update(srv.inbound_json.as_bytes());
        }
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

    pub(crate) fn service_autostart_enabled() -> bool {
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
    pub(crate) fn is_pid_running_non_zombie(pid: u32) -> bool {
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
        self.mark_shutting_down();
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
        net_stack::set_ebpf_runtime_fallback_active(false);
        let teardown_res =
            net_stack::teardown_network_stack_with_mode_checked(keep_fail_closed).await;
        let mut live = self.state.live.write().await;
        live.core_running = false;
        live.core_pid = None;
        live.core_identity = None;
        if teardown_res.is_ok() {
            live.nft_table_active = false;
        }
        live.safe_minimal_active = false;
        teardown_res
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

    /// Stop and disable any stock `/etc/init.d/tachyon-core` procd service installed by `.apk`/`.ipk`
    /// so it does not compete with `tachyon` for `/tmp/tachyon-core/cache.db.lock` or firewall rules.
    pub(crate) async fn stop_and_disable_stock_core_service() {
        #[cfg(target_os = "linux")]
        {
            if crate::platform::is_entware() {
                return;
            }
            let init_path = std::path::Path::new("/etc/init.d/tachyon-core");
            if !init_path.exists() {
                return;
            }
            let mut removed_rc = false;
            if let Ok(entries) = std::fs::read_dir("/etc/rc.d") {
                for entry in entries.flatten() {
                    let s = entry.file_name().to_string_lossy().into_owned();
                    if (s.starts_with('S') || s.starts_with('K'))
                        && s.contains("tachyon-core")
                        && std::fs::remove_file(entry.path()).is_ok()
                    {
                        removed_rc = true;
                    }
                }
            }
            let mut competing_running = false;
            if let Ok(procs) = std::fs::read_dir("/proc") {
                for entry in procs.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if !name.bytes().all(|b| b.is_ascii_digit()) {
                        continue;
                    }
                    if let Ok(raw) = std::fs::read(entry.path().join("cmdline")) {
                        let cmd = String::from_utf8_lossy(&raw).replace('\0', " ");
                        if cmd.contains("tachyon-core")
                            && cmd.contains("/etc/tachyon-core/config.json")
                        {
                            competing_running = true;
                            break;
                        }
                    }
                }
            }
            if !removed_rc && !competing_running {
                return;
            }
            for arg in ["stop", "disable"] {
                let mut cmd = Command::new(init_path);
                cmd.arg(arg)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .kill_on_drop(true);
                let _ = tokio::time::timeout(Duration::from_secs(3), cmd.status()).await;
            }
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
            // Also terminate any externally started or orphaned `tachyon-core` processes
            // (e.g., adopted on daemon startup or stale pre-upgrade `(deleted)` binary)
            // so the new binary/config can bind `:1602`, `:53`, and `:9090` cleanly.
            let mut targets = Vec::new();
            let mut seen_pids = std::collections::HashSet::new();
            {
                let live = self.state.live.read().await;
                if let Some(p) = live.core_pid
                    && Self::verify_external_tachyon_core_pid(p, live.core_identity.as_ref())
                    && seen_pids.insert(p)
                {
                    targets.push((p, live.core_identity.clone()));
                }
            }
            for p in sys_info::find_all_running_processes_by_name("tachyon-core") {
                if Self::is_pid_running_non_zombie(p) && seen_pids.insert(p) {
                    targets.push((p, None));
                }
            }
            for (ext_pid, _) in &targets {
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
            }
            if !targets.is_empty() {
                for _ in 0..12 {
                    if targets
                        .iter()
                        .all(|(p, _)| !Self::is_pid_running_non_zombie(*p))
                    {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                let mut sent_kill = false;
                for (ext_pid, target_identity) in &targets {
                    if Self::is_pid_running_non_zombie(*ext_pid)
                        && Self::should_sigkill_verified_pid(*ext_pid, |p| {
                            Self::verify_external_tachyon_core_pid(p, target_identity.as_ref())
                        })
                    {
                        sent_kill = true;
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
                    }
                }
                if sent_kill {
                    for _ in 0..15 {
                        if targets
                            .iter()
                            .all(|(p, _)| !Self::is_pid_running_non_zombie(*p))
                        {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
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

    pub(crate) async fn wait_for_tcp_port_release(addr: &str, timeout: Duration) -> bool {
        use std::net::ToSocketAddrs;

        let raw = addr.trim();
        if raw.is_empty() {
            return true;
        }
        let normalized = if raw.starts_with(':') {
            format!("127.0.0.1{raw}")
        } else {
            raw.to_string()
        };
        let Ok(sock_addrs_iter) = normalized.to_socket_addrs() else {
            return true;
        };
        let sock_addrs: Vec<std::net::SocketAddr> = sock_addrs_iter.collect();
        if sock_addrs.is_empty() {
            return true;
        }
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            match std::net::TcpListener::bind(&sock_addrs[..]) {
                Ok(listener) => {
                    drop(listener);
                    return true;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
                    if tokio::time::Instant::now() >= deadline {
                        return false;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                Err(_) => return true,
            }
        }
    }

    #[inline(never)]
    fn apply_or_reload_inner_boxed(
        &self,
        force_rulesets: bool,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send + '_>> {
        Box::pin(self.apply_or_reload_inner(force_rulesets))
    }

    async fn reload_core_rule_providers(&self) {
        if self
            .clash_request("PUT", "/providers/rules", Some("{}"))
            .await
            .is_ok()
        {
            return;
        }
        let Ok(listing) = self.clash_request("GET", "/providers/rules", None).await else {
            return;
        };
        let Some(providers) = listing.get("providers").and_then(Value::as_object) else {
            return;
        };
        for name in providers.keys() {
            let encoded = name.replace('%', "%25").replace('/', "%2F");
            let path = format!("/providers/rules/{encoded}");
            let _ = self.clash_request("PUT", &path, None).await;
        }
    }

    async fn apply_or_reload_inner(&self, force_rulesets: bool) -> anyhow::Result<()> {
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
        let mut store_snapshot = Box::new(self.state.data.read().await.clone());
        let reload_wan6 = crate::store::probe_wan6_runtime_state();
        boxed_fut(|| self.ensure_server_tls_certs(&store_snapshot)).await;
        let _ =
            boxed_fut(|| crate::updater::sync_missing_remote_plain_lists(self, &store_snapshot))
                .await;
        boxed_fut(|| self.resolve_uncached_sources_via_core(&mut store_snapshot)).await;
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
                reload_wan6.wan6_available,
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
        if store_snapshot.settings.proxy_mode != "ebpf"
            || !store_snapshot.settings.ebpf_auto_fallback_tproxy
        {
            net_stack::set_ebpf_runtime_fallback_active(false);
        }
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
                || net_stack::check_nft_table_active_for_mode(&store_snapshot.settings.proxy_mode)
                    .await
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
                self.maybe_flush_conntrack_after_mode_switch(&store_snapshot.settings.proxy_mode)
                    .await;
                *self.last_net_stack_fingerprint.lock().await = Some(desired_net_fp);
                self.state.live.write().await.nft_table_active =
                    net_stack::check_nft_table_active_for_mode(&store_snapshot.settings.proxy_mode)
                        .await;
            }
        } else {
            self.state.live.write().await.nft_table_active = true;
            #[cfg(feature = "server-inbounds")]
            {
                net_stack::sync_openwrt_firewall_rules(&store_snapshot).await;
                let _ = crate::sub_wan::sync_openwrt_sub_wan_uhttpd(&store_snapshot).await;
            }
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
                if plan_mode == "noop" && !force_rulesets {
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
            boxed_fut(|| self.clash_request("PUT", "/configs?force=true&recheck=1", Some(&body)))
                .await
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
        if force_rulesets {
            boxed_fut(|| self.reload_core_rule_providers()).await;
            let _ = boxed_fut(|| self.flush_core_dns("all")).await;
        }
        if store_snapshot.settings.proxy_mode == "ebpf" {
            let wan6 = crate::store::probe_wan6_runtime_state();
            let _ = self
                .sync_ebpf_policy_live(&store_snapshot, wan6.wan6_available)
                .await;
            boxed_fut(|| self.reconcile_ebpf_runtime_fallback(&store_snapshot)).await;
        }
        Self::invalidate_clash_cred_cache();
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
        boxed_fut(|| self.reapply_device_rate_limits(&store_snapshot)).await;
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

    /// Hot-reload `tachyon-core` even when YAML bytes are unchanged, forcing rule providers
    /// and DNS cache to refresh after ruleset/hosts/AdGuard files change on disk.
    pub async fn apply_or_reload_force_rulesets(&self) -> anyhow::Result<()> {
        self.apply_or_reload_inner_boxed(true).await
    }

    /// Hot-reload `tachyon-core` via `PUT /configs` on Clash API, or restart if not running.
    /// Automatically rolls back to the last working config if validation/startup fails during an observation window.
    pub async fn apply_or_reload(&self) -> anyhow::Result<()> {
        let was_running = { self.state.live.read().await.core_running };
        let res = self.apply_or_reload_inner_boxed(false).await;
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
            Box::pin(self.apply_or_reload_inner(false)).await?;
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
            let mut persisted_sel_map = sel_map.clone();
            let desync_overrides = active_desync_selector_overrides();
            let mut combined_override_ids: HashSet<String> = HashSet::new();
            for (sec_id, sel_tag, target_tag) in desync_overrides {
                sel_map.insert(sel_tag, target_tag.clone());
                sel_map.insert(sec_id.clone(), target_tag);
                combined_override_ids.insert(sec_id);
            }
            #[cfg(feature = "monitoring-full")]
            {
                let state_dir = crate::temp_overrides::temp_overrides_dir_for_state(&self.state);
                for (sec_id, target_tag) in crate::temp_overrides::active_selector_overrides_in(
                    &state_dir,
                    effective_store,
                    crate::store::unix_now_secs(),
                ) {
                    sel_map.insert(format!("sel-{sec_id}"), target_tag.clone());
                    sel_map.insert(sec_id.clone(), target_tag);
                    combined_override_ids.insert(sec_id);
                }
            }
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
            let is_overridden_key = |group: &str| -> bool {
                let sec_key = group.strip_prefix("sel-").unwrap_or(group);
                combined_override_ids.contains(sec_key)
            };
            for (group, tag) in synced_updates {
                if !is_overridden_key(&group) {
                    persisted_sel_map.insert(group, tag);
                }
            }
            for (group, tag) in &validated {
                let encoded = crate::store::url_encode_component(group);
                let payload = json!({ "name": tag }).to_string();
                let _ = self
                    .clash_request("PUT", &format!("/proxies/{encoded}"), Some(&payload))
                    .await;
                if !is_overridden_key(group) {
                    persisted_sel_map.insert(group.clone(), tag.clone());
                }
            }
            if !store_sec_updates.is_empty() {
                let mut d = self.state.data.write().await;
                let mut changed = false;
                for (sec_id, next_tag) in store_sec_updates {
                    if combined_override_ids.contains(&sec_id) {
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
            if pruned_dirty
                && let Ok(raw) = crate::store::to_json_string_pretty_via_compact(&persisted_sel_map)
            {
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
        cancel_diverged_desync_overrides(&resp);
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
                let is_temp_ov = crate::temp_overrides::check_or_cancel_runtime_override_in(
                    &state_dir, &sec_id, &tag, now,
                );
                let is_desync_ov = check_or_cancel_desync_override_for_section(&sec_id, &tag);
                if is_temp_ov || is_desync_ov {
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
            let pre_tags: Vec<(String, String)> = d
                .sections
                .iter()
                .map(|s| (s.id.clone(), s.active_selected_tag.clone()))
                .collect();
            let raw_changed = Self::adopt_runtime_selector_state(&mut d, &resp);
            let mut filtered = Vec::with_capacity(raw_changed.len());
            for (sec_id, tag) in raw_changed {
                if check_or_cancel_desync_override_for_section(&sec_id, &tag) {
                    if let Some((_, prev_tag)) = pre_tags.iter().find(|(id, _)| id == &sec_id)
                        && let Some(sec) = d.sections.iter_mut().find(|s| s.id == sec_id)
                    {
                        sec.active_selected_tag = prev_tag.clone();
                    }
                } else {
                    filtered.push((sec_id, tag));
                }
            }
            filtered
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
                crate::store::DEFAULT_FAKEIP_V6.to_string()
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

    pub(crate) fn build_network_state_payload(uplink_key: &str) -> Value {
        let iface = uplink_key
            .split('|')
            .next()
            .unwrap_or(uplink_key)
            .trim()
            .to_ascii_lowercase();
        let net_type = if [
            "wwan", "lte", "modem", "rmnet", "qmi", "mbim", "usb", "cdc", "ncm", "ecm",
        ]
        .iter()
        .any(|p| iface.starts_with(p))
        {
            "cellular"
        } else if ["wlan", "phy", "sta", "apcli", "ra"]
            .iter()
            .any(|p| iface.starts_with(p))
        {
            "wifi"
        } else {
            "ethernet"
        };
        json!({
            "network_type": net_type,
            "network_id": uplink_key,
        })
    }

    pub(crate) async fn sync_network_state_for_key(&self, uplink_key: &str, reason: &str) -> bool {
        let key = uplink_key.trim();
        if key.is_empty() {
            return false;
        }
        let prev = {
            let guard = self.last_synced_network_id.lock().await;
            if guard.as_deref() == Some(key) {
                return false;
            }
            guard.clone()
        };
        let payload = Self::build_network_state_payload(key).to_string();
        if self
            .clash_request("PUT", "/tachyon/network-state", Some(&payload))
            .await
            .is_err()
        {
            return false;
        }
        {
            let mut guard = self.last_synced_network_id.lock().await;
            *guard = Some(key.to_string());
        }
        if let Some(prev_key) = prev
            && prev_key != key
        {
            self.state.live.write().await.push_event(
                "info",
                "desync",
                &format!(
                    "Смена сетевого аплинка ({prev_key} -> {key}, причина: {reason}); адаптивный desync переведён в режим перепроверки"
                ),
            );
        }
        true
    }

    pub async fn sync_network_state(&self, reason: &str) -> bool {
        let Some(uplink_key) = crate::uplink_route_cache::detect_current_uplink_key() else {
            return false;
        };
        self.sync_network_state_for_key(&uplink_key, reason).await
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
            let _ = self
                .sync_network_state_for_key(&uplink_key, &reason_owned)
                .await;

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
