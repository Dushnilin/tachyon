//! Autonomous Watchdog, real WAN/DNS probing, binary/config integrity verification,
//! L0-L5 self-healing escalation ladder, and zero-flash-wear tmpfs Blackbox capture.

use std::collections::HashMap;
use std::io::Read as _;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::net::UdpSocket;
use tokio::task::JoinSet;

use crate::config_gen;
use crate::core_mgr::CoreManager;
use crate::crypto_gen;
use crate::net_stack;
use crate::snapshots;
use crate::store::{AppState, BlackboxSummary, OutboundHealthEntry, unix_now_secs};

pub const MAX_BLACKBOX_FILES: usize = 5;
const MIN_CORE_BINARY_BYTES: u64 = 64 * 1024;
const CIRCUIT_BREAKER_WINDOW_SECS: i64 = 600;
const CIRCUIT_BREAKER_MAX_RESTARTS: usize = 4;
const BOOTSTRAP_DNS_PROBE_TTL_SECS: i64 = 120;

/// Hysteresis filter preventing transient packet drops from triggering state flips.
#[derive(Debug, Clone)]
pub struct CheckHysteresis {
    pub fail_streak: u32,
    pub ok_streak: u32,
    pub healthy: bool,
    fail_threshold: u32,
    recover_threshold: u32,
}

impl CheckHysteresis {
    pub fn new(fail_threshold: u32, recover_threshold: u32) -> Self {
        Self {
            fail_streak: 0,
            ok_streak: 0,
            healthy: true,
            fail_threshold: fail_threshold.max(1),
            recover_threshold: recover_threshold.max(1),
        }
    }

    /// Record one probe result and return the updated `healthy` state.
    pub fn record(&mut self, ok: bool) -> bool {
        if ok {
            self.fail_streak = 0;
            self.ok_streak = self.ok_streak.saturating_add(1);
            if !self.healthy && self.ok_streak >= self.recover_threshold {
                self.healthy = true;
            }
        } else {
            self.ok_streak = 0;
            self.fail_streak = self.fail_streak.saturating_add(1);
            if self.healthy && self.fail_streak >= self.fail_threshold {
                self.healthy = false;
            }
        }
        self.healthy
    }
}

/// Persistent in-memory Watchdog state (held inside `CoreManager`, never locked across `.await`).
#[derive(Debug)]
pub struct WatchdogState {
    pub wan: CheckHysteresis,
    pub dns: CheckHysteresis,
    pub core: CheckHysteresis,
    pub restart_timestamps: Vec<i64>,
    pub action_cooldowns: HashMap<String, i64>,
    pub last_escalation: String,
    pub last_escalation_ts: i64,
    pub last_dns_flush_ts: i64,
    pub last_blackbox_by_reason: HashMap<String, i64>,
    pub last_failed_lkg_rollback_key: Option<String>,
    pub last_applied_desired_digest: String,
    pub last_applied_prepared_digest: String,
    pub last_applied_core_digest: String,
    pub last_drift_reload_key: Option<(String, String)>,
    pub last_drift_reload_desired_digest: String,
    pub drift_reload_streak: u32,
    pub drift_confirm_ticks: u32,
    pub cached_store_generation: u64,
    pub cached_wan6_available: bool,
    pub cached_desired_digest: String,
    pub last_ebpf_mac_policy_hash: String,
    pub section_fail_policies: HashMap<String, SectionFailPolicyState>,
    pub self_heal: crate::self_heal::SelfHealBudget,
    pub core_unresponsive_streak: u32,
    pub proxy_health_fail_streak: u32,
    #[cfg_attr(not(feature = "monitoring-full"), allow(dead_code))]
    pub last_proxy_health_ts: i64,
    pub last_dns_continuous_ts: i64,
    pub last_bootstrap_probe_ts: i64,
    #[cfg(not(feature = "monitoring-full"))]
    pub last_wan_probe_ts: i64,
    pub cached_dns_bootstrap_broken: bool,
    pub prev_wan_healthy: bool,
    pub last_firewall_reload_ts: i64,
    pub reconnect_timestamps_1h: Vec<i64>,
    pub emergency_bypass_active: bool,
    pub emergency_bypass_since: i64,
    pub emergency_bypass_reason: String,
    pub last_self_heal_tick: i64,
    #[cfg(feature = "monitoring-full")]
    pub monitoring: Box<WatchdogMonitoringState>,
}

/// Per-section runtime state for `fail_policy` (`direct` / `block`) probes and switching.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SectionFailPolicyState {
    pub tripped: bool,
    pub original_target: String,
    pub fallback_target: String,
    pub fail_streak: u32,
    pub recover_streak: u32,
    pub last_probe_ts: i64,
    pub last_switch_ts: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SectionFailPolicyAction {
    None,
    ActivateFallback { target: String },
    RestoreOriginal { target: String },
}

#[cfg(feature = "monitoring-full")]
#[derive(Debug)]
pub struct WatchdogMonitoringState {
    pub service_health: crate::service_health::ServiceHealthEngine,
    pub adaptive_probes: crate::adaptive_probes::AdaptiveProbeScheduler,
    pub cached_sh_store_generation: u64,
    pub cached_sh_snap: Option<Arc<crate::service_health::ServiceHealthStoreSnap>>,
}

#[cfg(feature = "monitoring-full")]
impl Default for WatchdogMonitoringState {
    fn default() -> Self {
        Self {
            service_health: crate::service_health::ServiceHealthEngine::new(),
            adaptive_probes: crate::adaptive_probes::AdaptiveProbeScheduler::new(),
            cached_sh_store_generation: u64::MAX,
            cached_sh_snap: None,
        }
    }
}

impl Default for WatchdogState {
    fn default() -> Self {
        Self {
            wan: CheckHysteresis::new(3, 2),
            dns: CheckHysteresis::new(3, 2),
            core: CheckHysteresis::new(2, 1),
            restart_timestamps: Vec::new(),
            action_cooldowns: HashMap::new(),
            last_escalation: "idle".to_string(),
            last_escalation_ts: 0,
            last_dns_flush_ts: 0,
            last_blackbox_by_reason: HashMap::new(),
            last_failed_lkg_rollback_key: None,
            last_applied_desired_digest: String::new(),
            last_applied_prepared_digest: String::new(),
            last_applied_core_digest: String::new(),
            last_drift_reload_key: None,
            last_drift_reload_desired_digest: String::new(),
            drift_reload_streak: 0,
            drift_confirm_ticks: 0,
            cached_store_generation: u64::MAX,
            cached_wan6_available: false,
            cached_desired_digest: String::new(),
            last_ebpf_mac_policy_hash: String::new(),
            section_fail_policies: HashMap::new(),
            self_heal: crate::self_heal::SelfHealBudget::default(),
            core_unresponsive_streak: 0,
            proxy_health_fail_streak: 0,
            last_proxy_health_ts: 0,
            last_dns_continuous_ts: 0,
            last_bootstrap_probe_ts: 0,
            #[cfg(not(feature = "monitoring-full"))]
            last_wan_probe_ts: 0,
            cached_dns_bootstrap_broken: false,
            prev_wan_healthy: true,
            last_firewall_reload_ts: 0,
            reconnect_timestamps_1h: Vec::new(),
            emergency_bypass_active: false,
            emergency_bypass_since: 0,
            emergency_bypass_reason: String::new(),
            last_self_heal_tick: 0,
            #[cfg(feature = "monitoring-full")]
            monitoring: Box::default(),
        }
    }
}

impl WatchdogState {
    pub fn cached_digest_if_valid(&self, store_gen: u64, wan6_available: bool) -> Option<String> {
        (self.cached_store_generation == store_gen
            && self.cached_wan6_available == wan6_available
            && !self.cached_desired_digest.is_empty())
        .then(|| self.cached_desired_digest.clone())
    }

    pub fn record_applied_config_with_prepared(
        &mut self,
        raw_desired_digest: String,
        prepared_digest: String,
    ) {
        self.last_applied_desired_digest = raw_desired_digest;
        self.last_applied_prepared_digest = prepared_digest;
        self.last_applied_core_digest.clear();
        self.last_drift_reload_key = None;
        self.last_drift_reload_desired_digest.clear();
        self.drift_reload_streak = 0;
        self.drift_confirm_ticks = 0;
    }

    #[cfg(test)]
    pub fn record_applied_config(&mut self, desired_digest: String) {
        self.record_applied_config_with_prepared(desired_digest.clone(), desired_digest);
    }
    pub fn prune_restarts(&mut self, now: i64) {
        self.restart_timestamps
            .retain(|&ts| now.saturating_sub(ts) <= CIRCUIT_BREAKER_WINDOW_SECS);
    }

    pub fn record_restart(&mut self, now: i64) -> bool {
        self.prune_restarts(now);
        self.restart_timestamps.push(now);
        self.restart_timestamps.len() > CIRCUIT_BREAKER_MAX_RESTARTS
    }

    pub fn restarts_in_window(&mut self, now: i64) -> u32 {
        self.prune_restarts(now);
        self.restart_timestamps.len() as u32
    }

    pub fn cooldown_remaining_secs(&self, action: &str, now: i64, cooldown_secs: i64) -> i64 {
        if let Some(&last) = self.action_cooldowns.get(action) {
            let elapsed = now.saturating_sub(last);
            if elapsed < cooldown_secs {
                return cooldown_secs.saturating_sub(elapsed);
            }
        }
        0
    }

    pub fn cooldown_ready(&mut self, action: &str, now: i64, cooldown_secs: i64) -> bool {
        if self.cooldown_remaining_secs(action, now, cooldown_secs) > 0 {
            return false;
        }
        self.action_cooldowns.insert(action.to_string(), now);
        true
    }

    pub fn record_reconnect(&mut self, now: i64) {
        self.reconnect_timestamps_1h
            .retain(|&ts| now.saturating_sub(ts) <= 3600);
        self.reconnect_timestamps_1h.push(now);
    }

    pub fn reconnects_in_1h(&mut self, now: i64) -> u32 {
        self.reconnect_timestamps_1h
            .retain(|&ts| now.saturating_sub(ts) <= 3600);
        self.reconnect_timestamps_1h.len() as u32
    }
}

pub fn default_wan_targets() -> [SocketAddr; 3] {
    [
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(77, 88, 55, 242)), 443),
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)), 53),
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(77, 88, 8, 8)), 53),
    ]
}

fn push_unique_sockaddr(out: &mut Vec<SocketAddr>, addr: SocketAddr) {
    if !out.contains(&addr) {
        out.push(addr);
    }
}

fn is_doh_guarded_probe_ip(ip: IpAddr) -> bool {
    matches!(
        ip,
        IpAddr::V4(v4)
            if matches!(
                v4.octets(),
                [1, 1, 1, 1] | [1, 0, 0, 1] | [8, 8, 8, 8] | [8, 8, 4, 4] | [9, 9, 9, 9]
            )
    )
}

/// Build WAN TCP probe targets from user-configured `wan_failover_probe_hosts`,
/// avoiding port 443/853 on IPs covered by DoH guard rules (#742).
pub fn resolve_wan_probe_targets(
    configured_hosts: &[String],
    doh_blocked: bool,
) -> Vec<SocketAddr> {
    let mut targets = Vec::new();
    for raw in configured_hosts {
        let clean = raw.trim();
        if clean.is_empty() {
            continue;
        }
        if let Ok(sock) = clean.parse::<SocketAddr>() {
            if doh_blocked && is_doh_guarded_probe_ip(sock.ip()) && matches!(sock.port(), 443 | 853)
            {
                let fallback_port = match sock.ip() {
                    IpAddr::V4(v4) if matches!(v4.octets(), [1, 1, 1, 1] | [1, 0, 0, 1]) => 80,
                    _ => 53,
                };
                push_unique_sockaddr(&mut targets, SocketAddr::new(sock.ip(), fallback_port));
            } else {
                push_unique_sockaddr(&mut targets, sock);
            }
            continue;
        }
        if let Ok(ip) = clean.parse::<IpAddr>() {
            match ip {
                IpAddr::V4(v4) if matches!(v4.octets(), [1, 1, 1, 1] | [1, 0, 0, 1]) => {
                    if doh_blocked {
                        push_unique_sockaddr(&mut targets, SocketAddr::new(ip, 80));
                    } else {
                        push_unique_sockaddr(&mut targets, SocketAddr::new(ip, 443));
                        push_unique_sockaddr(&mut targets, SocketAddr::new(ip, 80));
                    }
                }
                IpAddr::V4(v4)
                    if matches!(v4.octets(), [8, 8, 8, 8] | [8, 8, 4, 4] | [9, 9, 9, 9]) =>
                {
                    push_unique_sockaddr(&mut targets, SocketAddr::new(ip, 53));
                    if !doh_blocked {
                        push_unique_sockaddr(&mut targets, SocketAddr::new(ip, 443));
                    }
                }
                IpAddr::V4(v4) if v4.octets() == [77, 88, 8, 8] => {
                    push_unique_sockaddr(&mut targets, SocketAddr::new(ip, 53));
                }
                _ => {
                    push_unique_sockaddr(&mut targets, SocketAddr::new(ip, 443));
                    push_unique_sockaddr(&mut targets, SocketAddr::new(ip, 80));
                }
            }
        }
    }
    if targets.is_empty() {
        targets = vec![
            SocketAddr::new(IpAddr::V4(Ipv4Addr::new(77, 88, 55, 242)), 443),
            SocketAddr::new(
                IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)),
                if doh_blocked { 80 } else { 443 },
            ),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)), 53),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::new(77, 88, 8, 8)), 53),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::new(223, 5, 5, 5)), 53),
        ];
    }
    targets
}

pub(crate) async fn sync_ebpf_mac_policy_if_changed(
    core: &CoreManager,
    core_alive: bool,
    now: i64,
    wan6_available: bool,
) -> bool {
    sync_ebpf_mac_policy_if_changed_with_tables(core, core_alive, now, wan6_available, None).await
}

async fn sync_ebpf_mac_policy_if_changed_with_tables(
    core: &CoreManager,
    core_alive: bool,
    now: i64,
    wan6_available: bool,
    tables: Option<(&str, &str)>,
) -> bool {
    if !core_alive || core.is_shutting_down() {
        return false;
    }
    {
        let store = core.state.data.read().await;
        if store.settings.proxy_mode != "ebpf" || !net_stack::store_has_ebpf_mac_targets(&store) {
            return false;
        }
    }
    {
        let mut wd = core.watchdog.lock().await;
        if !wd.cooldown_ready("ebpf_mac_policy_sync", now, 60) {
            return false;
        }
    }
    let body = {
        let store = core.state.data.read().await;
        if store.settings.proxy_mode != "ebpf" || !net_stack::store_has_ebpf_mac_targets(&store) {
            return false;
        }
        let ipv6_active =
            crate::store::resolve_effective_ipv6_state(&store.settings, wan6_available).is_active();
        let policy = net_stack::build_ebpf_policy_json_with_tables(&store, ipv6_active, tables);
        match serde_json::to_string(&policy) {
            Ok(s) => s,
            Err(_) => return false,
        }
    };
    let hash = crate::crypto_gen::sha256_bytes_hex(body.as_bytes());
    {
        let wd = core.watchdog.lock().await;
        if wd.last_ebpf_mac_policy_hash == hash {
            return false;
        }
    }
    core.push_ebpf_policy_body(&body).await.is_ok()
}

pub(crate) fn count_auto_update_empty_subscriptions(d: &crate::store::RouterStoreData) -> usize {
    d.outbound_sources
        .iter()
        .filter(|s| {
            s.enabled
                && s.source_type == "subscription"
                && s.subscription_update_enabled
                && s.cached_nodes.is_empty()
                && s.proxy_links.is_empty()
        })
        .count()
}

/// Non-blocking concurrent TCP connect check against WAN targets without shell subprocesses.
pub async fn probe_wan_health(targets: &[SocketAddr]) -> (bool, u64) {
    if targets.is_empty() {
        return (false, 0);
    }
    let started = Instant::now();
    let mut set = JoinSet::new();
    for &addr in targets {
        set.spawn(async move {
            let t0 = Instant::now();
            let ok = tokio::time::timeout(
                Duration::from_millis(1200),
                crate::net_stack::connect_tcp_bypass(addr),
            )
            .await
            .is_ok_and(|res| res.is_ok());
            (ok, u64::try_from(t0.elapsed().as_millis()).unwrap_or(1200))
        });
    }
    while let Some(res) = set.join_next().await {
        if let Ok((true, ms)) = res {
            set.abort_all();
            return (true, ms);
        }
    }
    (
        false,
        u64::try_from(started.elapsed().as_millis()).unwrap_or(1200),
    )
}

fn encode_dns_a_query(txid: u16, domain: &str) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(64);
    pkt.extend_from_slice(&txid.to_be_bytes());
    pkt.extend_from_slice(&0x0100u16.to_be_bytes()); // standard query, RD=1
    pkt.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT=1
    pkt.extend_from_slice(&0u16.to_be_bytes()); // ANCOUNT
    pkt.extend_from_slice(&0u16.to_be_bytes()); // NSCOUNT
    pkt.extend_from_slice(&0u16.to_be_bytes()); // ARCOUNT
    for label in domain.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 {
            continue;
        }
        pkt.push(label.len() as u8);
        pkt.extend_from_slice(label.as_bytes());
    }
    pkt.push(0); // root label
    pkt.extend_from_slice(&1u16.to_be_bytes()); // QTYPE = A
    pkt.extend_from_slice(&1u16.to_be_bytes()); // QCLASS = IN
    pkt
}

/// Pure-Rust UDP DNS A-query probe (2000ms timeout), validating txid, QR flag, and rcode != SERVFAIL.
async fn probe_local_dns_health_once(addr: SocketAddr, domain: &str) -> (bool, u64) {
    let bind_addr: SocketAddr = if addr.is_ipv6() {
        SocketAddr::new(IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED), 0)
    } else {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0)
    };
    let t0 = Instant::now();
    let Ok(sock) = UdpSocket::bind(bind_addr).await else {
        return (false, 0);
    };
    if sock.connect(addr).await.is_err() {
        return (
            false,
            u64::try_from(t0.elapsed().as_millis()).unwrap_or(2000),
        );
    }
    let txid: u16 = rand::random();
    let pkt = encode_dns_a_query(txid, domain);
    if sock.send(&pkt).await.is_err() {
        return (
            false,
            u64::try_from(t0.elapsed().as_millis()).unwrap_or(2000),
        );
    }
    let mut buf = [0u8; 512];
    match tokio::time::timeout(Duration::from_millis(2000), sock.recv(&mut buf)).await {
        Ok(Ok(n)) if n >= 12 => {
            let ms = u64::try_from(t0.elapsed().as_millis()).unwrap_or(2000);
            let resp_txid = u16::from_be_bytes([buf[0], buf[1]]);
            let is_response = (buf[2] & 0x80) != 0;
            let rcode = buf[3] & 0x0f;
            // Reject SERVFAIL (2) or REFUSED (5); NOERROR (0) / NXDOMAIN (3) indicate healthy engine response
            let healthy = resp_txid == txid && is_response && rcode != 2 && rcode != 5;
            (healthy, ms)
        }
        _ => (
            false,
            u64::try_from(t0.elapsed().as_millis()).unwrap_or(2000),
        ),
    }
}

/// Probe local DNS health with one quick retry to avoid false restarts on a single dropped UDP packet.
pub async fn probe_local_dns_health(addr: SocketAddr, domain: &str) -> (bool, u64) {
    let (ok, ms) = Box::pin(probe_local_dns_health_once(addr, domain)).await;
    if ok {
        return (true, ms);
    }
    tokio::time::sleep(Duration::from_millis(150)).await;
    Box::pin(probe_local_dns_health_once(addr, domain)).await
}

/// Probe multiple probe domains sequentially, returning healthy on the first passing response.
pub async fn probe_local_dns_health_multi(addr: SocketAddr, domains: &[&str]) -> (bool, u64) {
    let mut last_ms = 0;
    for domain in domains {
        let (ok, ms) = Box::pin(probe_local_dns_health(addr, domain)).await;
        if ok {
            return (true, ms);
        }
        last_ms = ms;
    }
    (false, last_ms)
}

/// Validate `tachyon-core` binary existence, non-trivial size (>64 KiB), and executable header.
pub fn check_core_binary_integrity(path: &Path) -> Result<(), String> {
    check_core_binary_integrity_with_min_size(path, MIN_CORE_BINARY_BYTES)
}

pub fn check_core_binary_integrity_with_min_size(
    path: &Path,
    min_bytes: u64,
) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Err("core binary path is empty".to_string());
    }
    let meta = std::fs::metadata(path).map_err(|e| format!("cannot stat binary: {e}"))?;
    if !meta.is_file() {
        return Err("core binary path is not a regular file".to_string());
    }
    if meta.len() < min_bytes {
        return Err(format!(
            "core binary size ({} B) below minimum {} B (truncated download or wrapper)",
            meta.len(),
            min_bytes
        ));
    }
    let mut file =
        std::fs::File::open(path).map_err(|e| format!("cannot open core binary: {e}"))?;
    let mut hdr = [0u8; 4];
    file.read_exact(&mut hdr)
        .map_err(|e| format!("cannot read binary header: {e}"))?;
    if hdr.starts_with(b"#!") {
        return Err(
            "core binary is a shell script wrapper (#!) instead of native executable".into(),
        );
    }
    #[cfg(target_os = "linux")]
    if &hdr != b"\x7fELF" {
        return Err(format!(
            "unexpected ELF magic [{:02x}, {:02x}, {:02x}, {:02x}]",
            hdr[0], hdr[1], hdr[2], hdr[3]
        ));
    }
    #[cfg(windows)]
    if &hdr[..2] != b"MZ" && &hdr != b"\x7fELF" {
        return Err(format!(
            "unexpected executable header [{:02x}, {:02x}, {:02x}, {:02x}]",
            hdr[0], hdr[1], hdr[2], hdr[3]
        ));
    }
    Ok(())
}

/// Canonical SHA-256 hex digest matching `tachyon-core`'s `/tachyon/config-state` `digest`.
pub fn compute_config_digest(cfg: &Value) -> String {
    struct HashWriter(Sha256);
    impl std::io::Write for HashWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.update(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut writer = HashWriter(Sha256::new());
    if serde_json::to_writer(&mut writer, cfg).is_err() {
        return String::new();
    }
    writer
        .0
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn blackbox_dir() -> PathBuf {
    #[cfg(target_os = "linux")]
    {
        crate::store::runtime_state_dir().join("blackbox")
    }
    #[cfg(not(target_os = "linux"))]
    {
        std::env::temp_dir().join("tachyon-blackbox")
    }
}

fn is_valid_blackbox_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn sanitize_reason_slug(reason: &str) -> String {
    let slug: String = reason
        .chars()
        .take(24)
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = slug.trim_matches('_');
    if trimmed.is_empty() {
        "snapshot".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Store a redacted Blackbox incident bundle in tmpfs, rotating oldest files past `MAX_BLACKBOX_FILES`.
pub fn write_blackbox_file_in(
    dir: &Path,
    reason: &str,
    payload: Value,
) -> anyhow::Result<BlackboxSummary> {
    std::fs::create_dir_all(dir)?;
    let ts = unix_now_secs();
    let suffix = crypto_gen::generate_hex(3);
    let slug = sanitize_reason_slug(reason);
    let id = format!("bb-{ts}-{slug}-{suffix}");
    let redacted = crypto_gen::redact_json_value(&payload);
    let doc = json!({
        "id": id,
        "timestamp": ts,
        "reason": reason,
        "payload": redacted,
    });
    let file_path = dir.join(format!("{id}.json"));
    let serialized = crate::store::to_json_vec_pretty_via_compact(&doc)?;
    std::fs::write(&file_path, &serialized)?;

    // Enforce strict tmpfs capacity rotation (`MAX_BLACKBOX_FILES`).
    if let Ok(entries) = std::fs::read_dir(dir) {
        let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                if p.extension().and_then(|s| s.to_str()) != Some("json") {
                    return None;
                }
                let mtime = e
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                Some((mtime, p))
            })
            .collect();
        if files.len() > MAX_BLACKBOX_FILES {
            files.sort_by_key(|(t, _)| *t);
            let excess = files.len() - MAX_BLACKBOX_FILES;
            for (_, old_path) in files.into_iter().take(excess) {
                let _ = std::fs::remove_file(old_path);
            }
        }
    }

    Ok(BlackboxSummary {
        id,
        timestamp: ts,
        reason: reason.to_string(),
        file_size_bytes: serialized.len() as u64,
    })
}

pub fn list_blackboxes_in(dir: &Path) -> Vec<BlackboxSummary> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        let fallback_id = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        if !is_valid_blackbox_id(&fallback_id) {
            continue;
        }
        if let Ok(raw) = std::fs::read_to_string(&path)
            && let Ok(val) = serde_json::from_str::<Value>(&raw)
        {
            items.push(BlackboxSummary {
                id: val
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or(&fallback_id)
                    .to_string(),
                timestamp: val.get("timestamp").and_then(Value::as_i64).unwrap_or(0),
                reason: val
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
                    .to_string(),
                file_size_bytes: size,
            });
        }
    }
    items.sort_by(|a, b| b.timestamp.cmp(&a.timestamp).then_with(|| b.id.cmp(&a.id)));
    items
}

pub fn list_blackboxes() -> Vec<BlackboxSummary> {
    list_blackboxes_in(&blackbox_dir())
}

pub fn read_blackbox_in(dir: &Path, id: &str) -> anyhow::Result<Value> {
    if !is_valid_blackbox_id(id) {
        anyhow::bail!("Недопустимый идентификатор blackbox");
    }
    let path = dir.join(format!("{id}.json"));
    if !path.is_file() {
        anyhow::bail!("Blackbox '{id}' не найден");
    }
    let raw = std::fs::read_to_string(&path)?;
    Ok(serde_json::from_str::<Value>(&raw)?)
}

pub fn read_blackbox(id: &str) -> anyhow::Result<Value> {
    read_blackbox_in(&blackbox_dir(), id)
}

/// Capture a live core/router Blackbox snapshot into tmpfs (never writes to NAND flash).
pub async fn capture_blackbox(
    state: &Arc<AppState>,
    core: &CoreManager,
    reason: &str,
) -> anyhow::Result<BlackboxSummary> {
    let manual = reason.eq_ignore_ascii_case("manual");
    let now = unix_now_secs();
    {
        let mut wd = core.watchdog.lock().await;
        if !manual
            && let Some(&last_ts) = wd.last_blackbox_by_reason.get(reason)
            && now.saturating_sub(last_ts) < 60
        {
            anyhow::bail!("Blackbox rate-limited for reason '{reason}'");
        }
        wd.last_blackbox_by_reason.insert(reason.to_string(), now);
    }

    let core_up = state.live.read().await.core_running;
    if core_up {
        // Request a temporary 20s debug burst so logs capture immediate context without flash wear
        let _ = core.set_core_log_level("debug", Some(20)).await;
    }

    let (health, anomalies, flight_failures, recent_logs, config_state) = if core_up {
        tokio::join!(
            Box::pin(core.get_core_health()),
            Box::pin(core.get_core_anomalies()),
            Box::pin(core.get_core_flight_filtered(true, None, 30)),
            Box::pin(core.get_core_recent_logs("warn", 60)),
            Box::pin(core.get_core_config_state()),
        )
    } else {
        (
            Err(anyhow::anyhow!("core stopped")),
            Err(anyhow::anyhow!("core stopped")),
            Err(anyhow::anyhow!("core stopped")),
            Err(anyhow::anyhow!("core stopped")),
            Err(anyhow::anyhow!("core stopped")),
        )
    };

    let live_json = {
        let live = state.live.read().await;
        crate::store::to_json_value_via_compact(&*live).unwrap_or_else(|_| json!({}))
    };
    let payload = json!({
        "live": live_json,
        "core_health": health.ok(),
        "anomalies": anomalies.ok(),
        "flight_failures": flight_failures.ok(),
        "recent_logs": recent_logs.ok(),
        "config_state": config_state.ok(),
    });

    let dir = blackbox_dir();
    let summary = write_blackbox_file_in(&dir, reason, payload)?;
    let updated_list = list_blackboxes_in(&dir);
    {
        let mut live = state.live.write().await;
        live.blackboxes = updated_list;
        live.push_event(
            if manual { "info" } else { "warn" },
            "blackbox",
            &format!("Captured tmpfs blackbox {} (reason: {reason})", summary.id),
        );
    }
    Ok(summary)
}

async fn rollback_lkg_and_apply(core: &CoreManager, reason: &str) -> anyhow::Result<bool> {
    core.auto_rollback_to_working_config(reason, None).await
}

#[inline(never)]
fn boxed_core_start(
    core: &CoreManager,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send + '_>> {
    Box::pin(core.start())
}

#[inline(never)]
fn boxed_core_reload(
    core: &CoreManager,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send + '_>> {
    Box::pin(core.apply_or_reload())
}

#[inline(never)]
fn boxed_capture_blackbox<'a>(
    core: &'a CoreManager,
    reason: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<BlackboxSummary>> + Send + 'a>>
{
    Box::pin(capture_blackbox(&core.state, core, reason))
}

#[inline(never)]
fn boxed_rollback_lkg<'a>(
    core: &'a CoreManager,
    reason: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<bool>> + Send + 'a>> {
    Box::pin(rollback_lkg_and_apply(core, reason))
}

#[inline(never)]
pub fn run_watchdog_tick_boxed<'a>(
    core: &'a Arc<CoreManager>,
    core_alive: bool,
    tick_count: u64,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
    Box::pin(run_watchdog_tick(core, core_alive, tick_count))
}

#[inline(never)]
pub(crate) fn compute_desired_digest_with_wan6(
    store: &crate::store::RouterStoreData,
    wan6_available: bool,
) -> String {
    config_gen::compile_core_config_with_wan6(store, wan6_available)
        .map(|mut v| {
            CoreManager::sanitize_candidate_local_rulesets(&mut v);
            compute_config_digest(&v)
        })
        .unwrap_or_default()
}

#[inline(never)]
pub(crate) fn compute_desired_digest(store: &crate::store::RouterStoreData) -> String {
    compute_desired_digest_with_wan6(store, crate::store::detect_wan6_runtime_available())
}

#[inline(never)]
pub(crate) fn compute_yaml_desired_digest_with_wan6(
    store: &crate::store::RouterStoreData,
    wan6_available: bool,
) -> String {
    config_gen::compile_core_config_with_wan6(store, wan6_available)
        .map(|mut v| {
            CoreManager::sanitize_candidate_local_rulesets(&mut v);
            let v1 = crate::yaml_codec::migrate_legacy_json_to_tachyon_v1(&v);
            compute_config_digest(&v1)
        })
        .unwrap_or_default()
}

#[inline(never)]
async fn compute_cold_yaml_calibration(
    core: &CoreManager,
    need_disk_digest: bool,
    has_disk_digest: bool,
    is_yaml_cfg: bool,
    wan6_available: bool,
) -> Option<String> {
    if need_disk_digest && has_disk_digest && is_yaml_cfg {
        let cold = core
            .watchdog
            .lock()
            .await
            .last_applied_desired_digest
            .is_empty();
        if cold {
            let store_guard = core.state.data.read().await;
            return Some(compute_yaml_desired_digest_with_wan6(
                &store_guard,
                wan6_available,
            ));
        }
    }
    None
}

pub(crate) fn calibrate_cold_yaml_watchdog_if_needed(
    wd: &mut WatchdogState,
    is_yaml: bool,
    desired_digest: &str,
    disk_digest: Option<&str>,
    yaml_desired_fn: impl FnOnce() -> String,
) {
    if is_yaml
        && wd.last_applied_desired_digest.is_empty()
        && !desired_digest.is_empty()
        && let Some(disk) = disk_digest
    {
        let yaml_desired = yaml_desired_fn();
        if !yaml_desired.is_empty() && disk == yaml_desired {
            wd.record_applied_config_with_prepared(desired_digest.to_string(), yaml_desired);
        }
    }
}

fn read_disk_config_digest(path: &str) -> Option<String> {
    let raw = std::fs::read_to_string(path).ok()?;
    let val = crate::yaml_codec::parse_json_or_yaml(&raw)?;
    let dp = crate::yaml_codec::strip_control_plane_sections(&val);
    Some(compute_config_digest(&dp))
}

pub(crate) fn detect_config_drift(
    wd: &mut WatchdogState,
    core_alive: bool,
    config_ready: bool,
    desired_digest: &str,
    applied_digest: &str,
    disk_config_digest: Option<&str>,
) -> bool {
    if !core_alive || !config_ready || desired_digest.is_empty() || applied_digest.is_empty() {
        wd.drift_confirm_ticks = 0;
        return false;
    }
    if desired_digest == applied_digest {
        wd.last_applied_desired_digest = desired_digest.to_string();
        wd.last_applied_prepared_digest = disk_config_digest.unwrap_or(desired_digest).to_string();
        wd.last_applied_core_digest = applied_digest.to_string();
        wd.last_drift_reload_key = None;
        wd.last_drift_reload_desired_digest.clear();
        wd.drift_reload_streak = 0;
        wd.drift_confirm_ticks = 0;
        return false;
    }
    let expected_disk_digest = if !wd.last_applied_desired_digest.is_empty()
        && wd.last_applied_desired_digest == desired_digest
        && !wd.last_applied_prepared_digest.is_empty()
    {
        wd.last_applied_prepared_digest.as_str()
    } else {
        desired_digest
    };
    if let Some(disk_digest) = disk_config_digest
        && disk_digest != expected_disk_digest
    {
        wd.drift_confirm_ticks = wd.drift_confirm_ticks.saturating_add(1);
        return true;
    }
    if !wd.last_applied_desired_digest.is_empty() {
        if wd.last_applied_desired_digest == desired_digest {
            if wd.last_applied_core_digest.is_empty() {
                wd.last_applied_core_digest = applied_digest.to_string();
                wd.last_drift_reload_desired_digest.clear();
                wd.drift_reload_streak = 0;
                wd.drift_confirm_ticks = 0;
                return false;
            }
            if wd.last_applied_core_digest == applied_digest {
                wd.last_drift_reload_desired_digest.clear();
                wd.drift_reload_streak = 0;
                wd.drift_confirm_ticks = 0;
                return false;
            }
            if disk_config_digest == Some(expected_disk_digest) {
                wd.last_applied_core_digest = applied_digest.to_string();
                wd.last_drift_reload_key = None;
                wd.last_drift_reload_desired_digest.clear();
                wd.drift_reload_streak = 0;
                wd.drift_confirm_ticks = 0;
                return false;
            }
            wd.drift_confirm_ticks = wd.drift_confirm_ticks.saturating_add(1);
            return true;
        }
        wd.drift_confirm_ticks = wd.drift_confirm_ticks.saturating_add(1);
        return true;
    }
    if disk_config_digest == Some(expected_disk_digest) {
        wd.last_applied_desired_digest = desired_digest.to_string();
        wd.last_applied_prepared_digest = expected_disk_digest.to_string();
        wd.last_applied_core_digest = applied_digest.to_string();
        wd.last_drift_reload_key = None;
        wd.last_drift_reload_desired_digest.clear();
        wd.drift_reload_streak = 0;
        wd.drift_confirm_ticks = 0;
        return false;
    }
    wd.drift_confirm_ticks = wd.drift_confirm_ticks.saturating_add(1);
    true
}

fn lkg_rollback_state_key(desired_digest: &str, lkg_path: &Path) -> String {
    let lkg_meta = match std::fs::metadata(lkg_path) {
        Ok(m) => {
            let mtime = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            format!("{}:{}", m.len(), mtime)
        }
        Err(_) => "missing".to_string(),
    };
    format!("{desired_digest}|{lkg_meta}")
}

async fn current_lkg_rollback_key(core: &CoreManager, cached_digest: &str) -> String {
    let digest = if !cached_digest.is_empty() {
        cached_digest.to_string()
    } else {
        let store_guard = core.state.data.read().await;
        compute_desired_digest(&store_guard)
    };
    lkg_rollback_state_key(&digest, &core.state.lkg_path)
}

async fn attempt_l4_lkg_rollback_with<'a, CF, RF, CFut, RFut>(
    core: &'a CoreManager,
    now: i64,
    cached_digest: &str,
    mut capture_blackbox_fn: CF,
    mut rollback_fn: RF,
) -> (Option<&'static str>, Option<String>)
where
    CF: FnMut(&'a CoreManager) -> CFut,
    CFut: std::future::Future<Output = anyhow::Result<BlackboxSummary>>,
    RF: FnMut(&'a CoreManager) -> RFut,
    RFut: std::future::Future<Output = anyhow::Result<bool>>,
{
    let rollback_key = current_lkg_rollback_key(core, cached_digest).await;
    {
        let mut wd = core.watchdog.lock().await;
        if wd.last_failed_lkg_rollback_key.as_deref() == Some(rollback_key.as_str()) {
            return (None, Some("lkg_rollback_failed".to_string()));
        }
        if !wd.cooldown_ready("l4_lkg_rollback", now, 60) {
            return (None, None);
        }
    }

    let _ = capture_blackbox_fn(core).await;
    match rollback_fn(core).await {
        Ok(true) => {
            core.watchdog.lock().await.last_failed_lkg_rollback_key = None;
            (Some("L4_lkg_rollback"), Some("rolled_back_lkg".to_string()))
        }
        Ok(false) => {
            let post_key = current_lkg_rollback_key(core, "").await;
            core.watchdog.lock().await.last_failed_lkg_rollback_key = Some(post_key);
            core.state.live.write().await.push_event(
                "warn",
                "watchdog",
                "LKG rollback failed; suppressing repeats until config/LKG changes or core recovers: rollback declined",
            );
            (None, Some("lkg_rollback_failed".to_string()))
        }
        Err(err) => {
            let post_key = current_lkg_rollback_key(core, "").await;
            core.watchdog.lock().await.last_failed_lkg_rollback_key = Some(post_key);
            core.state.live.write().await.push_event(
                "warn",
                "watchdog",
                &format!(
                    "LKG rollback failed; suppressing repeats until config/LKG changes or core recovers: {err}"
                ),
            );
            (None, Some("lkg_rollback_failed".to_string()))
        }
    }
}

fn l5_binary_rollback_outcome(
    start_res: &anyhow::Result<()>,
) -> (Option<&'static str>, Option<&'static str>) {
    if start_res.is_ok() {
        (
            Some("L5_binary_rollback"),
            Some("recovered_binary_rollback"),
        )
    } else {
        (None, None)
    }
}

fn l4_dns_rollback_action(res: &anyhow::Result<bool>) -> Option<&'static str> {
    if matches!(res, Ok(true)) {
        Some("L4_dns_lkg_rollback")
    } else {
        None
    }
}

pub(crate) fn watchdog_dns_probe_target_for(
    platform: crate::platform::PlatformKind,
    settings: &crate::store::GlobalSettings,
) -> SocketAddr {
    if platform.is_entware() {
        let port = if settings
            .entware_dns_mode
            .trim()
            .eq_ignore_ascii_case("override")
        {
            53
        } else if settings.entware_dns_port > 0 {
            settings.entware_dns_port
        } else {
            1053
        };
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
    } else {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 42)), 53)
    }
}

/// Evaluate live probes + `/tachyon/health` + `/tachyon/anomalies` + Flight Recorder failures
/// and execute deterministic L0-L5 self-healing actions under hysteresis & circuit-breaker protection.
pub async fn run_watchdog_tick(core: &Arc<CoreManager>, core_alive: bool, _tick_count: u64) {
    if core.is_shutting_down() {
        return;
    }
    let now = unix_now_secs();
    let store_gen = core.state.store_generation();
    let wan6_available = crate::store::detect_wan6_runtime_available();

    #[cfg(not(feature = "monitoring-full"))]
    let mut pre =
        run_watchdog_prep_light_boxed(core, core_alive, now, store_gen, wan6_available).await;
    #[cfg(feature = "monitoring-full")]
    let mut pre =
        run_watchdog_prep_full_boxed(core, core_alive, now, store_gen, wan6_available).await;

    if core_alive && !core.is_shutting_down() && !pre.manual_stop {
        let _ = Box::pin(sync_ebpf_mac_policy_if_changed(
            core,
            core_alive,
            now,
            wan6_available,
        ))
        .await;
    }

    if core.is_shutting_down() || !pre.enable_watchdog || pre.manual_stop {
        return;
    }

    let self_heal_mode = {
        let d = core.state.data.read().await;
        crate::self_heal::SelfHealMode::parse(&d.settings.self_heal_mode)
    };
    let escalated = if should_run_non_overlapping_watchdog_recovery(self_heal_mode) {
        run_watchdog_escalations_boxed(core, core_alive, now, &mut pre, self_heal_mode).await
    } else {
        if !pre.wan_healthy {
            let should_log = core
                .watchdog
                .lock()
                .await
                .cooldown_ready("wan_down_log", now, 60);
            if should_log {
                core.state.live.write().await.push_event(
                    "warn",
                    "watchdog",
                    "WAN unreachable: suppressing core/DNS restart escalations",
                );
            }
        }
        #[cfg(feature = "monitoring-full")]
        {
            let _ = Box::pin(crate::temp_overrides::process_watchdog_sweep(core, now)).await;
        }
        false
    };
    if !escalated {
        run_self_heal_tick_boxed(core, core_alive, now, &pre).await;
    }

    #[cfg(feature = "monitoring-full")]
    if core_alive && pre.wan_healthy && !escalated {
        finalize_monitoring_full_boxed(core, now, pre.dns_healthy, &pre).await;
    }
    #[cfg(not(feature = "monitoring-full"))]
    let _ = escalated;
}

/// Whether `run_watchdog_escalations_boxed` may run non-overlapping recovery actions
/// (crashed-core start, LKG/binary rollback, notrack purge, config drift reload,
/// memory trim, iptables reconcile) in the current `SelfHealMode`.
pub(crate) fn should_run_non_overlapping_watchdog_recovery(
    mode: crate::self_heal::SelfHealMode,
) -> bool {
    !matches!(mode, crate::self_heal::SelfHealMode::Observe)
}

/// Whether legacy `wd.action_cooldowns` DNS flush/core-restart escalations may run.
/// Skipped whenever `self_heal` is active (`SafeAuto`/`FullAuto`) or in `Observe` so
/// watchdog and `self_heal` never fire conflicting restarts/flushes in the same tick.
pub(crate) fn should_run_legacy_watchdog_escalations(
    self_heal_active: bool,
    mode: crate::self_heal::SelfHealMode,
) -> bool {
    !self_heal_active && mode != crate::self_heal::SelfHealMode::Observe
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WatchdogDnsAction {
    Flush,
    L3Restart,
    L4Rollback,
    Wait,
}

#[allow(clippy::too_many_arguments)]
fn plan_watchdog_dns_action(
    self_heal_active: bool,
    mode: crate::self_heal::SelfHealMode,
    now: i64,
    last_flush: i64,
    dns_fail_streak: u32,
    lkg_observing: bool,
    reload_in_progress: bool,
    has_lkg: bool,
) -> WatchdogDnsAction {
    if mode == crate::self_heal::SelfHealMode::Observe || dns_fail_streak == 0 {
        return WatchdogDnsAction::Wait;
    }
    if should_run_legacy_watchdog_escalations(self_heal_active, mode) {
        return match plan_dns_escalation(
            now,
            last_flush,
            dns_fail_streak,
            lkg_observing,
            reload_in_progress,
            has_lkg,
        ) {
            DnsEscalationStep::Flush => WatchdogDnsAction::Flush,
            DnsEscalationStep::L3Restart => WatchdogDnsAction::L3Restart,
            DnsEscalationStep::L4Rollback => WatchdogDnsAction::L4Rollback,
            DnsEscalationStep::Wait => WatchdogDnsAction::Wait,
        };
    }
    let since_flush = now.saturating_sub(last_flush);
    if lkg_observing && !reload_in_progress && has_lkg && dns_fail_streak >= 6 && since_flush >= 45
    {
        WatchdogDnsAction::L4Rollback
    } else {
        WatchdogDnsAction::Wait
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BootstrapProbeOutcome {
    pub reachable: bool,
    pub fakeip_loop: bool,
}

pub(crate) fn classify_bootstrap_probe_results(
    bootstrap_servers: &[String],
    entries: &[BootstrapProbeOutcome],
) -> bool {
    let has_non_empty = bootstrap_servers.iter().any(|s| !s.trim().is_empty());
    if !has_non_empty || entries.is_empty() {
        return false;
    }
    entries.iter().all(|e| !e.reachable || e.fakeip_loop)
}

#[cfg(not(feature = "monitoring-full"))]
fn parse_bootstrap_probe_addr_light(raw: &str) -> Option<(SocketAddr, bool)> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(ip) = s.parse::<IpAddr>() {
        return Some((SocketAddr::new(ip, 53), false));
    }
    if let Ok(addr) = s.parse::<SocketAddr>() {
        return Some((addr, false));
    }
    let (rest, default_port, use_tcp) = if let Some(r) = s.strip_prefix("https://") {
        (r, 443u16, true)
    } else if let Some(r) = s.strip_prefix("tls://") {
        (r, 853u16, true)
    } else if let Some(r) = s.strip_prefix("tcp://") {
        (r, 53u16, true)
    } else {
        let r = s.strip_prefix("udp://")?;
        (r, 53u16, false)
    };
    let host_port = rest.split('/').next().unwrap_or(rest).trim();
    if let Ok(addr) = host_port.parse::<SocketAddr>() {
        return Some((addr, use_tcp));
    }
    let host = host_port
        .strip_prefix('[')
        .and_then(|v| v.strip_suffix(']'))
        .unwrap_or(host_port);
    host.parse::<IpAddr>()
        .ok()
        .map(|ip| (SocketAddr::new(ip, default_port), use_tcp))
}

#[cfg(not(feature = "monitoring-full"))]
async fn probe_bootstrap_servers_light(servers: &[String]) -> Vec<BootstrapProbeOutcome> {
    let mut outcomes = Vec::new();
    for raw in servers.iter().filter(|s| !s.trim().is_empty()).take(3) {
        let Some((addr, use_tcp)) = parse_bootstrap_probe_addr_light(raw) else {
            // Hostname-based bootstrap URLs cannot be proven broken in light without full DoH/DoT probing.
            outcomes.push(BootstrapProbeOutcome {
                reachable: true,
                fakeip_loop: false,
            });
            continue;
        };
        let reachable = if use_tcp {
            tokio::time::timeout(
                Duration::from_millis(1200),
                crate::net_stack::connect_tcp_bypass(addr),
            )
            .await
            .is_ok_and(|res| res.is_ok())
        } else {
            probe_local_dns_health(addr, "connectivitycheck.gstatic.com")
                .await
                .0
        };
        outcomes.push(BootstrapProbeOutcome {
            reachable,
            fakeip_loop: false,
        });
    }
    outcomes
}

pub(crate) fn should_refresh_bootstrap_probe(
    wan_healthy: bool,
    dns_healthy: bool,
    dns_upstream_errors: u64,
    last_probe_ts: i64,
    now: i64,
) -> bool {
    if !wan_healthy || (dns_healthy && dns_upstream_errors < 3) {
        return false;
    }
    last_probe_ts == 0 || now.saturating_sub(last_probe_ts) >= BOOTSTRAP_DNS_PROBE_TTL_SECS
}

#[allow(clippy::too_many_arguments)]
async fn cached_bootstrap_dns_broken_with<F, Fut>(
    core: &CoreManager,
    now: i64,
    wan_healthy: bool,
    dns_healthy: bool,
    dns_upstream_errors: u64,
    bootstrap_servers: &[String],
    fakeip_cidr: &str,
    probe_fn: F,
) -> bool
where
    F: FnOnce(Vec<String>, String) -> Fut,
    Fut: std::future::Future<Output = Vec<BootstrapProbeOutcome>>,
{
    if !wan_healthy {
        return false;
    }
    if dns_healthy && dns_upstream_errors < 3 {
        let mut wd = core.watchdog.lock().await;
        wd.cached_dns_bootstrap_broken = false;
        return false;
    }
    if bootstrap_servers.iter().all(|s| s.trim().is_empty()) {
        let mut wd = core.watchdog.lock().await;
        wd.cached_dns_bootstrap_broken = false;
        return false;
    }
    let cached = {
        let mut wd = core.watchdog.lock().await;
        if should_refresh_bootstrap_probe(
            wan_healthy,
            dns_healthy,
            dns_upstream_errors,
            wd.last_bootstrap_probe_ts,
            now,
        ) {
            wd.last_bootstrap_probe_ts = now;
            None
        } else {
            Some(wd.cached_dns_bootstrap_broken)
        }
    };
    if let Some(hit) = cached {
        return hit;
    }
    let entries = probe_fn(bootstrap_servers.to_vec(), fakeip_cidr.to_string()).await;
    let broken = classify_bootstrap_probe_results(bootstrap_servers, &entries);
    core.watchdog.lock().await.cached_dns_bootstrap_broken = broken;
    broken
}

fn format_self_heal_outcome(
    res: &anyhow::Result<crate::diagnostics::VerifiedFixResult>,
) -> (bool, &'static str, String) {
    match res {
        Ok(r) if r.ok && r.status == "resolved" => (true, "RESOLVED", String::new()),
        Ok(r) if r.status == "unresolved" => (false, "UNRESOLVED", format!(" — {}", r.message)),
        Ok(r) if r.status == "rolled_back" => (false, "ROLLED_BACK", format!(" — {}", r.message)),
        Ok(r) => (false, "FAIL", format!(" — {}", r.message)),
        Err(e) => (false, "ERROR", format!(" — {e}")),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DnsEscalationStep {
    Flush,
    L3Restart,
    L4Rollback,
    Wait,
}

fn plan_dns_escalation(
    now: i64,
    last_flush: i64,
    dns_fail_streak: u32,
    lkg_observing: bool,
    reload_in_progress: bool,
    has_lkg: bool,
) -> DnsEscalationStep {
    if dns_fail_streak == 0 {
        return DnsEscalationStep::Wait;
    }
    let since_flush = now.saturating_sub(last_flush);
    if since_flush > 90 {
        DnsEscalationStep::Flush
    } else if lkg_observing
        && !reload_in_progress
        && has_lkg
        && since_flush >= 45
        && dns_fail_streak >= 6
    {
        DnsEscalationStep::L4Rollback
    } else if since_flush >= 30 && dns_fail_streak >= 5 {
        DnsEscalationStep::L3Restart
    } else {
        DnsEscalationStep::Wait
    }
}

struct WatchdogPreL0 {
    desired_digest_snapshot: String,
    applied_digest: String,
    core_health_reachable: bool,
    enable_watchdog: bool,
    core_binary_ok: bool,
    bin_path_str: String,
    memory_limit_mb: u32,
    reload_in_progress: bool,
    config_drift: bool,
    pressure_level: String,
    fakeip_v4_used: u64,
    dns_cache_entries: u64,
    manual_stop: bool,
    wan_healthy: bool,
    dns_healthy: bool,
    core_hyst_healthy: bool,
    dns_target: SocketAddr,
    dns_fail_streak: u32,
    dns_probe_ms: u64,
    wd_state_label: String,
    lkg_observing: bool,
    safe_minimal_active: bool,
    #[cfg(feature = "monitoring-full")]
    firewall_ok: bool,
    #[cfg(feature = "monitoring-full")]
    recommendations: Vec<crate::service_health::AssistRecommendation>,
    #[cfg(feature = "monitoring-full")]
    ap_probe_targets: Vec<crate::adaptive_probes::ProbeTarget>,
}

#[cfg(not(feature = "monitoring-full"))]
#[inline(never)]
fn run_watchdog_prep_light_boxed<'a>(
    core: &'a CoreManager,
    core_alive: bool,
    now: i64,
    store_gen: u64,
    wan6_available: bool,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Box<WatchdogPreL0>> + Send + 'a>> {
    Box::pin(async move {
        let cached_digest_opt = {
            let wd = core.watchdog.lock().await;
            wd.cached_digest_if_valid(store_gen, wan6_available)
        };
        let (
            desired_digest,
            enable_watchdog,
            core_config_path,
            dns_target,
            memory_limit_mb,
            did_recompute,
            wan_probe_hosts,
            wan_failover_enabled,
            doh_blocked,
        ) = {
            let store_guard = core.state.data.read().await;
            let enable = store_guard.settings.enable_watchdog;
            let (digest, did_recompute) = if core_alive && enable {
                if let Some(hit) = cached_digest_opt {
                    (hit, false)
                } else {
                    (
                        compute_desired_digest_with_wan6(&store_guard, wan6_available),
                        true,
                    )
                }
            } else {
                (String::new(), false)
            };
            let target = watchdog_dns_probe_target_for(
                crate::platform::detect_platform(),
                &store_guard.settings,
            );
            let doh_blocked = store_guard.settings.block_doh
                || crate::store::effective_dns_intercept_all(&store_guard);
            (
                digest,
                enable,
                CoreManager::effective_core_config_path_for(&core.state, &store_guard.settings)
                    .to_string_lossy()
                    .into_owned(),
                target,
                store_guard.settings.memory_limit_mb,
                did_recompute,
                store_guard.settings.wan_failover_probe_hosts.clone(),
                store_guard.settings.wan_failover_enabled,
                doh_blocked,
            )
        };
        if did_recompute && !desired_digest.is_empty() {
            let mut wd = core.watchdog.lock().await;
            wd.cached_store_generation = store_gen;
            wd.cached_wan6_available = wan6_available;
            wd.cached_desired_digest = desired_digest.clone();
        }
        let desired_digest_snapshot = desired_digest.clone();

        let bin_path_str = Box::pin(core.resolve_bin_path()).await;
        let binary_check = check_core_binary_integrity(Path::new(&bin_path_str));
        let (core_binary_ok, core_binary_error) = match &binary_check {
            Ok(()) => (true, String::new()),
            Err(e) => (false, e.clone()),
        };

        let wan_targets = resolve_wan_probe_targets(&wan_probe_hosts, doh_blocked);
        let (prev_wan_healthy, prev_wan_ms) = {
            let live = core.state.live.read().await;
            (live.wan_healthy, live.wan_probe_ms)
        };
        let skip_wan_probe = {
            let wd = core.watchdog.lock().await;
            !wan_failover_enabled
                && prev_wan_healthy
                && wd.last_wan_probe_ts > 0
                && now.saturating_sub(wd.last_wan_probe_ts) < 30
        };
        let ((wan_ok, wan_ms), (dns_probe_ok, dns_ms)) = tokio::join!(
            Box::pin(async {
                if skip_wan_probe {
                    (true, prev_wan_ms)
                } else {
                    let res = Box::pin(probe_wan_health(&wan_targets)).await;
                    let mut wd = core.watchdog.lock().await;
                    wd.last_wan_probe_ts = now;
                    res
                }
            }),
            Box::pin(probe_local_dns_health_multi(
                dns_target,
                &["connectivitycheck.gstatic.com", "ya.ru"]
            ))
        );

        let (health_res, anomalies_res, flight_res) = if core_alive {
            tokio::join!(
                Box::pin(core.get_core_health()),
                Box::pin(core.get_core_anomalies()),
                Box::pin(core.get_core_flight_filtered(true, None, 20)),
            )
        } else {
            (
                Err(anyhow::anyhow!("core stopped")),
                Err(anyhow::anyhow!("core stopped")),
                Err(anyhow::anyhow!("core stopped")),
            )
        };

        let health_val = health_res.ok();
        let applied_digest = health_val
            .as_ref()
            .and_then(|h| h.pointer("/config_state/digest"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let config_ready = health_val
            .as_ref()
            .and_then(|h| h.pointer("/config_state/ready"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let reload_in_progress = match core.reload_lock.try_lock() {
            Ok(guard) => {
                drop(guard);
                false
            }
            Err(_) => true,
        };
        let need_disk_digest = core_alive
            && config_ready
            && !reload_in_progress
            && !desired_digest.is_empty()
            && !applied_digest.is_empty()
            && desired_digest != applied_digest;
        let disk_digest = if need_disk_digest {
            read_disk_config_digest(&core_config_path)
        } else {
            None
        };
        let is_yaml_cfg = crate::store::is_yaml_store_path(Path::new(&core_config_path));
        let cold_yaml_calibration = Box::pin(compute_cold_yaml_calibration(
            core,
            need_disk_digest,
            disk_digest.is_some(),
            is_yaml_cfg,
            wan6_available,
        ))
        .await;
        let config_drift = if reload_in_progress {
            false
        } else {
            let mut wd = core.watchdog.lock().await;
            if let Some(yaml_desired) = cold_yaml_calibration {
                calibrate_cold_yaml_watchdog_if_needed(
                    &mut wd,
                    is_yaml_cfg,
                    &desired_digest,
                    disk_digest.as_deref(),
                    || yaml_desired,
                );
            }
            detect_config_drift(
                &mut wd,
                core_alive,
                config_ready,
                &desired_digest,
                &applied_digest,
                disk_digest.as_deref(),
            )
        };

        let has_health_snapshot = health_val.is_some();
        let parsed = extract_core_health_scalars(health_val.as_ref(), core_alive);
        let anomalies_count = anomalies_res
            .as_ref()
            .ok()
            .and_then(|a| a.get("count").and_then(Value::as_u64))
            .unwrap_or(0) as usize;
        let recent_flight_failures = flight_res
            .as_ref()
            .ok()
            .and_then(|f| f.get("count").and_then(Value::as_u64))
            .unwrap_or(0) as usize;

        let manual_stop = core.is_manually_stopped();
        let (
            wan_healthy,
            dns_healthy,
            core_hyst_healthy,
            wan_streak,
            dns_streak,
            core_streak,
            restarts_10m,
        ) = {
            let mut wd = core.watchdog.lock().await;
            if core_alive {
                wd.last_failed_lkg_rollback_key = None;
            }
            let w = wd.wan.record(wan_ok);
            let d = wd.dns.record((core_alive && dns_probe_ok) || manual_stop);
            let c = wd.core.record(core_alive || manual_stop);
            let r10 = wd.restarts_in_window(now);
            (
                w,
                d,
                c,
                wd.wan.fail_streak,
                wd.dns.fail_streak,
                wd.core.fail_streak,
                r10,
            )
        };

        let blackboxes = list_blackboxes();
        let wd_state_label = build_wd_state_label(
            manual_stop,
            wan_healthy,
            core_hyst_healthy,
            dns_healthy,
            config_drift,
        );

        let (lkg_observing, safe_minimal_active) = {
            let mut live = core.state.live.write().await;
            write_common_live_fields(
                &mut live,
                wan_healthy,
                dns_healthy,
                wan_ms,
                dns_ms,
                wan_streak,
                dns_streak,
                core_streak,
                &parsed,
                desired_digest,
                applied_digest.clone(),
                config_drift,
                core_binary_ok,
                core_binary_error,
                restarts_10m,
                anomalies_count,
                recent_flight_failures,
                blackboxes,
                wd_state_label.clone(),
                core_alive,
                has_health_snapshot,
                now,
            );
            (live.lkg_observing, live.safe_minimal_active)
        };

        Box::pin(maybe_tick_wan_failover(
            core,
            core_alive && !manual_stop,
            now,
        ))
        .await;
        Box::pin(maybe_tick_routing_profiles(core, now)).await;
        Box::pin(maybe_tick_section_fail_policy(
            core,
            core_alive && !manual_stop,
            now,
        ))
        .await;
        if core_alive && !manual_stop {
            let _ = Box::pin(core.sync_network_state("watchdog_uplink")).await;
        }
        if !core_alive && !manual_stop {
            let store_snapshot = Box::new(core.state.data.read().await.clone());
            let _ = net_stack::hold_kill_switch(&store_snapshot).await;
        }

        Box::new(WatchdogPreL0 {
            desired_digest_snapshot,
            applied_digest,
            core_health_reachable: has_health_snapshot,
            enable_watchdog,
            core_binary_ok,
            bin_path_str,
            memory_limit_mb,
            reload_in_progress,
            config_drift,
            pressure_level: parsed.pressure_level,
            fakeip_v4_used: parsed.fakeip_v4_used,
            dns_cache_entries: parsed.dns_cache_entries,
            manual_stop,
            wan_healthy,
            dns_healthy,
            core_hyst_healthy,
            dns_target,
            dns_fail_streak: dns_streak,
            dns_probe_ms: dns_ms,
            wd_state_label,
            lkg_observing,
            safe_minimal_active,
        })
    })
}

#[cfg(feature = "monitoring-full")]
#[inline(never)]
fn run_watchdog_prep_full_boxed<'a>(
    core: &'a CoreManager,
    core_alive: bool,
    now: i64,
    store_gen: u64,
    wan6_available: bool,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Box<WatchdogPreL0>> + Send + 'a>> {
    Box::pin(async move {
        let mut mon_inputs =
            load_watchdog_tick_inputs_full_boxed(core, core_alive, store_gen, wan6_available).await;
        let desired_digest = std::mem::take(&mut mon_inputs.desired_digest);
        let enable_watchdog = mon_inputs.enable_watchdog;
        let core_config_path = std::mem::take(&mut mon_inputs.core_config_path);
        let memory_limit_mb = mon_inputs.memory_limit_mb;
        let mon_inputs_dns_target = mon_inputs.dns_target;
        let desired_digest_snapshot = desired_digest.clone();

        let bin_path_str = Box::pin(core.resolve_bin_path()).await;
        let binary_check = check_core_binary_integrity(Path::new(&bin_path_str));
        let (core_binary_ok, core_binary_error) = match &binary_check {
            Ok(()) => (true, String::new()),
            Err(e) => (false, e.clone()),
        };

        let mut mon_polls = gather_monitoring_polls_full_boxed(
            core,
            core_alive,
            &desired_digest,
            &core_config_path,
            &mon_inputs,
        )
        .await;
        let (wan_ms, dns_ms, health_val, applied_digest, reload_in_progress, config_drift) = (
            mon_polls.wan_ms,
            mon_polls.dns_ms,
            mon_polls.health_val.take(),
            std::mem::take(&mut mon_polls.applied_digest),
            mon_polls.reload_in_progress,
            mon_polls.config_drift,
        );
        let has_health_snapshot = health_val.is_some();
        let parsed = extract_core_health_scalars(health_val.as_ref(), core_alive);
        let manual_stop = core.is_manually_stopped();

        let mut mon_eval = {
            let mut wd = core.watchdog.lock().await;
            eval_monitoring_full_locked(
                &mut wd,
                now,
                core_alive,
                manual_stop,
                &mon_inputs,
                mon_polls,
                health_val.as_ref(),
            )
        };
        drop(health_val);
        drop(mon_inputs);

        let blackboxes = list_blackboxes();
        let wd_state_label = build_wd_state_label(
            manual_stop,
            mon_eval.wan_healthy,
            mon_eval.core_hyst_healthy,
            mon_eval.dns_healthy,
            config_drift,
        );

        let (lkg_observing, safe_minimal_active) = {
            let mut live = core.state.live.write().await;
            write_common_live_fields(
                &mut live,
                mon_eval.wan_healthy,
                mon_eval.dns_healthy,
                wan_ms,
                dns_ms,
                mon_eval.wan_streak,
                mon_eval.dns_streak,
                mon_eval.core_streak,
                &parsed,
                desired_digest,
                applied_digest.clone(),
                config_drift,
                core_binary_ok,
                core_binary_error,
                mon_eval.restarts_10m,
                mon_eval.anomalies_count,
                mon_eval.recent_flight_failures,
                blackboxes,
                wd_state_label.clone(),
                core_alive,
                has_health_snapshot,
                now,
            );
            live.service_health = std::mem::take(&mut mon_eval.sh_summary);
            live.adaptive_probe_stats = std::mem::take(&mut mon_eval.ap_stats);
            (live.lkg_observing, live.safe_minimal_active)
        };

        Box::pin(maybe_tick_wan_failover(
            core,
            core_alive && !manual_stop,
            now,
        ))
        .await;
        Box::pin(maybe_tick_routing_profiles(core, now)).await;
        Box::pin(maybe_tick_section_fail_policy(
            core,
            core_alive && !manual_stop,
            now,
        ))
        .await;
        if core_alive && !manual_stop {
            let _ = Box::pin(core.sync_network_state("watchdog_uplink")).await;
        }
        if !core_alive && !manual_stop {
            let store_snapshot = Box::new(core.state.data.read().await.clone());
            let _ = net_stack::hold_kill_switch(&store_snapshot).await;
        }

        Box::new(WatchdogPreL0 {
            desired_digest_snapshot,
            applied_digest,
            core_health_reachable: has_health_snapshot,
            enable_watchdog,
            core_binary_ok,
            bin_path_str,
            memory_limit_mb,
            reload_in_progress,
            config_drift,
            pressure_level: parsed.pressure_level,
            fakeip_v4_used: parsed.fakeip_v4_used,
            dns_cache_entries: parsed.dns_cache_entries,
            manual_stop,
            wan_healthy: mon_eval.wan_healthy,
            dns_healthy: mon_eval.dns_healthy,
            core_hyst_healthy: mon_eval.core_hyst_healthy,
            dns_target: mon_inputs_dns_target,
            dns_fail_streak: mon_eval.dns_streak,
            dns_probe_ms: dns_ms,
            wd_state_label,
            lkg_observing,
            safe_minimal_active,
            firewall_ok: mon_eval.firewall_ok,
            recommendations: std::mem::take(&mut mon_eval.recommendations),
            ap_probe_targets: std::mem::take(&mut mon_eval.ap_probe_targets),
        })
    })
}

struct ParsedHealthScalars {
    pressure_level: String,
    fd_open: u64,
    fd_limit: u64,
    reload_count: u64,
    pool_purges: u64,
    inbound_cap_drops: u64,
    fakeip_v4_used: u64,
    fakeip_v4_cap: u64,
    fakeip_evictions: u64,
    udp_nat_active: u64,
    udp_nat_evictions: u64,
    dns_cache_entries: u64,
    dns_cache_hits: u64,
    dns_cache_misses: u64,
    dns_upstream_errors: u64,
    outbound_health: Vec<OutboundHealthEntry>,
}

fn build_wd_state_label(
    manual_stop: bool,
    wan_healthy: bool,
    core_hyst_healthy: bool,
    dns_healthy: bool,
    config_drift: bool,
) -> String {
    if manual_stop {
        "manual_stop"
    } else if !wan_healthy {
        "wan_down"
    } else if !core_hyst_healthy || !dns_healthy {
        "degraded"
    } else if config_drift {
        "config_drift"
    } else {
        "healthy"
    }
    .to_string()
}

#[inline(never)]
fn extract_core_health_scalars(
    health_val: Option<&Value>,
    core_alive: bool,
) -> ParsedHealthScalars {
    let pressure_level = health_val
        .and_then(|h| h.pointer("/memory/pressure_level"))
        .and_then(Value::as_str)
        .unwrap_or(if core_alive { "normal" } else { "stopped" })
        .to_string();
    let fd_open = health_val
        .and_then(|h| h.pointer("/fds/open"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let fd_limit = health_val
        .and_then(|h| h.pointer("/fds/soft_limit"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let reload_count = health_val
        .and_then(|h| h.get("reload_count"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let pool_purges = health_val
        .and_then(|h| h.pointer("/memory/pool_purges_total"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let inbound_cap_drops = health_val
        .and_then(|h| h.pointer("/connections/inbound_cap_drops"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let fakeip_v4_used = health_val
        .and_then(|h| h.pointer("/dns/fakeip/v4_used"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let fakeip_v4_cap = health_val
        .and_then(|h| h.pointer("/dns/fakeip/v4_cap"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let fakeip_evictions = health_val
        .and_then(|h| h.pointer("/dns/fakeip/evictions"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let udp_nat_active = health_val
        .and_then(|h| h.pointer("/udp_nat/active"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let udp_nat_evictions = health_val
        .and_then(|h| h.pointer("/udp_nat/evictions_total"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let dns_cache_entries = health_val
        .and_then(|h| h.pointer("/dns/cache_entries"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let dns_cache_hits = health_val
        .and_then(|h| h.pointer("/dns/cache_hits"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let dns_cache_misses = health_val
        .and_then(|h| h.pointer("/dns/cache_misses"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let dns_upstream_errors: u64 = health_val
        .and_then(|h| h.pointer("/dns/servers"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|s| s.get("errors_total").and_then(Value::as_u64).unwrap_or(0))
                .sum()
        })
        .unwrap_or(0);
    let outbound_health: Vec<OutboundHealthEntry> = health_val
        .and_then(|h| h.get("outbounds"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|o| OutboundHealthEntry {
                    tag: o
                        .get("tag")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    kind: o
                        .get("type")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    dial_ok: o.get("dial_ok").and_then(Value::as_u64).unwrap_or(0),
                    dial_fail: o.get("dial_fail").and_then(Value::as_u64).unwrap_or(0),
                    ewma_handshake_ms: o
                        .get("ewma_handshake_ms")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                    last_err_class: o
                        .get("last_err_class")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    last_err_detail: o
                        .get("last_err_detail")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    wg_up: o.get("wg_up").and_then(Value::as_bool),
                    wg_last_handshake_age_secs: o
                        .get("wg_last_handshake_age_secs")
                        .and_then(Value::as_u64),
                    selected: o
                        .get("selected")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                })
                .collect()
        })
        .unwrap_or_default();
    ParsedHealthScalars {
        pressure_level,
        fd_open,
        fd_limit,
        reload_count,
        pool_purges,
        inbound_cap_drops,
        fakeip_v4_used,
        fakeip_v4_cap,
        fakeip_evictions,
        udp_nat_active,
        udp_nat_evictions,
        dns_cache_entries,
        dns_cache_hits,
        dns_cache_misses,
        dns_upstream_errors,
        outbound_health,
    }
}

#[allow(clippy::too_many_arguments)]
fn write_common_live_fields(
    live: &mut crate::store::LiveTelemetry,
    wan_healthy: bool,
    dns_healthy: bool,
    wan_ms: u64,
    dns_ms: u64,
    wan_streak: u32,
    dns_streak: u32,
    core_streak: u32,
    parsed: &ParsedHealthScalars,
    desired_digest: String,
    applied_digest: String,
    config_drift: bool,
    core_binary_ok: bool,
    core_binary_error: String,
    restarts_10m: u32,
    anomalies_count: usize,
    recent_flight_failures: usize,
    blackboxes: Vec<BlackboxSummary>,
    wd_state_label: String,
    core_alive: bool,
    has_health_snapshot: bool,
    now: i64,
) {
    live.wan_healthy = wan_healthy;
    live.dns_healthy = dns_healthy;
    live.wan_probe_ms = wan_ms;
    live.dns_probe_ms = dns_ms;
    live.wan_fail_streak = wan_streak;
    live.dns_fail_streak = dns_streak;
    live.core_fail_streak = core_streak;
    live.core_pressure_level = parsed.pressure_level.clone();
    live.core_fd_open = parsed.fd_open;
    live.core_fd_limit = parsed.fd_limit;
    live.core_reload_count = parsed.reload_count;
    live.core_pool_purges = parsed.pool_purges;
    live.core_inbound_cap_drops = parsed.inbound_cap_drops;
    live.fakeip_v4_used = parsed.fakeip_v4_used;
    live.fakeip_v4_cap = parsed.fakeip_v4_cap;
    live.fakeip_evictions = parsed.fakeip_evictions;
    live.udp_nat_active = parsed.udp_nat_active;
    live.udp_nat_evictions = parsed.udp_nat_evictions;
    live.dns_cache_entries = parsed.dns_cache_entries;
    live.dns_cache_hits = parsed.dns_cache_hits;
    live.dns_cache_misses = parsed.dns_cache_misses;
    live.dns_upstream_errors = parsed.dns_upstream_errors;
    live.desired_config_digest = desired_digest;
    live.applied_config_digest = applied_digest;
    live.config_drift = config_drift;
    live.core_binary_ok = core_binary_ok;
    live.core_binary_error = core_binary_error;
    live.watchdog_restarts_10m = restarts_10m;
    if !core_alive || has_health_snapshot {
        live.outbound_health = parsed.outbound_health.clone();
    }
    let core_pid = live.core_pid;
    let core_uptime_secs = live.core_uptime_secs;
    live.record_outbound_poll_at(
        &parsed.outbound_health,
        has_health_snapshot,
        core_alive,
        core_pid,
        core_uptime_secs,
        now,
    );
    live.anomalies_count = anomalies_count;
    live.recent_flight_failures = recent_flight_failures;
    live.blackboxes = blackboxes;
    live.watchdog_state = wd_state_label;
}

#[inline(never)]
fn run_self_heal_tick_boxed<'a>(
    core: &'a Arc<CoreManager>,
    core_alive: bool,
    now: i64,
    pre: &'a WatchdogPreL0,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
    Box::pin(async move {
        let (
            mode_str,
            enable_watchdog,
            is_entware,
            proxy_mode,
            emergency_direct_bypass_setting,
            has_fail_closed_section,
            ai_proxy_health_enabled,
            ai_proxy_health_interval,
            ai_proxy_health_fail_threshold,
            ai_proxy_health_url,
            ai_dns_continuous_enabled,
            ai_dns_interval,
            ai_smart_cooldowns_enabled,
            ai_adaptive_intervals_enabled,
            ai_graceful_degradation_enabled,
            ai_anomaly_detection_enabled,
            ai_anomaly_reconnect_threshold,
            empty_sub_count,
            dont_touch_dhcp,
            stream_enabled,
            fakeip_enabled,
            bootstrap_dns_servers,
            fakeip_inet4_range,
        ) = {
            let d = core.state.data.read().await;
            let has_fc = d.sections.iter().any(crate::store::is_fail_closed_section);
            let empty_subs = count_auto_update_empty_subscriptions(&d);
            (
                d.settings.self_heal_mode.clone(),
                d.settings.enable_watchdog,
                crate::platform::is_entware(),
                d.settings.proxy_mode.clone(),
                d.settings.emergency_direct_bypass,
                has_fc,
                d.settings.ai_proxy_health_enabled,
                u64::from(d.settings.ai_proxy_health_interval.max(15)),
                d.settings.ai_proxy_health_fail_threshold.max(1),
                d.settings.ai_proxy_health_url.clone(),
                d.settings.ai_dns_continuous_enabled,
                u64::from(d.settings.ai_dns_interval.max(30)),
                d.settings.ai_smart_cooldowns_enabled,
                d.settings.ai_adaptive_intervals_enabled,
                d.settings.ai_graceful_degradation_enabled,
                d.settings.ai_anomaly_detection_enabled,
                d.settings.ai_anomaly_reconnect_threshold.max(1),
                empty_subs,
                d.settings.dont_touch_dhcp,
                d.settings.stream_enabled,
                d.settings.fakeip_enabled,
                d.settings.bootstrap_dns_servers.clone(),
                d.settings.fakeip_inet4_range.clone(),
            )
        };
        if !enable_watchdog || pre.manual_stop {
            return;
        }
        let mode = crate::self_heal::SelfHealMode::parse(&mode_str);
        let min_tick_gap =
            if ai_adaptive_intervals_enabled && pre.wan_healthy && pre.dns_healthy && core_alive {
                60
            } else if ai_smart_cooldowns_enabled && (!pre.dns_healthy || !core_alive) {
                15
            } else {
                30
            };
        let (
            wan_just_recovered,
            should_run_tick,
            emergency_active,
            emergency_since,
            core_unresponsive_streak,
            reconnects_1h,
        ) = {
            let mut wd = core.watchdog.lock().await;
            let recovered = !wd.prev_wan_healthy && pre.wan_healthy;
            wd.prev_wan_healthy = pre.wan_healthy;
            let core_health_ok = core_alive && pre.core_health_reachable;
            if !core_alive || pre.reload_in_progress {
                wd.core_unresponsive_streak = 0;
            } else if !core_health_ok {
                wd.core_unresponsive_streak = wd.core_unresponsive_streak.saturating_add(1);
            } else {
                wd.core_unresponsive_streak = 0;
            }
            let due = recovered
                || wd.last_self_heal_tick == 0
                || now.saturating_sub(wd.last_self_heal_tick) >= min_tick_gap;
            if due {
                wd.last_self_heal_tick = now;
            }
            let r1h = wd.reconnects_in_1h(now);
            (
                recovered,
                due,
                wd.emergency_bypass_active,
                wd.emergency_bypass_since,
                wd.core_unresponsive_streak,
                r1h,
            )
        };
        if !should_run_tick && !emergency_active {
            return;
        }

        let live_snap = {
            let d_snap = core.state.data.read().await;
            let live = core.state.live.read().await;
            let active_selected = crate::diagnostics::collect_active_outbound_tags_from_live(
                &live.outbound_health,
                &d_snap,
            );
            (
                live.core_fd_open,
                live.core_fd_limit,
                live.core_pressure_level.eq_ignore_ascii_case("critical"),
                live.dns_upstream_errors,
                live.watchdog_state.clone(),
                live.outbound_health
                    .iter()
                    .filter(|o| {
                        o.wg_last_handshake_age_secs.is_some_and(|a| a > 180)
                            && (active_selected.is_empty()
                                || active_selected.contains(o.tag.as_str()))
                    })
                    .map(|o| o.tag.clone())
                    .collect::<Vec<String>>(),
            )
        };
        let (fd_open, fd_limit, core_memory_pressure_critical, dns_up_err, wd_state, stale_wg_tags) =
            live_snap;
        let fd_pct = fd_open
            .saturating_mul(100)
            .checked_div(fd_limit)
            .map(|v| v.min(100) as u8)
            .unwrap_or(0);

        let tmpfs_free_pct = crate::sys_info::stat_fs_free_pct(&crate::store::runtime_state_dir())
            .map(|(_, _, pct)| pct);
        let duplicate_core_count =
            crate::sys_info::count_running_processes_by_name_and_arg("tachyon-core", "run");
        let clock_skew = unix_now_secs() < 1_700_000_000;

        let mut dnsmasq_cascade_broken = false;
        let mut resolv_conf_invalid = false;
        let mut fw4_offload_guard_missing = false;
        let mut ip_symlink_clobbered = false;
        let mut odhcpd_ipv6_missing = false;
        let mut fakeip6_drift = false;

        if !is_entware && !cfg!(windows) {
            ip_symlink_clobbered =
                crate::net_stack::detect_busybox_clobbered_ip_symlink().is_some();
            if !dont_touch_dhcp {
                let due_dns = {
                    let mut wd = core.watchdog.lock().await;
                    if !ai_dns_continuous_enabled {
                        false
                    } else if wd.last_dns_continuous_ts == 0
                        || now.saturating_sub(wd.last_dns_continuous_ts) >= ai_dns_interval as i64
                        || !pre.dns_healthy
                    {
                        wd.last_dns_continuous_ts = now;
                        true
                    } else {
                        false
                    }
                };
                if due_dns {
                    let (ok, _) = Box::pin(crate::net_stack::check_dnsmasq_cascade_live())
                        .await
                        .evaluate();
                    dnsmasq_cascade_broken = !ok;
                }
                resolv_conf_invalid = std::fs::read_to_string("/etc/resolv.conf")
                    .map(|raw| {
                        let has_ns = raw.lines().any(|l| {
                            !l.trim().starts_with('#') && l.trim().starts_with("nameserver")
                        });
                        !has_ns || (!raw.contains("127.0.0.1") && !raw.contains("::1"))
                    })
                    .unwrap_or(true);
            }
            if matches!(proxy_mode.as_str(), "tproxy" | "ebpf" | "redirect" | "tun") {
                let d_snap = core.state.data.read().await;
                let wan6 = crate::store::probe_wan6_runtime_state();
                let ipv6_st = crate::store::resolve_effective_ipv6_state(
                    &d_snap.settings,
                    wan6.wan6_available,
                );
                if !d_snap.settings.smart_queue {
                    let (sw, hw) = crate::diagnostics::read_firewall_flow_offloading_public();
                    if sw || hw {
                        fw4_offload_guard_missing =
                            !crate::diagnostics::flow_offload_guard_installed_public(
                                &d_snap,
                                ipv6_st.is_active(),
                            );
                    }
                }
                if ipv6_st.is_active() && !dont_touch_dhcp {
                    if let Ok(dhcp_raw) = std::fs::read_to_string("/etc/config/dhcp") {
                        let (ok, _) = crate::diagnostics::evaluate_odhcpd_ipv6_dns(&dhcp_raw, true);
                        odhcpd_ipv6_missing = !ok;
                    }
                    if core_alive && fakeip_enabled {
                        let eff_dns =
                            crate::store::effective_dns_strategy(&d_snap.settings, ipv6_st);
                        let cfg_path = CoreManager::effective_core_config_path_for(
                            &core.state,
                            &d_snap.settings,
                        );
                        if eff_dns != "ipv4_only"
                            && !CoreManager::core_config_ipv6_matches(&cfg_path, &d_snap, ipv6_st)
                        {
                            fakeip6_drift = true;
                        }
                    }
                }
            }
        }

        // Optional proxy E2E health check governed by ai_proxy_health_* settings
        #[cfg(feature = "monitoring-full")]
        let mut proxy_health_failed = false;
        #[cfg(not(feature = "monitoring-full"))]
        let proxy_health_failed = {
            let _ = (
                ai_proxy_health_enabled,
                ai_proxy_health_interval,
                ai_proxy_health_fail_threshold,
                &ai_proxy_health_url,
            );
            false
        };
        #[cfg(feature = "monitoring-full")]
        if core_alive && pre.wan_healthy && ai_proxy_health_enabled {
            let due_proxy = {
                let mut wd = core.watchdog.lock().await;
                if wd.last_proxy_health_ts == 0
                    || now.saturating_sub(wd.last_proxy_health_ts)
                        >= ai_proxy_health_interval as i64
                {
                    wd.last_proxy_health_ts = now;
                    true
                } else {
                    false
                }
            };
            if due_proxy {
                let candidates: Vec<String> = {
                    let d_snap = core.state.data.read().await;
                    let live = core.state.live.read().await;
                    crate::diagnostics::collect_live_selected_proxy_tags(
                        &live.outbound_health,
                        &d_snap,
                    )
                    .into_iter()
                    .take(4)
                    .collect()
                };
                if candidates.is_empty() {
                    let mut wd = core.watchdog.lock().await;
                    wd.proxy_health_fail_streak = 0;
                    proxy_health_failed = false;
                } else {
                    let mut any_ok = false;
                    for tag in candidates {
                        let ms = Box::pin(core.probe_single_node_e2e_delay_with_url(
                            &tag,
                            Some(&ai_proxy_health_url),
                        ))
                        .await;
                        if ms > 0 {
                            any_ok = true;
                            break;
                        }
                    }
                    let mut wd = core.watchdog.lock().await;
                    if any_ok {
                        wd.proxy_health_fail_streak = 0;
                    } else {
                        wd.proxy_health_fail_streak = wd.proxy_health_fail_streak.saturating_add(1);
                    }
                    proxy_health_failed =
                        wd.proxy_health_fail_streak >= ai_proxy_health_fail_threshold;
                }
            }
        }

        #[cfg(feature = "stream")]
        let stream_down = if stream_enabled {
            let st = Box::pin(crate::stream_mgr::get_stream_status(&core.state)).await;
            let port = st.get("port").and_then(Value::as_u64).unwrap_or(8090) as u16;
            st.get("running").and_then(Value::as_bool) != Some(true)
                && !crate::stream_mgr::is_stream_reachable(port)
        } else {
            false
        };
        #[cfg(not(feature = "stream"))]
        let stream_down = {
            let _ = stream_enabled;
            false
        };

        #[cfg(feature = "warp-auto")]
        let warp_zero_healthy_sources: Vec<String> = {
            let d_snap = core.state.data.read().await;
            crate::warp_auto::collect_all_public_statuses(&core.state, &d_snap)
                .into_iter()
                .filter(|s| s.enabled && s.healthy_slots == 0 && s.target_count > 0)
                .map(|s| s.source_id)
                .collect()
        };
        #[cfg(not(feature = "warp-auto"))]
        let warp_zero_healthy_sources: Vec<String> = Vec::new();

        let fakeip_probe_cidr = if fakeip_enabled {
            fakeip_inet4_range.as_str()
        } else {
            ""
        };
        let dns_bootstrap_broken = cached_bootstrap_dns_broken_with(
            core,
            now,
            pre.wan_healthy,
            pre.dns_healthy,
            dns_up_err,
            &bootstrap_dns_servers,
            fakeip_probe_cidr,
            |servers, cidr| async move {
                #[cfg(feature = "monitoring-full")]
                {
                    crate::dns_doctor::probe_bootstrap_servers(&servers, &cidr)
                        .await
                        .into_iter()
                        .map(|e| BootstrapProbeOutcome {
                            reachable: e.reachable,
                            fakeip_loop: e.fakeip_loop,
                        })
                        .collect()
                }
                #[cfg(not(feature = "monitoring-full"))]
                {
                    let _ = cidr;
                    probe_bootstrap_servers_light(&servers).await
                }
            },
        )
        .await;

        let obs = crate::self_heal::SelfHealObservation {
            now,
            mode: Some(mode),
            watchdog_enabled: enable_watchdog,
            manual_stop: pre.manual_stop,
            is_entware,
            proxy_mode,
            wan_healthy: pre.wan_healthy,
            wan_just_recovered,
            core_alive,
            core_health_reachable: core_alive && pre.core_health_reachable,
            core_unresponsive_streak,
            duplicate_core_count,
            clock_skew,
            tmpfs_free_pct,
            dnsmasq_cascade_broken,
            resolv_conf_invalid,
            fw4_offload_guard_missing,
            ip_symlink_clobbered,
            odhcpd_ipv6_missing,
            fakeip6_drift,
            fd_pct,
            core_memory_pressure_critical,
            stale_wg_tags,
            empty_sub_count,
            warp_zero_healthy_sources,
            stream_down,
            dns_bootstrap_broken,
            dns_upstream_error_burst: !pre.dns_healthy && dns_up_err >= 5,
            proxy_health_failed,
            lkg_rollback_exhausted: wd_state == "lkg_rollback_failed",
            emergency_direct_bypass_setting,
            has_fail_closed_section,
            emergency_bypass_active: emergency_active,
            emergency_bypass_since: emergency_since,
            reconnect_count_1h: reconnects_1h,
            anomaly_reconnect_threshold: ai_anomaly_reconnect_threshold,
            anomaly_detection_enabled: ai_anomaly_detection_enabled,
        };

        let decisions = {
            let mut wd = core.watchdog.lock().await;
            crate::self_heal::plan_self_heal_actions(&obs, &mut wd.self_heal)
        };

        let (ai_reload_dedup_enabled, ai_config_validation_enabled) = {
            let d_snap = core.state.data.read().await;
            (
                d_snap.settings.ai_reload_dedup_enabled,
                d_snap.settings.ai_config_validation_enabled,
            )
        };

        for dec in decisions {
            match dec.action {
                crate::self_heal::SelfHealAction::RecordAnomalyAlert { reason } => {
                    core.state
                        .live
                        .write()
                        .await
                        .push_event("warn", "watchdog", &reason);
                }
                crate::self_heal::SelfHealAction::EnterEmergencyBypass { reason } => {
                    if !ai_graceful_degradation_enabled {
                        core.state.live.write().await.push_event(
                            "warn",
                            "watchdog",
                            &format!("Emergency bypass suppressed (ai_graceful_degradation_enabled=false): {reason}"),
                        );
                        continue;
                    }
                    let _ = Box::pin(core.stop()).await;
                    let _ = Box::pin(net_stack::restore_native_network_stack()).await;
                    {
                        let mut wd = core.watchdog.lock().await;
                        wd.emergency_bypass_active = true;
                        wd.emergency_bypass_since = now;
                        wd.emergency_bypass_reason = reason.clone();
                    }
                    let mut live = core.state.live.write().await;
                    live.emergency_bypass_active = true;
                    live.emergency_bypass_since = now;
                    live.emergency_bypass_reason = reason.clone();
                    live.watchdog_state = "emergency_bypass".to_string();
                    live.push_event("error", "watchdog", &reason);
                }
                crate::self_heal::SelfHealAction::ProbeExitEmergencyBypass => {
                    if Box::pin(core.start()).await.is_ok() {
                        let mut wd = core.watchdog.lock().await;
                        wd.emergency_bypass_active = false;
                        wd.emergency_bypass_since = 0;
                        wd.emergency_bypass_reason.clear();
                        drop(wd);
                        let mut live = core.state.live.write().await;
                        live.emergency_bypass_active = false;
                        live.emergency_bypass_since = 0;
                        live.emergency_bypass_reason.clear();
                        live.push_event(
                            "info",
                            "watchdog",
                            "Выход из аварийного режима Emergency Direct Bypass: ядро запущено",
                        );
                    } else {
                        let mut wd = core.watchdog.lock().await;
                        wd.emergency_bypass_since = now;
                    }
                }
                crate::self_heal::SelfHealAction::Fix {
                    fix_id,
                    level,
                    reason,
                } => {
                    let is_fw_reload = matches!(
                        fix_id.as_str(),
                        "reconcile_firewall" | "reconcile_nftables" | "sync_flow_offload_guard"
                    );
                    if is_fw_reload && ai_reload_dedup_enabled {
                        let skip_dup = {
                            let mut wd = core.watchdog.lock().await;
                            if wd.last_firewall_reload_ts > 0
                                && now.saturating_sub(wd.last_firewall_reload_ts) < 120
                            {
                                true
                            } else {
                                wd.last_firewall_reload_ts = now;
                                false
                            }
                        };
                        if skip_dup {
                            continue;
                        }
                    }
                    let effective_fix = if ai_config_validation_enabled
                        && fix_id == "restart_core"
                        && level == "L3"
                    {
                        let d_snap = core.state.data.read().await;
                        let cfg_path = CoreManager::effective_core_config_path_for(
                            &core.state,
                            &d_snap.settings,
                        );
                        let cfg_invalid = std::fs::read_to_string(&cfg_path)
                            .map(|raw| crate::yaml_codec::parse_json_or_yaml(&raw).is_none())
                            .unwrap_or(false);
                        if cfg_invalid && core.state.lkg_path.exists() {
                            "rollback_known_good".to_string()
                        } else {
                            fix_id.clone()
                        }
                    } else {
                        fix_id.clone()
                    };
                    let res = Box::pin(crate::diagnostics::apply_quick_fix_verified_with_trigger(
                        &core.state,
                        core,
                        &effective_fix,
                        false,
                        true,
                        "auto",
                    ))
                    .await;
                    let (ok, status_label, detail_suffix) = format_self_heal_outcome(&res);
                    let key = format!("sh:{effective_fix}");
                    let planned_key = format!("sh:{fix_id}");
                    {
                        let mut wd = core.watchdog.lock().await;
                        wd.self_heal.record_outcome(&key, now, ok);
                        if planned_key != key {
                            wd.self_heal.record_outcome(&planned_key, now, ok);
                        }
                        if effective_fix == "flush_core_dns" {
                            wd.last_dns_flush_ts = now;
                        }
                        if matches!(
                            effective_fix.as_str(),
                            "reset_outbound_pool" | "restart_core" | "rollback_known_good"
                        ) {
                            wd.proxy_health_fail_streak = 0;
                        }
                    }
                    let mut live = core.state.live.write().await;
                    live.watchdog_last_action = format!("{level}:{effective_fix}");
                    live.watchdog_last_action_ts = now;
                    live.push_event(
                        if ok { "info" } else { "warn" },
                        "self_heal",
                        &format!(
                            "[{level}] {effective_fix} ({reason}): {status_label}{detail_suffix}"
                        ),
                    );
                }
            }
        }

        let (fw1h, a10m) = {
            let wd = core.watchdog.lock().await;
            (
                wd.self_heal.flash_writes_1h.len() as u32,
                wd.self_heal.actions_10m.len() as u32,
            )
        };
        let mut live = core.state.live.write().await;
        live.self_heal_last_tick = now;
        live.self_heal_flash_writes_1h = fw1h;
        live.self_heal_actions_10m = a10m;
    })
}

#[inline(never)]
fn run_watchdog_escalations_boxed<'a>(
    core: &'a CoreManager,
    core_alive: bool,
    now: i64,
    pre: &'a mut WatchdogPreL0,
    self_heal_mode: crate::self_heal::SelfHealMode,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + 'a>> {
    Box::pin(async move {
        // Escalation suppression: never restart core/DNS when WAN is down
        if !pre.wan_healthy {
            let should_log = core
                .watchdog
                .lock()
                .await
                .cooldown_ready("wan_down_log", now, 60);
            if should_log {
                core.state.live.write().await.push_event(
                    "warn",
                    "watchdog",
                    "WAN unreachable: suppressing core/DNS restart escalations",
                );
            }
            return false;
        }

        let desired_digest_snapshot = &pre.desired_digest_snapshot;
        let applied_digest = &pre.applied_digest;
        let core_binary_ok = pre.core_binary_ok;
        let bin_path_str = &pre.bin_path_str;
        let memory_limit_mb = pre.memory_limit_mb;
        let reload_in_progress = pre.reload_in_progress;
        let config_drift = pre.config_drift;
        let pressure_level = &pre.pressure_level;
        let fakeip_v4_used = pre.fakeip_v4_used;
        let dns_cache_entries = pre.dns_cache_entries;
        let dns_healthy = pre.dns_healthy;
        let core_hyst_healthy = pre.core_hyst_healthy;
        let lkg_observing = pre.lkg_observing;
        let safe_minimal_active = pre.safe_minimal_active;
        let mut wd_state_label = pre.wd_state_label.clone();

        let mut action_taken: Option<&'static str> = None;

        if !core_alive && !core_hyst_healthy {
            let data_dir = core
                .state
                .path
                .parent()
                .unwrap_or_else(|| Path::new("data"))
                .to_path_buf();
            let has_bin_backup = snapshots::read_backup_meta(&data_dir, "tachyon-core").is_some();

            if !core_binary_ok && has_bin_backup {
                let allow = core
                    .watchdog
                    .lock()
                    .await
                    .cooldown_ready("l5_bin_rollback", now, 60);
                if allow {
                    let target_bin = PathBuf::from(&bin_path_str);
                    let dd = data_dir.clone();
                    let res = tokio::task::spawn_blocking(move || {
                        snapshots::rollback_binary(&dd, "tachyon-core", &target_bin)
                    })
                    .await;
                    if matches!(res, Ok(Ok(_))) {
                        let start_res = boxed_core_start(core).await;
                        if let (Some(act), Some(lbl)) = l5_binary_rollback_outcome(&start_res) {
                            action_taken = Some(act);
                            wd_state_label = lbl.to_string();
                        } else if let Err(err) = start_res {
                            core.state.live.write().await.push_event(
                                "warn",
                                "watchdog",
                                &format!("L5 binary rollback core start failed: {err}"),
                            );
                        }
                    }
                }
            } else if (lkg_observing
                || core.watchdog.lock().await.restarts_in_window(now)
                    >= CIRCUIT_BREAKER_MAX_RESTARTS as u32)
                && core.state.lkg_path.exists()
            {
                let (act, lbl) = attempt_l4_lkg_rollback_with(
                    core,
                    now,
                    desired_digest_snapshot,
                    |c| boxed_capture_blackbox(c, "core_crash_lkg_rollback"),
                    |c| {
                        boxed_rollback_lkg(
                            c,
                            "Автооткат watchdog: ядро остановилось после изменения конфига",
                        )
                    },
                )
                .await;
                action_taken = act;
                if let Some(new_lbl) = lbl {
                    wd_state_label = new_lbl;
                }
            } else {
                let allow_restart =
                    core.watchdog
                        .lock()
                        .await
                        .cooldown_ready("l3_core_restart", now, 20);
                if allow_restart {
                    let _ = boxed_capture_blackbox(core, "core_down").await;
                    let tripped = core.watchdog.lock().await.record_restart(now);
                    if tripped && core.state.lkg_path.exists() {
                        let rollback_key =
                            current_lkg_rollback_key(core, desired_digest_snapshot).await;
                        let suppressed = core
                            .watchdog
                            .lock()
                            .await
                            .last_failed_lkg_rollback_key
                            .as_deref()
                            == Some(rollback_key.as_str());
                        if suppressed {
                            wd_state_label = "lkg_rollback_failed".to_string();
                        } else {
                            match boxed_rollback_lkg(
                                core,
                                "Автооткат watchdog: частые перезапуски ядра",
                            )
                            .await
                            {
                                Ok(true) => {
                                    core.watchdog.lock().await.last_failed_lkg_rollback_key = None;
                                    action_taken = Some("L4_circuit_breaker_lkg_rollback");
                                }
                                Ok(false) | Err(_) => {
                                    let post_key = current_lkg_rollback_key(core, "").await;
                                    core.watchdog.lock().await.last_failed_lkg_rollback_key =
                                        Some(post_key);
                                    wd_state_label = "lkg_rollback_failed".to_string();
                                }
                            }
                        }
                    } else if boxed_core_start(core).await.is_ok() {
                        core.watchdog.lock().await.record_reconnect(now);
                        action_taken = Some("L3_core_restart");
                    }
                }
            }
        } else if core_alive {
            // A legacy notrack table silently breaks every core dial (DNS, DoH, rule-sets,
            // proxy upstream). Purge it before any restart/flush so it cannot escalate.
            let allow_purge =
                core.watchdog
                    .lock()
                    .await
                    .cooldown_ready("l1_bypass_notrack_purge", now, 120);
            if allow_purge && net_stack::purge_legacy_bypass_notrack().await {
                core.state.live.write().await.push_event(
                "warn",
                "watchdog",
                "Удалена устаревшая nft-таблица tachyon_raw: notrack обрывал исходящие соединения ядра",
            );
                action_taken = Some("L1_bypass_notrack_purge");
            }

            if !reload_in_progress && should_trigger_drift_reload(config_drift, safe_minimal_active)
            {
                let (allow, prev_streak) = {
                    let mut wd = core.watchdog.lock().await;
                    if wd.drift_confirm_ticks < 2 {
                        (false, wd.drift_reload_streak)
                    } else {
                        let prev = wd.drift_reload_streak;
                        (
                            should_allow_drift_reload(
                                &mut wd,
                                desired_digest_snapshot,
                                applied_digest,
                                now,
                            ),
                            prev,
                        )
                    }
                };
                if allow && boxed_core_reload(core).await.is_ok() {
                    {
                        let mut wd = core.watchdog.lock().await;
                        wd.drift_reload_streak = prev_streak;
                        mark_drift_reload_executed(
                            &mut wd,
                            desired_digest_snapshot,
                            applied_digest,
                        );
                    }
                    core.state.live.write().await.config_drift = false;
                    action_taken = Some("L2_config_drift_reload");
                }
            }

            let core_rss_bytes = core.state.live.read().await.core_rss_bytes;
            let effective_limit_mb = crate::core_mgr::CoreManager::effective_core_memory_limit_mb(
                memory_limit_mb,
                crate::core_mgr::CoreManager::read_total_ram_kb(),
            );
            let limit_for_threshold_mb = if effective_limit_mb > 0 {
                effective_limit_mb
            } else {
                memory_limit_mb
            };
            let rss_over_configured = core_rss_bytes > 0
                && limit_for_threshold_mb > 0
                && core_rss_bytes >= u64::from(limit_for_threshold_mb) * 1024 * 1024 * 80 / 100;
            let rss_over_sys = if !rss_over_configured && core_rss_bytes >= 24 * 1024 * 1024 {
                let sys = Box::pin(crate::sys_info::collect_system_info()).await;
                sys.mem_total_bytes > 0 && sys.mem_used_bytes * 100 >= sys.mem_total_bytes * 85
            } else {
                false
            };
            let rss_over_limit = rss_over_configured || rss_over_sys;
            if pressure_level == "critical"
                || (pressure_level == "elevated"
                    && (dns_cache_entries > 4096 || fakeip_v4_used > 3000))
                || rss_over_limit
            {
                let allow = core
                    .watchdog
                    .lock()
                    .await
                    .cooldown_ready("l1_memory_trim", now, 60);
                if allow
                    && Box::pin(core.clash_request("POST", "/tachyon/memory/trim", Some("{}")))
                        .await
                        .is_ok()
                {
                    action_taken = Some("L1_memory_trim");
                    let msg = format_memory_trim_event_message(
                        pressure_level,
                        core_rss_bytes,
                        memory_limit_mb,
                        limit_for_threshold_mb,
                    );
                    core.state
                        .live
                        .write()
                        .await
                        .push_event("info", "watchdog", &msg);
                }
            }

            if crate::platform::firewall_kind() == crate::platform::FirewallKind::Iptables {
                let proxy_mode = core.state.data.read().await.settings.proxy_mode.clone();
                let fw_ok = net_stack::check_nft_table_active_for_mode(&proxy_mode).await;
                if !fw_ok {
                    let allow =
                        core.watchdog
                            .lock()
                            .await
                            .cooldown_ready("l1_iptables_reconcile", now, 15);
                    if allow {
                        let store_snapshot = Box::new(core.state.data.read().await.clone());
                        if Box::pin(net_stack::reconcile_network_stack(&store_snapshot))
                            .await
                            .is_ok()
                        {
                            let restored =
                                net_stack::check_nft_table_active_for_mode(&proxy_mode).await;
                            core.state.live.write().await.nft_table_active = restored;
                            action_taken = Some("L1_iptables_reconcile");
                        }
                    }
                }
            }

            if !dns_healthy {
                let last_flush = core.watchdog.lock().await.last_dns_flush_ts;
                let has_lkg = core.state.lkg_path.exists();
                let self_heal_active = matches!(
                    self_heal_mode,
                    crate::self_heal::SelfHealMode::SafeAuto
                        | crate::self_heal::SelfHealMode::FullAuto
                );
                match plan_watchdog_dns_action(
                    self_heal_active,
                    self_heal_mode,
                    now,
                    last_flush,
                    pre.dns_fail_streak,
                    lkg_observing,
                    reload_in_progress,
                    has_lkg,
                ) {
                    WatchdogDnsAction::Flush => {
                        let allow =
                            core.watchdog
                                .lock()
                                .await
                                .cooldown_ready("l1_dns_flush", now, 30);
                        if allow {
                            core.watchdog.lock().await.last_dns_flush_ts = now;
                            let _ = boxed_capture_blackbox(core, "dns_unhealthy").await;
                            if Box::pin(core.flush_core_dns("all")).await.is_ok() {
                                action_taken = Some("L1_dns_flush");
                                core.state.live.write().await.push_event(
                                    "info",
                                    "watchdog",
                                    &format!(
                                        "DNS probe failed at {} (streak={}, {}ms): flushed DNS cache before escalation",
                                        pre.dns_target, pre.dns_fail_streak, pre.dns_probe_ms
                                    ),
                                );
                            }
                        }
                    }
                    WatchdogDnsAction::L4Rollback => {
                        let allow = core.watchdog.lock().await.cooldown_ready(
                            "l4_dns_lkg_rollback",
                            now,
                            300,
                        );
                        if allow {
                            let rb_res = boxed_rollback_lkg(
                                core,
                                &format!(
                                    "Автооткат watchdog к LKG после устойчивого сбоя DNS ({}, streak={}, {}ms)",
                                    pre.dns_target, pre.dns_fail_streak, pre.dns_probe_ms
                                ),
                            )
                            .await;
                            if let Some(act) = l4_dns_rollback_action(&rb_res) {
                                action_taken = Some(act);
                                core.state.live.write().await.push_event(
                                    "warn",
                                    "watchdog",
                                    &format!(
                                        "Пользовательская конфигурация откачена к LKG из-за устойчивого сбоя DNS ({}, streak={}, {}ms)",
                                        pre.dns_target, pre.dns_fail_streak, pre.dns_probe_ms
                                    ),
                                );
                            }
                        }
                    }
                    WatchdogDnsAction::L3Restart => {
                        let allow = core.watchdog.lock().await.cooldown_ready(
                            "l3_dns_core_restart",
                            now,
                            180,
                        );
                        if allow {
                            let tripped = core.watchdog.lock().await.record_restart(now);
                            if tripped && has_lkg {
                                let (act, lbl) = attempt_l4_lkg_rollback_with(
                                    core,
                                    now,
                                    desired_digest_snapshot,
                                    |c| {
                                        boxed_capture_blackbox(
                                            c,
                                            "dns_circuit_breaker_lkg_rollback",
                                        )
                                    },
                                    |c| {
                                        boxed_rollback_lkg(
                                            c,
                                            "Автооткат watchdog: частые перезапуски из-за сбоя DNS",
                                        )
                                    },
                                )
                                .await;
                                action_taken = act;
                                if let Some(new_lbl) = lbl {
                                    wd_state_label = new_lbl;
                                }
                            } else if !tripped && boxed_core_start(core).await.is_ok() {
                                core.watchdog.lock().await.record_reconnect(now);
                                action_taken = Some("L3_dns_core_restart");
                                core.state.live.write().await.push_event(
                                    "warn",
                                    "watchdog",
                                    &format!(
                                        "Core restarted after sustained DNS probe failure at {} (streak={}, {}ms)",
                                        pre.dns_target, pre.dns_fail_streak, pre.dns_probe_ms
                                    ),
                                );
                            }
                        }
                    }
                    WatchdogDnsAction::Wait => {}
                }
            }
        }

        #[cfg(feature = "monitoring-full")]
        {
            let _ = Box::pin(crate::temp_overrides::process_watchdog_sweep(core, now)).await;
        }

        if let Some(action) = action_taken {
            {
                let mut wd = core.watchdog.lock().await;
                wd.last_escalation = action.to_string();
                wd.last_escalation_ts = now;
            }
            let mut live = core.state.live.write().await;
            live.watchdog_state = wd_state_label;
            live.watchdog_last_action = action.to_string();
            live.watchdog_last_action_ts = now;
            live.push_event(
                "warn",
                "watchdog",
                &format!("Watchdog action executed: {action}"),
            );
        } else if wd_state_label == "lkg_rollback_failed" {
            core.state.live.write().await.watchdog_state = wd_state_label;
        }
        action_taken.is_some()
    })
}

#[cfg(feature = "monitoring-full")]
struct WatchdogInputsFull {
    desired_digest: String,
    enable_watchdog: bool,
    core_config_path: String,
    dns_target: SocketAddr,
    memory_limit_mb: u32,
    sh_mode: crate::service_health::ServiceHealthMode,
    ap_enabled: bool,
    proxy_mode: String,
    sh_snap: Option<Arc<crate::service_health::ServiceHealthStoreSnap>>,
    prev_wan_healthy: bool,
    prev_dns_healthy: bool,
    wan6_available: bool,
    wan_probe_hosts: Vec<String>,
    doh_blocked: bool,
}

#[cfg(feature = "monitoring-full")]
struct MonitoringPollsFull {
    core_pid: Option<u32>,
    core_uptime_secs: u64,
    firewall_ok: bool,
    prev_anomalies_count: usize,
    prev_flight_failures: usize,
    wan_ok: bool,
    wan_ms: u64,
    dns_probe_ok: bool,
    dns_ms: u64,
    health_val: Option<Value>,
    anomalies_res: anyhow::Result<Value>,
    flight_res: anyhow::Result<Value>,
    failover_val: Option<Value>,
    applied_digest: String,
    reload_in_progress: bool,
    config_drift: bool,
    passive_fault: bool,
    probe_plan: crate::adaptive_probes::ProbeTickPlan,
}

#[cfg(feature = "monitoring-full")]
struct MonitoringEvalFull {
    anomalies_count: usize,
    recent_flight_failures: usize,
    wan_healthy: bool,
    dns_healthy: bool,
    core_hyst_healthy: bool,
    wan_streak: u32,
    dns_streak: u32,
    core_streak: u32,
    restarts_10m: u32,
    firewall_ok: bool,
    sh_summary: crate::service_health::ServiceHealthSummary,
    ap_stats: crate::adaptive_probes::AdaptiveProbeStats,
    recommendations: Vec<crate::service_health::AssistRecommendation>,
    ap_probe_targets: Vec<crate::adaptive_probes::ProbeTarget>,
}

#[cfg(feature = "monitoring-full")]
#[inline(never)]
fn load_watchdog_tick_inputs_full_boxed<'a>(
    core: &'a CoreManager,
    core_alive: bool,
    store_gen: u64,
    wan6_available: bool,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Box<WatchdogInputsFull>> + Send + 'a>> {
    Box::pin(async move {
        let (cached_digest_opt, cached_sh_opt, prev_wan_healthy, prev_dns_healthy) = {
            let wd = core.watchdog.lock().await;
            let sh_hit = (wd.monitoring.cached_sh_store_generation == store_gen)
                .then(|| wd.monitoring.cached_sh_snap.clone())
                .flatten();
            (
                wd.cached_digest_if_valid(store_gen, wan6_available),
                sh_hit,
                wd.wan.healthy,
                wd.dns.healthy,
            )
        };
        let (
            desired_digest,
            enable_watchdog,
            core_config_path,
            dns_target,
            memory_limit_mb,
            recomputed,
            sh_mode,
            ap_enabled,
            proxy_mode,
            sh_snap,
            sh_rebuilt,
            wan_probe_hosts,
            doh_blocked,
        ) = {
            let store_guard = core.state.data.read().await;
            let enable = store_guard.settings.enable_watchdog;
            let (digest, did_recompute) = if core_alive && enable {
                if let Some(hit) = cached_digest_opt {
                    (hit, false)
                } else {
                    (
                        compute_desired_digest_with_wan6(&store_guard, wan6_available),
                        true,
                    )
                }
            } else {
                (String::new(), false)
            };
            let target = watchdog_dns_probe_target_for(
                crate::platform::detect_platform(),
                &store_guard.settings,
            );
            let sh_mode = crate::service_health::ServiceHealthMode::parse(
                &store_guard.settings.service_health_mode,
            );
            let ap_enabled = store_guard.settings.adaptive_probes_enabled;
            let proxy_mode = store_guard.settings.proxy_mode.clone();
            let doh_blocked = store_guard.settings.block_doh
                || crate::store::effective_dns_intercept_all(&store_guard);
            let (snap_opt, rebuilt) = if sh_mode != crate::service_health::ServiceHealthMode::Off {
                if let Some(hit) = cached_sh_opt {
                    (Some(hit), false)
                } else {
                    (
                        Some(Arc::new(
                            crate::service_health::ServiceHealthStoreSnap::from_store(&store_guard),
                        )),
                        true,
                    )
                }
            } else {
                (None, false)
            };
            (
                digest,
                enable,
                CoreManager::effective_core_config_path_for(&core.state, &store_guard.settings)
                    .to_string_lossy()
                    .into_owned(),
                target,
                store_guard.settings.memory_limit_mb,
                did_recompute,
                sh_mode,
                ap_enabled,
                proxy_mode,
                snap_opt,
                rebuilt,
                store_guard.settings.wan_failover_probe_hosts.clone(),
                doh_blocked,
            )
        };
        if (recomputed && !desired_digest.is_empty()) || sh_rebuilt {
            let mut wd = core.watchdog.lock().await;
            if recomputed && !desired_digest.is_empty() {
                wd.cached_store_generation = store_gen;
                wd.cached_wan6_available = wan6_available;
                wd.cached_desired_digest = desired_digest.clone();
            }
            if sh_rebuilt {
                wd.monitoring.cached_sh_store_generation = store_gen;
                wd.monitoring.cached_sh_snap = sh_snap.clone();
            }
        }
        Box::new(WatchdogInputsFull {
            desired_digest,
            enable_watchdog,
            core_config_path,
            dns_target,
            memory_limit_mb,
            sh_mode,
            ap_enabled,
            proxy_mode,
            sh_snap,
            prev_wan_healthy,
            prev_dns_healthy,
            wan6_available,
            wan_probe_hosts,
            doh_blocked,
        })
    })
}

#[cfg(feature = "monitoring-full")]
#[inline(never)]
fn gather_monitoring_polls_full_boxed<'a>(
    core: &'a CoreManager,
    core_alive: bool,
    desired_digest: &'a str,
    core_config_path: &'a str,
    inputs: &'a WatchdogInputsFull,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Box<MonitoringPollsFull>> + Send + 'a>> {
    Box::pin(async move {
        let now = unix_now_secs();
        let (
            core_pid,
            core_uptime_secs,
            nft_table_active,
            prev_wan_ms,
            prev_dns_ms,
            prev_anomalies_count,
            prev_flight_failures,
        ) = {
            let live = core.state.live.read().await;
            (
                live.core_pid,
                live.core_uptime_secs,
                live.nft_table_active,
                live.wan_probe_ms,
                live.dns_probe_ms,
                live.anomalies_count,
                live.recent_flight_failures,
            )
        };
        let firewall_ok = !should_reconcile_firewall_chains(
            crate::platform::firewall_kind(),
            &inputs.proxy_mode,
            nft_table_active,
        );
        let health_res = if core_alive {
            Box::pin(core.get_core_health()).await
        } else {
            Err(anyhow::anyhow!("core stopped"))
        };
        let health_val = health_res.ok();
        let applied_digest = health_val
            .as_ref()
            .and_then(|h| h.pointer("/config_state/digest"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let config_ready = health_val
            .as_ref()
            .and_then(|h| h.pointer("/config_state/ready"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let reload_in_progress = match core.reload_lock.try_lock() {
            Ok(guard) => {
                drop(guard);
                false
            }
            Err(_) => true,
        };
        let need_disk_digest = core_alive
            && config_ready
            && !reload_in_progress
            && !desired_digest.is_empty()
            && !applied_digest.is_empty()
            && desired_digest != applied_digest;
        let disk_digest = if need_disk_digest {
            read_disk_config_digest(core_config_path)
        } else {
            None
        };
        let is_yaml_cfg = crate::store::is_yaml_store_path(Path::new(core_config_path));
        let cold_yaml_calibration = if reload_in_progress {
            None
        } else {
            Box::pin(compute_cold_yaml_calibration(
                core,
                need_disk_digest,
                disk_digest.is_some(),
                is_yaml_cfg,
                inputs.wan6_available,
            ))
            .await
        };
        let (config_drift, passive_fault, probe_plan) = {
            let mut wd = core.watchdog.lock().await;
            let cfg_drift = if reload_in_progress {
                false
            } else {
                if let Some(yaml_desired) = cold_yaml_calibration {
                    calibrate_cold_yaml_watchdog_if_needed(
                        &mut wd,
                        is_yaml_cfg,
                        desired_digest,
                        disk_digest.as_deref(),
                        || yaml_desired,
                    );
                }
                detect_config_drift(
                    &mut wd,
                    core_alive,
                    config_ready,
                    desired_digest,
                    &applied_digest,
                    disk_digest.as_deref(),
                )
            };
            let pf = if inputs.ap_enabled {
                wd.monitoring.adaptive_probes.detect_passive_fault(
                    core_pid,
                    health_val.as_ref(),
                    cfg_drift,
                    !firewall_ok,
                )
            } else {
                false
            };
            let plan = wd.monitoring.adaptive_probes.plan_tick(
                now,
                inputs.ap_enabled,
                pf,
                inputs.prev_wan_healthy,
                inputs.prev_dns_healthy,
                core_alive,
            );
            (cfg_drift, pf, plan)
        };
        let mut poll_out = gather_adaptive_polls_boxed(
            core,
            AdaptivePollReq {
                core_alive,
                dns_target: inputs.dns_target,
                prev_wan_healthy: inputs.prev_wan_healthy,
                prev_wan_ms,
                prev_dns_healthy: inputs.prev_dns_healthy,
                prev_dns_ms,
                sh_active: inputs.sh_mode != crate::service_health::ServiceHealthMode::Off,
                wan_probe_hosts: &inputs.wan_probe_hosts,
                doh_blocked: inputs.doh_blocked,
            },
            &probe_plan,
        )
        .await;
        Box::new(MonitoringPollsFull {
            core_pid,
            core_uptime_secs,
            firewall_ok,
            prev_anomalies_count,
            prev_flight_failures,
            wan_ok: poll_out.wan_ok,
            wan_ms: poll_out.wan_ms,
            dns_probe_ok: poll_out.dns_ok,
            dns_ms: poll_out.dns_ms,
            health_val,
            anomalies_res: std::mem::replace(
                &mut poll_out.anomalies_res,
                Err(anyhow::anyhow!("moved")),
            ),
            flight_res: std::mem::replace(&mut poll_out.flight_res, Err(anyhow::anyhow!("moved"))),
            failover_val: poll_out.failover_val.take(),
            applied_digest,
            reload_in_progress,
            config_drift,
            passive_fault,
            probe_plan,
        })
    })
}

#[cfg(feature = "monitoring-full")]
#[inline(never)]
fn eval_monitoring_full_locked(
    wd: &mut WatchdogState,
    now: i64,
    core_alive: bool,
    manual_stop: bool,
    inputs: &WatchdogInputsFull,
    polls: Box<MonitoringPollsFull>,
    health_val: Option<&Value>,
) -> Box<MonitoringEvalFull> {
    if core_alive {
        wd.last_failed_lkg_rollback_key = None;
    }
    let anomalies_val = polls.anomalies_res.as_ref().ok();
    let flight_val = polls.flight_res.as_ref().ok();
    let anomalies_count = if polls.probe_plan.run_deep_core_polls || !core_alive {
        anomalies_val
            .and_then(|a| a.get("count").and_then(Value::as_u64))
            .unwrap_or(0) as usize
    } else {
        polls.prev_anomalies_count
    };
    let recent_flight_failures = if polls.probe_plan.run_deep_core_polls || !core_alive {
        flight_val
            .and_then(|f| f.get("count").and_then(Value::as_u64))
            .unwrap_or(0) as usize
    } else {
        polls.prev_flight_failures
    };
    let w = if polls.probe_plan.run_wan_dns_probes {
        wd.wan.record(polls.wan_ok)
    } else {
        wd.wan.healthy
    };
    let d = if !core_alive {
        wd.dns.record(manual_stop)
    } else if polls.probe_plan.run_wan_dns_probes {
        wd.dns.record(polls.dns_probe_ok)
    } else {
        wd.dns.healthy
    };
    let c = wd.core.record(core_alive || manual_stop);
    let r10 = wd.restarts_in_window(now);
    wd.monitoring
        .adaptive_probes
        .update_failover_backup_state(polls.failover_val.as_ref());
    wd.monitoring.adaptive_probes.record_probe_outcome(
        now,
        w,
        d,
        polls.passive_fault,
        polls.probe_plan.run_wan_dns_probes,
        polls.probe_plan.run_deep_core_polls,
    );
    let sh_eval = if let Some(ref snap) = inputs.sh_snap {
        wd.monitoring
            .service_health
            .evaluate(crate::service_health::ServiceHealthInput {
                now,
                mode: inputs.sh_mode,
                settings: &snap.settings,
                sections: &snap.sections,
                core_running: core_alive,
                core_pid: polls.core_pid,
                core_uptime_secs: polls.core_uptime_secs,
                wan_healthy: w,
                dns_healthy: d,
                firewall_ok: polls.firewall_ok,
                health_val,
                anomalies_val,
                flight_val,
                failover_val: polls.failover_val.as_ref(),
            })
    } else {
        wd.monitoring.service_health.evaluate_off(
            now,
            w,
            d,
            polls.firewall_ok,
            polls.core_pid,
            polls.core_uptime_secs,
        )
    };
    let ap_probe_targets = if inputs.ap_enabled
        && core_alive
        && (polls.probe_plan.run_priority_restore_probes
            || polls.probe_plan.run_outbound_probes
            || !w)
    {
        let candidates = crate::adaptive_probes::collect_probe_candidates(
            polls.failover_val.as_ref(),
            &sh_eval.summary,
            polls.probe_plan.run_outbound_probes && polls.probe_plan.run_deep_core_polls,
        );
        wd.monitoring
            .adaptive_probes
            .select_bounded_targets(now, w, &candidates)
    } else {
        Vec::new()
    };
    let ap_stats =
        wd.monitoring
            .adaptive_probes
            .stats(inputs.ap_enabled, w, inputs.sh_mode.as_str());
    Box::new(MonitoringEvalFull {
        anomalies_count,
        recent_flight_failures,
        wan_healthy: w,
        dns_healthy: d,
        core_hyst_healthy: c,
        wan_streak: wd.wan.fail_streak,
        dns_streak: wd.dns.fail_streak,
        core_streak: wd.core.fail_streak,
        restarts_10m: r10,
        firewall_ok: polls.firewall_ok,
        sh_summary: sh_eval.summary,
        ap_stats,
        recommendations: sh_eval.recommendations,
        ap_probe_targets,
    })
}

#[cfg(feature = "monitoring-full")]
#[inline(never)]
fn finalize_monitoring_full_boxed<'a>(
    core: &'a CoreManager,
    now: i64,
    dns_healthy: bool,
    pre: &'a WatchdogPreL0,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
    Box::pin(async move {
        if dns_healthy && pre.firewall_ok && !pre.recommendations.is_empty() {
            execute_service_health_assist_boxed(core, now, &pre.recommendations).await;
        }
        if !pre.ap_probe_targets.is_empty() {
            execute_adaptive_outbound_probes_boxed(
                core,
                now,
                dns_healthy && pre.firewall_ok,
                &pre.ap_probe_targets,
            )
            .await;
        }
    })
}

#[cfg(feature = "monitoring-full")]
struct AdaptivePollReq<'a> {
    core_alive: bool,
    dns_target: SocketAddr,
    prev_wan_healthy: bool,
    prev_wan_ms: u64,
    prev_dns_healthy: bool,
    prev_dns_ms: u64,
    sh_active: bool,
    wan_probe_hosts: &'a [String],
    doh_blocked: bool,
}

#[cfg(feature = "monitoring-full")]
struct AdaptivePollOutcome {
    wan_ok: bool,
    wan_ms: u64,
    dns_ok: bool,
    dns_ms: u64,
    anomalies_res: anyhow::Result<Value>,
    flight_res: anyhow::Result<Value>,
    failover_val: Option<Value>,
}

#[cfg(feature = "monitoring-full")]
#[inline(never)]
fn gather_adaptive_polls_boxed<'a>(
    core: &'a CoreManager,
    req: AdaptivePollReq<'a>,
    plan: &'a crate::adaptive_probes::ProbeTickPlan,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Box<AdaptivePollOutcome>> + Send + 'a>> {
    Box::pin(async move {
        let wan_targets = resolve_wan_probe_targets(req.wan_probe_hosts, req.doh_blocked);
        let wan_fut = Box::pin(async {
            if plan.run_wan_dns_probes {
                Box::pin(probe_wan_health(&wan_targets)).await
            } else {
                (req.prev_wan_healthy, req.prev_wan_ms)
            }
        });
        let dns_fut = Box::pin(async {
            if plan.run_wan_dns_probes {
                Box::pin(probe_local_dns_health_multi(
                    req.dns_target,
                    &["connectivitycheck.gstatic.com", "ya.ru"],
                ))
                .await
            } else {
                (req.prev_dns_healthy, req.prev_dns_ms)
            }
        });
        let anom_fut = Box::pin(async {
            if req.core_alive && plan.run_deep_core_polls {
                Box::pin(core.get_core_anomalies()).await
            } else {
                Err(anyhow::anyhow!("skipped"))
            }
        });
        let flight_fut = Box::pin(async {
            if req.core_alive && plan.run_deep_core_polls {
                Box::pin(core.get_core_flight_filtered(true, None, 20)).await
            } else {
                Err(anyhow::anyhow!("skipped"))
            }
        });
        let failover_fut = Box::pin(async {
            let need_failover = req.core_alive
                && (plan.run_deep_core_polls
                    || plan.run_priority_restore_probes
                    || (req.sh_active && plan.run_wan_dns_probes));
            if need_failover {
                Some(Box::pin(core.get_core_failover()).await)
            } else {
                None
            }
        });
        let ((wan_ok, wan_ms), (dns_ok, dns_ms), anomalies_res, flight_res, failover_val) =
            tokio::join!(wan_fut, dns_fut, anom_fut, flight_fut, failover_fut);
        Box::new(AdaptivePollOutcome {
            wan_ok,
            wan_ms,
            dns_ok,
            dns_ms,
            anomalies_res,
            flight_res,
            failover_val,
        })
    })
}

#[cfg(feature = "monitoring-full")]
#[inline(never)]
fn execute_service_health_assist_boxed<'a>(
    core: &'a CoreManager,
    now: i64,
    recommendations: &'a [crate::service_health::AssistRecommendation],
) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
    Box::pin(async move {
        use crate::service_health::AssistRecommendation;

        let proxies_resp = Box::pin(core.clash_request("GET", "/proxies", None))
            .await
            .ok();
        let proxies_map = proxies_resp
            .as_ref()
            .and_then(|v| v.get("proxies"))
            .and_then(Value::as_object);

        for rec in recommendations {
            match rec {
                AssistRecommendation::ResetStalledLeaf {
                    section_id,
                    selector_tag,
                    failed_leaf,
                    cause,
                } => {
                    if Box::pin(core.reset_core_outbound(failed_leaf, true, Some(10_000)))
                        .await
                        .is_ok()
                    {
                        let action_str = format!("reset_stalled_leaf:{section_id}:{failed_leaf}");
                        let mut wd = core.watchdog.lock().await;
                        wd.monitoring.service_health.record_assist_executed(
                            now,
                            section_id,
                            &action_str,
                        );
                        drop(wd);
                        let mut live = core.state.live.write().await;
                        live.push_event(
                            "info",
                            "service_health",
                            &format!(
                                "Reset stalled sockets on '{failed_leaf}' in '{selector_tag}' ({cause})"
                            ),
                        );
                    }
                }
                AssistRecommendation::RecoverSectionSelector {
                    section_id,
                    selector_tag,
                    failed_leaf,
                    cause,
                } => {
                    let _ =
                        Box::pin(core.reset_core_outbound(failed_leaf, true, Some(10_000))).await;
                    let auto_bal = format!("bal-{section_id}-auto-failover");
                    let mut target_choice: Option<String> = None;
                    if let Some(map) = proxies_map
                        && let Some(all_arr) = map
                            .get(selector_tag)
                            .and_then(|e| e.get("all"))
                            .and_then(Value::as_array)
                    {
                        let members: Vec<&str> = all_arr.iter().filter_map(Value::as_str).collect();
                        if members.contains(&auto_bal.as_str()) {
                            target_choice = Some(auto_bal);
                        } else {
                            for cand in members {
                                if cand == failed_leaf
                                    || cand == selector_tag
                                    || cand.eq_ignore_ascii_case("direct")
                                    || cand.eq_ignore_ascii_case("block")
                                {
                                    continue;
                                }
                                if Box::pin(core.probe_single_node_e2e_delay(cand)).await > 0 {
                                    target_choice = Some(cand.to_string());
                                    break;
                                }
                            }
                        }
                    }
                    if let Some(choice) = target_choice {
                        let encoded = crate::store::url_encode_component(selector_tag);
                        let payload = json!({ "name": choice }).to_string();
                        if Box::pin(core.clash_request(
                            "PUT",
                            &format!("/proxies/{encoded}"),
                            Some(&payload),
                        ))
                        .await
                        .is_ok()
                        {
                            let action_str =
                                format!("recover_selector:{section_id}:{failed_leaf}->{choice}");
                            let mut wd = core.watchdog.lock().await;
                            wd.monitoring.service_health.record_assist_executed(
                                now,
                                section_id,
                                &action_str,
                            );
                            drop(wd);
                            let mut live = core.state.live.write().await;
                            live.push_event(
                                "info",
                                "service_health",
                                &format!(
                                    "Recovered selector '{selector_tag}' from '{failed_leaf}' to '{choice}' ({cause})"
                                ),
                            );
                        }
                    }
                }
            }
        }
    })
}

#[cfg_attr(not(feature = "monitoring-full"), allow(dead_code))]
fn resolve_priority_group_testing_url(
    d: &crate::store::RouterStoreData,
    group_tag: &str,
) -> Option<String> {
    let rest = group_tag.strip_prefix("bal-")?;
    // Match longest section id first so hyphenated ids never collide with shorter prefixes.
    let mut matching_sections: Vec<&crate::store::RoutingSection> = d
        .sections
        .iter()
        .filter(|sec| !sec.id.is_empty() && rest.starts_with(&format!("{}-", sec.id)))
        .collect();
    matching_sections.sort_by_key(|sec| std::cmp::Reverse(sec.id.len()));

    for sec in matching_sections {
        let bal_id = &rest[sec.id.len() + 1..];
        if let Some(bal) = d.balancers.iter().find(|b| b.id == bal_id) {
            let bal_url = bal.testing_url.trim();
            if !bal_url.is_empty() {
                return Some(bal_url.to_string());
            }
            let sec_url = sec.section_health_url.trim();
            if !sec_url.is_empty() {
                return Some(sec_url.to_string());
            }
            return None;
        }
        if sec.balancer_refs.iter().any(|r| r == bal_id) {
            let sec_url = sec.section_health_url.trim();
            if !sec_url.is_empty() {
                return Some(sec_url.to_string());
            }
        }
    }
    None
}

#[cfg(feature = "monitoring-full")]
#[inline(never)]
fn execute_adaptive_outbound_probes_boxed<'a>(
    core: &'a CoreManager,
    now: i64,
    allow_priority_restore: bool,
    targets: &'a [crate::adaptive_probes::ProbeTarget],
) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
    Box::pin(async move {
        for target in targets {
            if let Some(group_tag) = target.restore_group.as_deref() {
                if !allow_priority_restore {
                    continue;
                }
                let group_url = {
                    let d = core.state.data.read().await;
                    resolve_priority_group_testing_url(&d, group_tag)
                };
                let e2e_ms = Box::pin(
                    core.probe_single_node_e2e_delay_with_url(&target.tag, group_url.as_deref()),
                )
                .await;
                let should_restore = {
                    let mut wd = core.watchdog.lock().await;
                    wd.monitoring
                        .adaptive_probes
                        .record_restore_probe_and_confirm(
                            now,
                            group_tag,
                            e2e_ms,
                            target.quarantine_rem_s,
                        )
                };
                if should_restore {
                    let _ = Box::pin(core.restore_core_failover(group_tag)).await;
                    let mut live = core.state.live.write().await;
                    live.push_event(
                        "info",
                        "adaptive_probes",
                        &format!(
                            "Confirmed E2E recovery of primary '{}' (rtt={}ms); restored Priority failover group '{}'",
                            target.tag, e2e_ms, group_tag
                        ),
                    );
                }
            } else {
                let _ = Box::pin(core.probe_single_node_rtt(&target.tag)).await;
            }
        }
    })
}

#[inline(never)]
pub fn check_and_repair_nft_drift_boxed<'a>(
    state: &'a Arc<AppState>,
    watchdog_on: bool,
    core_alive: bool,
    proxy_mode: &'a str,
    nft_ok: bool,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
    Box::pin(check_and_repair_nft_drift(
        state,
        watchdog_on,
        core_alive,
        proxy_mode,
        nft_ok,
    ))
}

/// Decide whether firewall chain drift repair should run for the given backend and proxy mode.
/// On `FirewallKind::Iptables` (Entware/Keenetic/Merlin/Padavan), firmware events can flush
/// iptables chains in any proxy mode (`tproxy`, `tun`, `redirect`), whereas OpenWrt nftables
/// table drift repair specifically guards `tproxy`.
pub fn should_reconcile_firewall_chains(
    fw_kind: crate::platform::FirewallKind,
    proxy_mode: &str,
    chains_active: bool,
) -> bool {
    if chains_active {
        return false;
    }
    match fw_kind {
        crate::platform::FirewallKind::Iptables => true,
        crate::platform::FirewallKind::Nftables => matches!(proxy_mode, "tproxy" | "ebpf"),
    }
}

/// Apply nftables/iptables network stack safely if missing while `tachyon-core` is alive,
/// or keep the fail-closed kill-switch shut when `tachyon-core` is absent.
pub async fn check_and_repair_nft_drift(
    state: &Arc<AppState>,
    watchdog_on: bool,
    core_alive: bool,
    proxy_mode: &str,
    nft_ok: bool,
) {
    if !watchdog_on {
        return;
    }
    if !core_alive {
        let store_snapshot = Box::new(state.data.read().await.clone());
        let _ = net_stack::hold_kill_switch(&store_snapshot).await;
        return;
    }
    let fw_kind = crate::platform::firewall_kind();
    if should_reconcile_firewall_chains(fw_kind, proxy_mode, nft_ok) {
        let store_snapshot = Box::new(state.data.read().await.clone());
        let reconcile_res = Box::pin(net_stack::reconcile_network_stack(&store_snapshot)).await;
        let restored = net_stack::check_nft_table_active_for_mode(proxy_mode).await;
        let mut live = state.live.write().await;
        live.nft_table_active = restored;
        match (reconcile_res, restored) {
            (Ok(()), true) => {
                let msg = match fw_kind {
                    crate::platform::FirewallKind::Iptables => {
                        "Repaired iptables firewall chains after external reset"
                    }
                    crate::platform::FirewallKind::Nftables => "Repaired inet TachyonTable drift",
                };
                live.push_event("warn", "reconciler", msg);
            }
            (Err(err), _) => {
                let msg = match fw_kind {
                    crate::platform::FirewallKind::Iptables => {
                        format!("Failed to repair iptables firewall chains: {err:#}")
                    }
                    crate::platform::FirewallKind::Nftables => {
                        format!("Failed to repair inet TachyonTable drift: {err:#}")
                    }
                };
                live.push_event("error", "reconciler", &msg);
            }
            (Ok(()), false) => {
                let msg = match fw_kind {
                    crate::platform::FirewallKind::Iptables => {
                        "iptables firewall chains still inactive after reconcile".to_string()
                    }
                    crate::platform::FirewallKind::Nftables => {
                        let diag = net_stack::diagnose_nft_tproxy_inactive_reason(proxy_mode).await;
                        format!("inet TachyonTable still inactive after reconcile ({diag})")
                    }
                };
                live.push_event("error", "reconciler", &msg);
            }
        }
    }
}

fn should_trigger_drift_reload(config_drift: bool, safe_minimal_active: bool) -> bool {
    config_drift && !safe_minimal_active
}

pub(crate) fn format_memory_trim_event_message(
    pressure_level: &str,
    core_rss_bytes: u64,
    configured_limit_mb: u32,
    effective_limit_mb: u32,
) -> String {
    let rss_mb = core_rss_bytes / (1024 * 1024);
    if configured_limit_mb == 0 && effective_limit_mb > 0 {
        format!(
            "Сжатие памяти ядра (pressure={pressure_level}, core_rss={rss_mb} МБ, limit={effective_limit_mb} МБ авто)"
        )
    } else {
        format!(
            "Сжатие памяти ядра (pressure={pressure_level}, core_rss={rss_mb} МБ, limit={effective_limit_mb} МБ)"
        )
    }
}

pub(crate) fn should_allow_drift_reload(
    wd: &mut WatchdogState,
    desired_digest: &str,
    applied_digest: &str,
    now: i64,
) -> bool {
    if desired_digest.is_empty() || wd.last_drift_reload_desired_digest == desired_digest {
        return false;
    }
    let drift_key = (desired_digest.to_string(), applied_digest.to_string());
    if wd.last_drift_reload_key.as_ref() == Some(&drift_key) {
        return false;
    }
    let backoff_secs = 300i64.saturating_mul(1i64 << wd.drift_reload_streak.min(2));
    wd.cooldown_ready("l2_config_drift_reload", now, backoff_secs)
}

pub(crate) fn mark_drift_reload_executed(
    wd: &mut WatchdogState,
    desired_digest: &str,
    applied_digest: &str,
) {
    wd.last_drift_reload_key = Some((desired_digest.to_string(), applied_digest.to_string()));
    wd.last_drift_reload_desired_digest = desired_digest.to_string();
    wd.drift_reload_streak = wd.drift_reload_streak.saturating_add(1);
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultRouteEntry {
    pub dev: String,
    pub via: Option<String>,
    pub metric: u32,
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WanIfaceStatus {
    pub up: bool,
    pub device: Option<String>,
    pub gateway: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WanIfaceRuntime {
    pub logical_iface: String,
    pub device: String,
    pub gateway: Option<String>,
    pub link_up: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct WanFailoverState {
    pub enabled: bool,
    pub active_wan: String,
    pub active_interface: String,
    pub primary_interface: String,
    pub backup_interface: String,
    pub primary_up: bool,
    pub backup_up: bool,
    pub fail_count: u32,
    pub ok_count: u32,
    pub last_check_ts: i64,
    pub last_switch_ts: i64,
    pub last_switch_reason: String,
}

impl Default for WanFailoverState {
    fn default() -> Self {
        Self {
            enabled: false,
            active_wan: "primary".to_string(),
            active_interface: "wan".to_string(),
            primary_interface: "wan".to_string(),
            backup_interface: "wan2".to_string(),
            primary_up: false,
            backup_up: false,
            fail_count: 0,
            ok_count: 0,
            last_check_ts: 0,
            last_switch_ts: 0,
            last_switch_reason: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WanFailoverSwitch {
    ToBackup {
        from: String,
        to: String,
        reason: String,
    },
    ToPrimary {
        from: String,
        to: String,
        reason: String,
    },
}

fn wan_failover_state_path() -> PathBuf {
    crate::store::runtime_state_dir().join("wan_failover_state.json")
}

fn load_wan_failover_state_for_settings(
    settings: &crate::store::GlobalSettings,
) -> WanFailoverState {
    let primary = normalized_wan_iface_name(&settings.wan_failover_primary, "wan");
    let backup = normalized_wan_iface_name(&settings.wan_failover_backup, "wan2");
    let mut st = std::fs::read_to_string(wan_failover_state_path())
        .ok()
        .and_then(|raw| crate::store::from_json_str_via_value::<WanFailoverState>(&raw).ok())
        .unwrap_or_default();
    st.enabled = settings.wan_failover_enabled;
    st.primary_interface = primary.clone();
    st.backup_interface = backup.clone();
    if st.active_wan != "backup" {
        st.active_wan = "primary".to_string();
        st.active_interface = primary;
    } else {
        st.active_interface = backup;
    }
    st
}

fn save_wan_failover_state(st: &WanFailoverState) {
    if let Ok(bytes) = serde_json::to_vec(st) {
        let _ = crypto_gen::write_file_if_changed(wan_failover_state_path(), &bytes);
    }
}

fn normalized_wan_iface_name(raw: &str, fallback: &str) -> String {
    net_stack::sanitize_iface_name(raw).unwrap_or_else(|| fallback.to_string())
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn parse_ipv4_default_routes(stdout: &str) -> Vec<DefaultRouteEntry> {
    let mut routes = Vec::new();
    for line in stdout.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.first().copied() != Some("default") {
            continue;
        }
        let mut dev: Option<String> = None;
        let mut via: Option<String> = None;
        let mut metric: u32 = 0;
        let mut i = 1;
        while i < tokens.len() {
            match tokens[i] {
                "dev" if i + 1 < tokens.len() => {
                    dev = net_stack::sanitize_iface_name(tokens[i + 1]);
                    i += 2;
                }
                "via" if i + 1 < tokens.len() => {
                    if let Ok(ip) = tokens[i + 1].parse::<Ipv4Addr>() {
                        via = Some(ip.to_string());
                    }
                    i += 2;
                }
                "metric" if i + 1 < tokens.len() => {
                    if let Ok(m) = tokens[i + 1].parse::<u32>() {
                        metric = m;
                    }
                    i += 2;
                }
                _ => {
                    i += 1;
                }
            }
        }
        if let Some(dev_name) = dev {
            routes.push(DefaultRouteEntry {
                dev: dev_name,
                via,
                metric,
            });
        }
    }
    routes
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn parse_ubus_interface_status(json_str: &str) -> Option<WanIfaceStatus> {
    let val: Value = serde_json::from_str(json_str).ok()?;
    let up = val.get("up").and_then(Value::as_bool).unwrap_or(false);
    let device = ["l3_device", "device"]
        .into_iter()
        .find_map(|k| val.get(k).and_then(Value::as_str))
        .and_then(net_stack::sanitize_iface_name);
    let gateway = val.get("route").and_then(Value::as_array).and_then(|arr| {
        arr.iter().find_map(|r| {
            let target = r.get("target").and_then(Value::as_str)?;
            let mask = r.get("mask").and_then(Value::as_u64)?;
            if target == "0.0.0.0" && mask == 0 {
                r.get("nexthop")
                    .and_then(Value::as_str)
                    .and_then(|ip| ip.parse::<Ipv4Addr>().ok())
                    .map(|ip| ip.to_string())
            } else {
                None
            }
        })
    });
    Some(WanIfaceStatus {
        up,
        device,
        gateway,
    })
}

pub fn evaluate_wan_failover_transition(
    state: &mut WanFailoverState,
    settings: &crate::store::GlobalSettings,
    primary_probe_ok: bool,
    backup_probe_ok: bool,
    now: i64,
) -> Option<WanFailoverSwitch> {
    let primary = normalized_wan_iface_name(&settings.wan_failover_primary, "wan");
    let backup = normalized_wan_iface_name(&settings.wan_failover_backup, "wan2");
    state.primary_interface = primary.clone();
    state.backup_interface = backup.clone();
    state.primary_up = primary_probe_ok;
    state.backup_up = backup_probe_ok;
    state.last_check_ts = now;

    if !settings.wan_failover_enabled {
        state.enabled = false;
        state.fail_count = 0;
        state.ok_count = 0;
        return None;
    }

    state.enabled = true;
    let fail_threshold = settings.wan_failover_failure_threshold.max(1);
    let recovery_threshold = settings.wan_failover_recovery_threshold.max(1);

    if state.active_wan != "backup" {
        state.active_wan = "primary".to_string();
        state.active_interface = primary.clone();
        if primary_probe_ok {
            state.fail_count = 0;
            state.ok_count = 0;
            return None;
        }
        state.fail_count = state.fail_count.saturating_add(1);
        state.ok_count = 0;
        if state.fail_count >= fail_threshold && backup_probe_ok && primary != backup {
            let reason = format!(
                "Основной интерфейс {primary} недоступен ({} сбоев), переключение на резервный {backup}",
                state.fail_count
            );
            state.active_wan = "backup".to_string();
            state.active_interface = backup.clone();
            state.fail_count = 0;
            state.ok_count = 0;
            state.last_switch_ts = now;
            state.last_switch_reason = reason.clone();
            return Some(WanFailoverSwitch::ToBackup {
                from: primary,
                to: backup,
                reason,
            });
        }
        return None;
    }

    state.active_interface = backup.clone();
    if primary_probe_ok {
        state.ok_count = state.ok_count.saturating_add(1);
        state.fail_count = 0;
        if state.ok_count >= recovery_threshold {
            let reason = format!(
                "Основной интерфейс {primary} восстановился ({} проверок), возврат с резервного {backup}",
                state.ok_count
            );
            state.active_wan = "primary".to_string();
            state.active_interface = primary.clone();
            state.fail_count = 0;
            state.ok_count = 0;
            state.last_switch_ts = now;
            state.last_switch_reason = reason.clone();
            return Some(WanFailoverSwitch::ToPrimary {
                from: backup,
                to: primary,
                reason,
            });
        }
    } else {
        state.ok_count = 0;
    }
    None
}

#[cfg(any(target_os = "linux", test))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn sanitize_probe_hosts(hosts: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for raw in hosts {
        let trimmed = raw.trim();
        if !trimmed.is_empty()
            && trimmed.len() <= 253
            && !trimmed.starts_with('-')
            && trimmed
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b':')
            && !out.iter().any(|x| x == trimmed)
        {
            out.push(trimmed.to_string());
        }
    }
    if out.is_empty() {
        out = vec![
            "77.88.8.8".to_string(),
            "77.88.55.242".to_string(),
            "1.1.1.1".to_string(),
            "8.8.8.8".to_string(),
        ];
    }
    out
}

#[cfg(target_os = "linux")]
async fn resolve_wan_iface_info(iface: &str) -> WanIfaceRuntime {
    let logical = normalized_wan_iface_name(iface, "wan");
    let mut ubus_status: Option<WanIfaceStatus> = None;
    if Path::new("/sbin/ubus").exists() || Path::new("/bin/ubus").exists() {
        let obj = format!("network.interface.{logical}");
        if let Ok(Ok(out)) = tokio::time::timeout(
            Duration::from_secs(2),
            tokio::process::Command::new("ubus")
                .args(["call", &obj, "status"])
                .output(),
        )
        .await
            && out.status.success()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            ubus_status = parse_ubus_interface_status(&text);
        }
    }

    let device = ubus_status
        .as_ref()
        .and_then(|s| s.device.clone())
        .unwrap_or_else(|| logical.clone());
    let mut gateway = ubus_status.as_ref().and_then(|s| s.gateway.clone());

    if gateway.is_none()
        && let Ok(Ok(out)) = tokio::time::timeout(
            Duration::from_secs(2),
            crate::net_stack::tokio_ip_command()
                .args(["-4", "route", "show", "default", "dev", &device])
                .output(),
        )
        .await
        && out.status.success()
    {
        let routes = parse_ipv4_default_routes(&String::from_utf8_lossy(&out.stdout));
        gateway = routes.into_iter().find_map(|r| r.via);
    }

    let sys_net = Path::new("/sys/class/net").join(&device);
    let link_up = if let Some(ref st) = ubus_status {
        st.up
    } else if sys_net.exists() {
        let oper = std::fs::read_to_string(sys_net.join("operstate"))
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let carrier_ok = std::fs::read_to_string(sys_net.join("carrier"))
            .map(|c| c.trim() != "0")
            .unwrap_or(true);
        (oper == "up" || oper == "unknown") && carrier_ok
    } else {
        false
    };

    WanIfaceRuntime {
        logical_iface: logical,
        device,
        gateway,
        link_up,
    }
}

#[cfg(not(target_os = "linux"))]
async fn resolve_wan_iface_info(iface: &str) -> WanIfaceRuntime {
    let logical = normalized_wan_iface_name(iface, "wan");
    WanIfaceRuntime {
        logical_iface: logical.clone(),
        device: logical,
        gateway: None,
        link_up: false,
    }
}

#[cfg(target_os = "linux")]
async fn probe_wan_iface(info: &WanIfaceRuntime, hosts: &[String]) -> bool {
    if !info.link_up || info.device.is_empty() {
        return false;
    }
    let targets = sanitize_probe_hosts(hosts);
    let mut set = JoinSet::new();
    for host in targets {
        let dev = info.device.clone();
        set.spawn(async move {
            tokio::time::timeout(
                Duration::from_secs(3),
                tokio::process::Command::new("ping")
                    .args(["-n", "-c", "1", "-W", "2", "-I", &dev, &host])
                    .output(),
            )
            .await
            .is_ok_and(|res| res.is_ok_and(|out| out.status.success()))
        });
    }
    while let Some(res) = set.join_next().await {
        if let Ok(true) = res {
            set.abort_all();
            return true;
        }
    }
    false
}

#[cfg(not(target_os = "linux"))]
async fn probe_wan_iface(_info: &WanIfaceRuntime, _hosts: &[String]) -> bool {
    false
}

#[cfg(target_os = "linux")]
async fn apply_wan_default_route_preference(
    target: &WanIfaceRuntime,
    other: Option<&WanIfaceRuntime>,
) -> bool {
    let current_routes = tokio::time::timeout(
        Duration::from_secs(2),
        crate::net_stack::tokio_ip_command()
            .args(["-4", "route", "show", "default"])
            .output(),
    )
    .await
    .ok()
    .and_then(Result::ok)
    .filter(|o| o.status.success())
    .map(|o| parse_ipv4_default_routes(&String::from_utf8_lossy(&o.stdout)))
    .unwrap_or_default();

    let target_gw = target.gateway.clone().or_else(|| {
        current_routes
            .iter()
            .find(|r| r.dev == target.device)
            .and_then(|r| r.via.clone())
    });

    let mut args = vec![
        "-4".to_string(),
        "route".to_string(),
        "replace".to_string(),
        "default".to_string(),
    ];
    if let Some(ref gw) = target_gw {
        args.push("via".to_string());
        args.push(gw.clone());
    }
    args.push("dev".to_string());
    args.push(target.device.clone());
    args.push("metric".to_string());
    args.push("5".to_string());

    let target_ok = tokio::time::timeout(
        Duration::from_secs(2),
        crate::net_stack::tokio_ip_command().args(&args).status(),
    )
    .await
    .is_ok_and(|r| r.is_ok_and(|s| s.success()));

    if let Some(other_rt) = other
        && !other_rt.device.is_empty()
        && other_rt.device != target.device
    {
        let other_gw = other_rt.gateway.clone().or_else(|| {
            current_routes
                .iter()
                .find(|r| r.dev == other_rt.device)
                .and_then(|r| r.via.clone())
        });
        let has_zero_metric = current_routes
            .iter()
            .any(|r| r.dev == other_rt.device && r.metric == 0);
        if has_zero_metric {
            let _ = tokio::time::timeout(
                Duration::from_secs(2),
                crate::net_stack::tokio_ip_command()
                    .args(["-4", "route", "del", "default", "dev", &other_rt.device])
                    .status(),
            )
            .await;
        }
        let mut deprio_args = vec![
            "-4".to_string(),
            "route".to_string(),
            "replace".to_string(),
            "default".to_string(),
        ];
        if let Some(ref gw) = other_gw {
            deprio_args.push("via".to_string());
            deprio_args.push(gw.clone());
        }
        deprio_args.push("dev".to_string());
        deprio_args.push(other_rt.device.clone());
        deprio_args.push("metric".to_string());
        deprio_args.push("200".to_string());
        let _ = tokio::time::timeout(
            Duration::from_secs(2),
            crate::net_stack::tokio_ip_command()
                .args(&deprio_args)
                .status(),
        )
        .await;
    }

    target_ok
}

#[cfg(not(target_os = "linux"))]
async fn apply_wan_default_route_preference(
    _target: &WanIfaceRuntime,
    _other: Option<&WanIfaceRuntime>,
) -> bool {
    false
}

async fn run_wan_failover_check_inner(
    core: &CoreManager,
    can_reload_core: bool,
    now: i64,
) -> (WanFailoverState, Option<WanFailoverSwitch>) {
    let settings = core.state.data.read().await.settings.clone();
    let mut wf_state = load_wan_failover_state_for_settings(&settings);
    if !settings.wan_failover_enabled {
        let sw = evaluate_wan_failover_transition(&mut wf_state, &settings, false, false, now);
        save_wan_failover_state(&wf_state);
        return (wf_state, sw);
    }

    let primary_iface = normalized_wan_iface_name(&settings.wan_failover_primary, "wan");
    let backup_iface = normalized_wan_iface_name(&settings.wan_failover_backup, "wan2");
    let (primary_info, backup_info) = tokio::join!(
        resolve_wan_iface_info(&primary_iface),
        resolve_wan_iface_info(&backup_iface),
    );
    let (primary_ok, backup_ok) = tokio::join!(
        probe_wan_iface(&primary_info, &settings.wan_failover_probe_hosts),
        probe_wan_iface(&backup_info, &settings.wan_failover_probe_hosts),
    );

    let sw = evaluate_wan_failover_transition(&mut wf_state, &settings, primary_ok, backup_ok, now);

    if let Some(ref transition) = sw {
        match transition {
            WanFailoverSwitch::ToBackup { reason, .. } => {
                let _ = apply_wan_default_route_preference(&backup_info, Some(&primary_info)).await;
                core.state
                    .live
                    .write()
                    .await
                    .push_event("warn", "wan_failover", reason);
            }
            WanFailoverSwitch::ToPrimary { reason, .. } => {
                let _ = apply_wan_default_route_preference(&primary_info, Some(&backup_info)).await;
                core.state
                    .live
                    .write()
                    .await
                    .push_event("info", "wan_failover", reason);
            }
        }
        if can_reload_core {
            let _ = boxed_core_reload(core).await;
            let _ = Box::pin(core.reconcile_uplink_routes("wan_failover")).await;
        }
        let _ = Box::pin(core.sync_network_state("wan_failover")).await;
        let _ = Box::pin(crate::routing_profiles::evaluate_and_apply_auto_profile(
            core,
            "wan_failover",
            None,
            None,
        ))
        .await;
    }

    save_wan_failover_state(&wf_state);
    (wf_state, sw)
}

async fn maybe_tick_routing_profiles(core: &CoreManager, now: i64) {
    let has_profiles = {
        let d = core.state.data.read().await;
        !d.settings.routing_profiles.is_empty()
    };
    if !has_profiles {
        return;
    }
    let ready = core
        .watchdog
        .lock()
        .await
        .cooldown_ready("routing_profiles_tick", now, 10);
    if !ready {
        return;
    }
    let _ = Box::pin(crate::routing_profiles::evaluate_and_apply_auto_profile(
        core, "watchdog", None, None,
    ))
    .await;
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct SectionFailPolicyThresholds {
    pub fail_threshold: u32,
    pub recover_threshold: u32,
    pub cooldown_secs: i64,
}

pub(crate) fn evaluate_section_fail_policy_step(
    state: &mut SectionFailPolicyState,
    current_selected: &str,
    fallback_target: &str,
    probe_ok: bool,
    direct_ok: Option<bool>,
    thresholds: SectionFailPolicyThresholds,
    now: i64,
) -> SectionFailPolicyAction {
    let fail_req = thresholds.fail_threshold.max(1);
    let recover_req = thresholds.recover_threshold.max(1);
    let cooldown = thresholds.cooldown_secs.max(0);

    if !state.tripped {
        if probe_ok {
            state.fail_streak = 0;
            return SectionFailPolicyAction::None;
        }
        state.fail_streak = state.fail_streak.saturating_add(1);
        if state.fail_streak < fail_req {
            return SectionFailPolicyAction::None;
        }
        if state.last_switch_ts > 0 && now.saturating_sub(state.last_switch_ts) < cooldown {
            return SectionFailPolicyAction::None;
        }
        if fallback_target == "direct" && direct_ok == Some(false) {
            return SectionFailPolicyAction::None;
        }
        state.original_target = current_selected.to_string();
        state.fallback_target = fallback_target.to_string();
        state.tripped = true;
        state.fail_streak = 0;
        state.recover_streak = 0;
        state.last_switch_ts = now;
        return SectionFailPolicyAction::ActivateFallback {
            target: fallback_target.to_string(),
        };
    }

    if probe_ok {
        state.recover_streak = state.recover_streak.saturating_add(1);
        if state.recover_streak >= recover_req {
            let restore = state.original_target.clone();
            state.tripped = false;
            state.fail_streak = 0;
            state.recover_streak = 0;
            state.last_switch_ts = now;
            return SectionFailPolicyAction::RestoreOriginal { target: restore };
        }
    } else {
        state.recover_streak = 0;
    }
    SectionFailPolicyAction::None
}

struct FailPolicySectionConfig {
    id: String,
    label: String,
    fallback_target: &'static str,
    fail_policy_urls: Vec<String>,
    timeout_ms: u32,
    fail_threshold: u32,
    recover_threshold: u32,
    cooldown_secs: i64,
    check_direct: bool,
    check_interval: i64,
    recover_interval: i64,
    expected_status: String,
    bal_testing_urls: HashMap<String, String>,
    default_bal_testing_url: Option<String>,
    section_health_url: String,
    global_latency_url: String,
}

async fn maybe_tick_section_fail_policy(core: &CoreManager, core_alive: bool, now: i64) {
    if !core_alive {
        return;
    }

    let (global_enabled, configs) = {
        let d = core.state.data.read().await;
        if !d.settings.section_failover_enabled {
            (false, Vec::new())
        } else {
            let bal_map: HashMap<&str, &crate::store::BalancerConfig> =
                d.balancers.iter().map(|b| (b.id.as_str(), b)).collect();
            let global_threshold = d.settings.section_failover_threshold;
            let global_latency_url = d.settings.latency_test_url.trim().to_string();
            let mut list = Vec::new();
            for sec in &d.sections {
                if !sec.enabled || sec.id.trim().is_empty() {
                    continue;
                }
                let act = sec.action.trim().to_ascii_lowercase();
                let conn = sec.connection_type.trim().to_ascii_lowercase();
                if matches!(
                    act.as_str(),
                    "direct" | "bypass" | "block" | "dns" | "hosts"
                ) || matches!(
                    conn.as_str(),
                    "direct" | "bypass" | "block" | "dns" | "hosts"
                ) {
                    continue;
                }
                let fallback_target = match sec.fail_policy.trim().to_ascii_lowercase().as_str() {
                    "direct" => "direct",
                    "block" | "isolate" | "reject" | "drop" => "block",
                    _ => continue,
                };
                let mut bal_testing_urls = HashMap::new();
                let mut default_bal_testing_url = None;
                for bal_ref in &sec.balancer_refs {
                    if let Some(bal) = bal_map.get(bal_ref.as_str())
                        && bal.enabled
                    {
                        let url = bal.testing_url.trim();
                        if !url.is_empty() {
                            if default_bal_testing_url.is_none() {
                                default_bal_testing_url = Some(url.to_string());
                            }
                            bal_testing_urls
                                .insert(format!("bal-{}-{}", sec.id, bal.id), url.to_string());
                        }
                    }
                }
                let fail_threshold = if sec.fail_policy_threshold > 0 {
                    sec.fail_policy_threshold
                } else if global_threshold > 0 {
                    global_threshold
                } else {
                    3
                };
                list.push(FailPolicySectionConfig {
                    id: sec.id.clone(),
                    label: if sec.label.trim().is_empty() {
                        sec.id.clone()
                    } else {
                        sec.label.clone()
                    },
                    fallback_target,
                    fail_policy_urls: sec.fail_policy_urls.clone(),
                    timeout_ms: if sec.fail_policy_timeout == 0 {
                        3000
                    } else {
                        sec.fail_policy_timeout
                    },
                    fail_threshold,
                    recover_threshold: if sec.fail_policy_recover_threshold == 0 {
                        2
                    } else {
                        sec.fail_policy_recover_threshold
                    },
                    cooldown_secs: sec.fail_policy_cooldown as i64,
                    check_direct: sec.fail_policy_check_direct,
                    check_interval: (if sec.fail_policy_check_interval == 0 {
                        15
                    } else {
                        sec.fail_policy_check_interval
                    })
                    .max(5) as i64,
                    recover_interval: (if sec.fail_policy_recover_interval == 0 {
                        30
                    } else {
                        sec.fail_policy_recover_interval
                    })
                    .max(5) as i64,
                    expected_status: sec.fail_policy_expected_status.clone(),
                    bal_testing_urls,
                    default_bal_testing_url,
                    section_health_url: sec.section_health_url.trim().to_string(),
                    global_latency_url: global_latency_url.clone(),
                });
            }
            (true, list)
        }
    };

    if !global_enabled || configs.is_empty() {
        let mut wd = core.watchdog.lock().await;
        wd.section_fail_policies.clear();
        return;
    }

    let due_configs: Vec<(FailPolicySectionConfig, SectionFailPolicyState)> = {
        let mut wd = core.watchdog.lock().await;
        let active_ids: std::collections::HashSet<&str> =
            configs.iter().map(|c| c.id.as_str()).collect();
        wd.section_fail_policies
            .retain(|id, _| active_ids.contains(id.as_str()));
        let mut due = Vec::new();
        for cfg in configs {
            let st = wd
                .section_fail_policies
                .get(&cfg.id)
                .cloned()
                .unwrap_or_default();
            let interval = if st.tripped {
                cfg.recover_interval
            } else {
                cfg.check_interval
            };
            if st.last_probe_ts == 0 || now.saturating_sub(st.last_probe_ts) >= interval {
                due.push((cfg, st));
            }
        }
        due
    };

    if due_configs.is_empty() {
        return;
    }

    let Ok(proxies_val) = Box::pin(core.clash_request("GET", "/proxies", None)).await else {
        return;
    };
    let Some(proxies_map) = proxies_val.get("proxies").and_then(Value::as_object) else {
        return;
    };

    struct ProbeOutcome {
        cfg: FailPolicySectionConfig,
        selector_tag: String,
        current_now: String,
        reset_only: bool,
        probe_ok: bool,
        direct_ok: Option<bool>,
    }

    let mut outcomes = Vec::with_capacity(due_configs.len());
    for (cfg, st) in due_configs {
        let selector_tag = format!("sel-{}", cfg.id);
        let Some(sel_obj) = proxies_map.get(&selector_tag) else {
            continue;
        };
        let all_members: Vec<&str> = sel_obj
            .get("all")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        if !all_members.contains(&cfg.fallback_target) {
            continue;
        }
        let current_now = sel_obj
            .get("now")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if current_now.is_empty() {
            continue;
        }

        if (!st.tripped && (current_now == "direct" || current_now == "block"))
            || (st.tripped && current_now != cfg.fallback_target)
        {
            outcomes.push(ProbeOutcome {
                cfg,
                selector_tag,
                current_now,
                reset_only: true,
                probe_ok: false,
                direct_ok: None,
            });
            continue;
        }

        let probe_target = if st.tripped {
            if !st.original_target.is_empty() && all_members.contains(&st.original_target.as_str())
            {
                st.original_target.clone()
            } else if let Some(first) = all_members
                .iter()
                .copied()
                .find(|m| *m != "direct" && *m != "block")
            {
                first.to_string()
            } else {
                continue;
            }
        } else {
            current_now.clone()
        };

        let mut probe_urls: Vec<String> = cfg
            .fail_policy_urls
            .iter()
            .map(|u| u.trim().to_string())
            .filter(|u| !u.is_empty())
            .collect();
        if probe_urls.is_empty() {
            if let Some(bal_url) = cfg
                .bal_testing_urls
                .get(&probe_target)
                .or(cfg.default_bal_testing_url.as_ref())
            {
                probe_urls.push(bal_url.clone());
            } else if !cfg.section_health_url.is_empty() {
                probe_urls.push(cfg.section_health_url.clone());
            } else if !cfg.global_latency_url.is_empty() {
                probe_urls.push(cfg.global_latency_url.clone());
            } else {
                probe_urls.push("https://www.gstatic.com/generate_204".to_string());
            }
        }

        let probe_ok = Box::pin(core.probe_outbound_fail_policy(
            &probe_target,
            &probe_urls,
            cfg.timeout_ms,
            &cfg.expected_status,
        ))
        .await;

        let direct_ok = if !st.tripped
            && !probe_ok
            && st.fail_streak.saturating_add(1) >= cfg.fail_threshold
            && cfg.fallback_target == "direct"
            && cfg.check_direct
        {
            Some(
                Box::pin(core.probe_outbound_fail_policy(
                    "direct",
                    &probe_urls,
                    cfg.timeout_ms,
                    &cfg.expected_status,
                ))
                .await,
            )
        } else {
            None
        };

        outcomes.push(ProbeOutcome {
            cfg,
            selector_tag,
            current_now,
            reset_only: false,
            probe_ok,
            direct_ok,
        });
    }

    if outcomes.is_empty() {
        return;
    }

    struct PendingSwitch {
        section_id: String,
        section_label: String,
        selector_tag: String,
        target: String,
        is_activate: bool,
        prev_tripped: bool,
        prev_original_target: String,
    }

    let pending_switches: Vec<PendingSwitch> = {
        let mut wd = core.watchdog.lock().await;
        let mut switches = Vec::new();
        for out in outcomes {
            let entry = wd
                .section_fail_policies
                .entry(out.cfg.id.clone())
                .or_default();
            entry.last_probe_ts = now;
            if out.reset_only {
                entry.tripped = false;
                entry.fail_streak = 0;
                entry.recover_streak = 0;
                continue;
            }
            let prev_tripped = entry.tripped;
            let prev_original_target = entry.original_target.clone();
            match evaluate_section_fail_policy_step(
                entry,
                &out.current_now,
                out.cfg.fallback_target,
                out.probe_ok,
                out.direct_ok,
                SectionFailPolicyThresholds {
                    fail_threshold: out.cfg.fail_threshold,
                    recover_threshold: out.cfg.recover_threshold,
                    cooldown_secs: out.cfg.cooldown_secs,
                },
                now,
            ) {
                SectionFailPolicyAction::None => {}
                SectionFailPolicyAction::ActivateFallback { target } => {
                    switches.push(PendingSwitch {
                        section_id: out.cfg.id,
                        section_label: out.cfg.label,
                        selector_tag: out.selector_tag,
                        target,
                        is_activate: true,
                        prev_tripped,
                        prev_original_target,
                    });
                }
                SectionFailPolicyAction::RestoreOriginal { target } => {
                    switches.push(PendingSwitch {
                        section_id: out.cfg.id,
                        section_label: out.cfg.label,
                        selector_tag: out.selector_tag,
                        target,
                        is_activate: false,
                        prev_tripped,
                        prev_original_target,
                    });
                }
            }
        }
        switches
    };

    for sw in pending_switches {
        let encoded = crate::store::url_encode_component(&sw.selector_tag);
        let payload = json!({ "name": sw.target }).to_string();
        if Box::pin(core.clash_request("PUT", &format!("/proxies/{encoded}"), Some(&payload)))
            .await
            .is_ok()
        {
            let mut live = core.state.live.write().await;
            if sw.is_activate {
                live.push_event(
                    "warn",
                    "fail_policy",
                    &format!(
                        "Section '{}' ({}) activated fail_policy -> '{}'",
                        sw.section_label, sw.selector_tag, sw.target
                    ),
                );
            } else {
                live.push_event(
                    "info",
                    "fail_policy",
                    &format!(
                        "Section '{}' ({}) recovered and restored '{}'",
                        sw.section_label, sw.selector_tag, sw.target
                    ),
                );
            }
        } else {
            let mut wd = core.watchdog.lock().await;
            if let Some(entry) = wd.section_fail_policies.get_mut(&sw.section_id) {
                entry.tripped = sw.prev_tripped;
                entry.original_target = sw.prev_original_target;
            }
        }
    }
}

async fn maybe_tick_wan_failover(core: &CoreManager, can_reload_core: bool, now: i64) {
    let settings = core.state.data.read().await.settings.clone();
    if !settings.wan_failover_enabled {
        let path = wan_failover_state_path();
        if let Ok(raw) = std::fs::read_to_string(&path)
            && let Ok(mut st) = crate::store::from_json_str_via_value::<WanFailoverState>(&raw)
            && (st.enabled || st.active_wan == "backup")
        {
            let primary = normalized_wan_iface_name(&settings.wan_failover_primary, "wan");
            st.enabled = false;
            st.active_wan = "primary".to_string();
            st.active_interface = primary.clone();
            st.primary_interface = primary;
            save_wan_failover_state(&st);
        }
        return;
    }
    let ready = core
        .watchdog
        .lock()
        .await
        .cooldown_ready("wan_failover_tick", now, 15);
    if !ready {
        return;
    }
    let _ = Box::pin(run_wan_failover_check_inner(core, can_reload_core, now)).await;
}

pub async fn wan_failover_status(state: &Arc<AppState>) -> Value {
    let settings = state.data.read().await.settings.clone();
    let wf = load_wan_failover_state_for_settings(&settings);
    json!({
        "success": true,
        "enabled": settings.wan_failover_enabled,
        "active_wan": wf.active_wan,
        "active_interface": wf.active_interface,
        "primary_interface": wf.primary_interface,
        "backup_interface": wf.backup_interface,
        "primary_up": wf.primary_up,
        "backup_up": wf.backup_up,
        "fail_count": wf.fail_count,
        "ok_count": wf.ok_count,
        "failure_threshold": settings.wan_failover_failure_threshold.max(1),
        "recovery_threshold": settings.wan_failover_recovery_threshold.max(1),
        "last_check_ts": wf.last_check_ts,
        "last_switch_ts": wf.last_switch_ts,
        "last_switch_reason": wf.last_switch_reason,
    })
}

pub async fn wan_failover_check_now(core: &Arc<CoreManager>) -> Value {
    let now = unix_now_secs();
    let can_reload = !core.is_shutting_down() && !core.is_manually_stopped();
    let (wf, sw) = Box::pin(run_wan_failover_check_inner(core, can_reload, now)).await;
    let settings = core.state.data.read().await.settings.clone();
    json!({
        "success": true,
        "switched": sw.is_some(),
        "enabled": settings.wan_failover_enabled,
        "active_wan": wf.active_wan,
        "active_interface": wf.active_interface,
        "primary_interface": wf.primary_interface,
        "backup_interface": wf.backup_interface,
        "primary_up": wf.primary_up,
        "backup_up": wf.backup_up,
        "fail_count": wf.fail_count,
        "ok_count": wf.ok_count,
        "last_check_ts": wf.last_check_ts,
        "last_switch_ts": wf.last_switch_ts,
        "last_switch_reason": wf.last_switch_reason,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[test]
    fn hysteresis_requires_sustained_failures_and_recovery() {
        let mut h = CheckHysteresis::new(3, 2);
        assert!(h.healthy);
        assert!(h.record(false));
        assert!(h.record(false));
        assert!(!h.record(false)); // 3rd consecutive failure flips state
        assert!(!h.record(true));
        assert!(h.record(true)); // 2nd consecutive ok restores state
        assert!(h.record(false));
        assert!(h.record(true)); // intermittent single fail keeps healthy
    }

    #[tokio::test]
    async fn probe_wan_health_succeeds_against_mock_listener() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ok_addr = listener.local_addr().unwrap();
        let closed_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed_addr = closed_listener.local_addr().unwrap();
        drop(closed_listener);

        let accept_task =
            tokio::spawn(async move { while let Ok((_s, _)) = listener.accept().await {} });

        let (ok, ms) = probe_wan_health(&[closed_addr, ok_addr]).await;
        assert!(ok);
        assert!(ms < 1200);

        let (fail, _) = probe_wan_health(&[closed_addr]).await;
        assert!(!fail);
        accept_task.abort();
    }

    #[tokio::test]
    async fn probe_local_dns_health_validates_txid_and_rcode() {
        let sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let dns_addr = sock.local_addr().unwrap();
        let server_task = tokio::spawn(async move {
            let mut buf = [0u8; 512];
            for rcode in [0u8, 2u8] {
                if let Ok((n, peer)) = sock.recv_from(&mut buf).await
                    && n >= 12
                {
                    let mut resp = vec![0u8; 12];
                    resp[0] = buf[0];
                    resp[1] = buf[1];
                    resp[2] = 0x81; // QR=1, RD=1
                    resp[3] = 0x80 | rcode;
                    let _ = sock.send_to(&resp, peer).await;
                }
            }
        });

        let (ok, _) = probe_local_dns_health(dns_addr, "example.com").await;
        assert!(ok);
        let (servfail_ok, _) = probe_local_dns_health(dns_addr, "example.com").await;
        assert!(!servfail_ok);
        server_task.abort();
    }

    #[test]
    fn binary_integrity_rejects_scripts_and_small_files() {
        let dir = std::env::temp_dir().join(format!("tachyon-bin-chk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let script = dir.join("script-wrapper");
        std::fs::write(&script, vec![b'#'; 70_000]).unwrap();
        std::fs::write(&script, {
            let mut b = b"#!/bin/sh\necho hi\n".to_vec();
            b.resize(70_000, b' ');
            b
        })
        .unwrap();
        assert!(check_core_binary_integrity(&script).is_err());

        let tiny = dir.join("tiny-bin");
        let mut tiny_bytes = if cfg!(target_os = "linux") {
            b"\x7fELF".to_vec()
        } else {
            b"MZ\x90\x00".to_vec()
        };
        tiny_bytes.resize(1024, 0);
        std::fs::write(&tiny, tiny_bytes).unwrap();
        assert!(check_core_binary_integrity(&tiny).is_err());

        let valid = dir.join("valid-bin");
        let mut valid_bytes = if cfg!(target_os = "linux") {
            b"\x7fELF".to_vec()
        } else {
            b"MZ\x90\x00".to_vec()
        };
        valid_bytes.resize(70_000, 0);
        std::fs::write(&valid, valid_bytes).unwrap();
        assert!(check_core_binary_integrity(&valid).is_ok());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn blackbox_rotates_to_max_five_redacts_secrets_and_blocks_traversal() {
        let dir = std::env::temp_dir().join(format!("tachyon-bb-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut last_id = String::new();
        for i in 0..7 {
            let summary = write_blackbox_file_in(
                &dir,
                &format!("reason_{i}"),
                json!({
                    "api_key": "sk-secret-value-12345",
                    "note": "Authorization: Bearer supersecret999"
                }),
            )
            .unwrap();
            last_id = summary.id;
            std::thread::sleep(Duration::from_millis(12));
        }

        let listed = list_blackboxes_in(&dir);
        assert_eq!(listed.len(), MAX_BLACKBOX_FILES);

        let loaded = read_blackbox_in(&dir, &last_id).unwrap();
        let text = loaded.to_string();
        assert!(!text.contains("sk-secret-value-12345"));
        assert!(!text.contains("supersecret999"));

        assert!(read_blackbox_in(&dir, "../etc/passwd").is_err());
        assert!(read_blackbox_in(&dir, "bad/id").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn watchdog_circuit_breaker_trips_past_four_restarts() {
        let mut wd = WatchdogState::default();
        let base = 1_700_000_000;
        assert!(!wd.record_restart(base));
        assert!(!wd.record_restart(base + 10));
        assert!(!wd.record_restart(base + 20));
        assert!(!wd.record_restart(base + 30));
        assert!(wd.record_restart(base + 40)); // 5th within 600s trips circuit breaker
        assert!(!wd.record_restart(base + 1000)); // old entries pruned after >600s
    }

    #[tokio::test]
    async fn lkg_rollback_suppression_blocks_repeat_until_config_or_lkg_changes() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let dir = std::env::temp_dir().join(format!("tachyon-wd-lkg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let state_path = dir.join("tachyon-state.json");
        let state = AppState::load_or_create(&state_path).unwrap();
        std::fs::write(&state.lkg_path, "{\"version\":1}").unwrap();
        let core = CoreManager::new(Arc::clone(&state));

        let bb_calls = Arc::new(AtomicUsize::new(0));
        let rb_calls = Arc::new(AtomicUsize::new(0));
        let stub_bb = |calls: Arc<AtomicUsize>| {
            move |_c: &CoreManager| {
                let calls = Arc::clone(&calls);
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    Ok(BlackboxSummary {
                        id: "bb-test".to_string(),
                        reason: "core_crash_lkg_rollback".to_string(),
                        timestamp: 1_700_000_000,
                        file_size_bytes: 128,
                    })
                }
            }
        };

        let t0 = 1_700_000_000;
        let (act1, lbl1) =
            attempt_l4_lkg_rollback_with(&core, t0, "", stub_bb(Arc::clone(&bb_calls)), |_c| {
                let rb = Arc::clone(&rb_calls);
                async move {
                    rb.fetch_add(1, Ordering::SeqCst);
                    Err(anyhow::anyhow!("check failed"))
                }
            })
            .await;
        assert!(act1.is_none());
        assert_eq!(lbl1.as_deref(), Some("lkg_rollback_failed"));
        assert_eq!(bb_calls.load(Ordering::SeqCst), 1);
        assert_eq!(rb_calls.load(Ordering::SeqCst), 1);

        // Even after 60s cooldown expires, identical broken config + LKG stays suppressed
        let (act2, lbl2) = attempt_l4_lkg_rollback_with(
            &core,
            t0 + 120,
            "",
            stub_bb(Arc::clone(&bb_calls)),
            |_c| {
                let rb = Arc::clone(&rb_calls);
                async move {
                    rb.fetch_add(1, Ordering::SeqCst);
                    Err(anyhow::anyhow!("check failed"))
                }
            },
        )
        .await;
        assert!(act2.is_none());
        assert_eq!(lbl2.as_deref(), Some("lkg_rollback_failed"));
        assert_eq!(bb_calls.load(Ordering::SeqCst), 1);
        assert_eq!(rb_calls.load(Ordering::SeqCst), 1);

        // Modifying store config changes desired digest and re-enables L4 rollback
        {
            let mut d = state.data.write().await;
            d.settings.dns_servers = vec!["1.1.1.1".to_string()];
        }
        let (act3, lbl3) = attempt_l4_lkg_rollback_with(
            &core,
            t0 + 180,
            "",
            stub_bb(Arc::clone(&bb_calls)),
            |_c| {
                let rb = Arc::clone(&rb_calls);
                async move {
                    rb.fetch_add(1, Ordering::SeqCst);
                    Ok(true)
                }
            },
        )
        .await;
        assert_eq!(act3, Some("L4_lkg_rollback"));
        assert_eq!(lbl3.as_deref(), Some("rolled_back_lkg"));
        assert_eq!(bb_calls.load(Ordering::SeqCst), 2);
        assert_eq!(rb_calls.load(Ordering::SeqCst), 2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn lkg_rollback_suppression_clears_when_core_recovers() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let dir = std::env::temp_dir().join(format!("tachyon-wd-recover-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let state_path = dir.join("tachyon-state.json");
        let state = AppState::load_or_create(&state_path).unwrap();
        std::fs::write(&state.lkg_path, "{\"version\":1}").unwrap();
        let core = CoreManager::new(Arc::clone(&state));

        let attempts = Arc::new(AtomicUsize::new(0));
        let t0 = 1_700_000_000;
        let _ = attempt_l4_lkg_rollback_with(
            &core,
            t0,
            "",
            |_c| async {
                Ok(BlackboxSummary {
                    id: "bb-1".to_string(),
                    reason: "core_crash_lkg_rollback".to_string(),
                    timestamp: 1_700_000_000,
                    file_size_bytes: 64,
                })
            },
            |_c| {
                let a = Arc::clone(&attempts);
                async move {
                    a.fetch_add(1, Ordering::SeqCst);
                    Ok(false)
                }
            },
        )
        .await;
        assert!(
            core.watchdog
                .lock()
                .await
                .last_failed_lkg_rollback_key
                .is_some()
        );

        // Simulate core_alive tick clearing the failed key
        core.watchdog.lock().await.last_failed_lkg_rollback_key = None;

        let (act, lbl) = attempt_l4_lkg_rollback_with(
            &core,
            t0 + 65,
            "",
            |_c| async {
                Ok(BlackboxSummary {
                    id: "bb-2".to_string(),
                    reason: "core_crash_lkg_rollback".to_string(),
                    timestamp: 1_700_000_065,
                    file_size_bytes: 64,
                })
            },
            |_c| {
                let a = Arc::clone(&attempts);
                async move {
                    a.fetch_add(1, Ordering::SeqCst);
                    Ok(true)
                }
            },
        )
        .await;
        assert_eq!(act, Some("L4_lkg_rollback"));
        assert_eq!(lbl.as_deref(), Some("rolled_back_lkg"));
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
        assert!(
            core.watchdog
                .lock()
                .await
                .last_failed_lkg_rollback_key
                .is_none()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_should_trigger_drift_reload_suppressed_by_safe_minimal() {
        assert!(should_trigger_drift_reload(true, false));
        assert!(!should_trigger_drift_reload(true, true));
        assert!(!should_trigger_drift_reload(false, false));
    }

    #[test]
    fn test_detect_config_drift_calibrates_core_digest_and_detects_real_drift() {
        let mut wd = WatchdogState::default();
        wd.record_applied_config("desired-sha-v1".to_string());

        // Core reports its own canonical digest string on first health poll: must calibrate, not drift.
        assert!(!detect_config_drift(
            &mut wd,
            true,
            true,
            "desired-sha-v1",
            "core-canonical-sha-a",
            None
        ));
        assert_eq!(wd.last_applied_core_digest, "core-canonical-sha-a");

        // Subsequent polls with the same pair stay clean.
        assert!(!detect_config_drift(
            &mut wd,
            true,
            true,
            "desired-sha-v1",
            "core-canonical-sha-a",
            None
        ));

        // Real store change changes desired_digest -> must detect drift.
        assert!(detect_config_drift(
            &mut wd,
            true,
            true,
            "desired-sha-v2",
            "core-canonical-sha-a",
            None
        ));

        // Recording the newly applied v2 resets core digest calibration cleanly.
        wd.record_applied_config("desired-sha-v2".to_string());
        assert!(!detect_config_drift(
            &mut wd,
            true,
            true,
            "desired-sha-v2",
            "core-canonical-sha-b",
            None
        ));

        // External reload changing Core's digest unexpectedly is detected.
        assert!(detect_config_drift(
            &mut wd,
            true,
            true,
            "desired-sha-v2",
            "core-canonical-sha-c",
            None
        ));

        // Cold restart of tachyon while Core already runs calibrates from disk config digest.
        let mut cold_wd = WatchdogState::default();
        assert!(!detect_config_drift(
            &mut cold_wd,
            true,
            true,
            "desired-sha-v2",
            "core-canonical-sha-b",
            Some("desired-sha-v2")
        ));
        assert_eq!(cold_wd.last_applied_desired_digest, "desired-sha-v2");
        assert_eq!(cold_wd.last_applied_core_digest, "core-canonical-sha-b");

        // Mismatched disk config on cold start triggers real drift.
        let mut stale_wd = WatchdogState::default();
        assert!(detect_config_drift(
            &mut stale_wd,
            true,
            true,
            "desired-sha-v2",
            "core-canonical-sha-a",
            Some("desired-sha-v1")
        ));

        // Even after recording applied desired digest, stale disk config must still report drift
        // and must NOT calibrate last_applied_core_digest to an outdated core digest.
        let mut stale_calib_wd = WatchdogState::default();
        stale_calib_wd.record_applied_config("desired-sha-v2".to_string());
        assert!(detect_config_drift(
            &mut stale_calib_wd,
            true,
            true,
            "desired-sha-v2",
            "core-canonical-sha-a",
            Some("desired-sha-v1")
        ));
        assert!(stale_calib_wd.last_applied_core_digest.is_empty());
    }

    #[test]
    fn test_should_reconcile_firewall_chains_iptables_and_nftables() {
        use crate::platform::FirewallKind;
        assert!(!should_reconcile_firewall_chains(
            FirewallKind::Iptables,
            "tproxy",
            true
        ));
        assert!(should_reconcile_firewall_chains(
            FirewallKind::Iptables,
            "tproxy",
            false
        ));
        assert!(should_reconcile_firewall_chains(
            FirewallKind::Iptables,
            "tun",
            false
        ));
        assert!(should_reconcile_firewall_chains(
            FirewallKind::Nftables,
            "tproxy",
            false
        ));
        assert!(!should_reconcile_firewall_chains(
            FirewallKind::Nftables,
            "tun",
            false
        ));
    }

    #[test]
    fn test_drift_reload_dedup_and_exponential_backoff() {
        let mut wd = WatchdogState::default();
        assert!(should_allow_drift_reload(
            &mut wd,
            "desired-1",
            "applied-0",
            1_000
        ));
        mark_drift_reload_executed(&mut wd, "desired-1", "applied-0");
        assert_eq!(wd.drift_reload_streak, 1);

        // Same desired_digest stays suppressed even after a core-side digest mismatch or past 300s.
        assert!(!should_allow_drift_reload(
            &mut wd,
            "desired-1",
            "applied-0",
            1_050
        ));
        assert!(!should_allow_drift_reload(
            &mut wd,
            "desired-1",
            "applied-1",
            2_000
        ));

        // New desired_digest must wait for 600s backoff (streak == 1 -> 300 * 2).
        assert!(!should_allow_drift_reload(
            &mut wd,
            "desired-2",
            "applied-1",
            1_599
        ));
        assert!(should_allow_drift_reload(
            &mut wd,
            "desired-2",
            "applied-1",
            1_600
        ));

        // Clean apply / calibration clears drift reload suppression and streak.
        wd.record_applied_config("desired-2".to_string());
        assert_eq!(wd.drift_reload_streak, 0);
        assert!(wd.last_drift_reload_desired_digest.is_empty());
        assert!(should_allow_drift_reload(
            &mut wd,
            "desired-3",
            "applied-2",
            2_000
        ));
    }

    #[test]
    fn post_reload_digest_transition_and_entware_dns_target() {
        let mut wd = WatchdogState::default();
        wd.record_applied_config("desired-1".to_string());
        wd.last_applied_core_digest = "applied-0".to_string();

        // When applied_digest transitions after hot-reload while disk matches desired_digest, no drift occurs.
        assert!(!detect_config_drift(
            &mut wd,
            true,
            true,
            "desired-1",
            "applied-1",
            Some("desired-1"),
        ));
        assert_eq!(wd.last_applied_core_digest, "applied-1");
        assert_eq!(wd.drift_confirm_ticks, 0);

        let settings = crate::store::GlobalSettings {
            entware_dns_mode: "redirect".to_string(),
            entware_dns_port: 1053,
            ..Default::default()
        };
        assert_eq!(
            watchdog_dns_probe_target_for(
                crate::platform::PlatformKind::KeeneticEntware,
                &settings
            ),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 1053)
        );
        assert_eq!(
            watchdog_dns_probe_target_for(crate::platform::PlatformKind::OpenWrt, &settings),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 42)), 53)
        );
    }

    #[test]
    fn watchdog_digest_cache_invalidates_on_wan6_change() {
        let mut wd = WatchdogState::default();
        assert_eq!(wd.cached_digest_if_valid(7, false), None);

        wd.cached_store_generation = 7;
        wd.cached_wan6_available = false;
        wd.cached_desired_digest = "digest-v4".to_string();

        assert_eq!(
            wd.cached_digest_if_valid(7, false).as_deref(),
            Some("digest-v4")
        );
        assert_eq!(wd.cached_digest_if_valid(7, true), None);
        assert_eq!(wd.cached_digest_if_valid(8, false), None);
    }

    #[test]
    fn test_bug006_l5_and_l4_dns_rollback_require_success() {
        assert_eq!(
            l5_binary_rollback_outcome(&Err(anyhow::anyhow!("exec failed"))),
            (None, None)
        );
        assert_eq!(
            l5_binary_rollback_outcome(&Ok(())),
            (
                Some("L5_binary_rollback"),
                Some("recovered_binary_rollback")
            )
        );
        assert_eq!(l4_dns_rollback_action(&Ok(false)), None);
        assert_eq!(
            l4_dns_rollback_action(&Err(anyhow::anyhow!("io err"))),
            None
        );
        assert_eq!(
            l4_dns_rollback_action(&Ok(true)),
            Some("L4_dns_lkg_rollback")
        );
    }

    #[test]
    fn format_memory_trim_event_shows_effective_auto_limit() {
        let msg = format_memory_trim_event_message("elevated", 101 * 1024 * 1024, 0, 135);
        assert_eq!(
            msg,
            "Сжатие памяти ядра (pressure=elevated, core_rss=101 МБ, limit=135 МБ авто)"
        );

        let manual = format_memory_trim_event_message("critical", 120 * 1024 * 1024, 128, 128);
        assert_eq!(
            manual,
            "Сжатие памяти ядра (pressure=critical, core_rss=120 МБ, limit=128 МБ)"
        );
    }

    #[test]
    fn parse_ipv4_default_routes_extracts_dev_via_and_metric() {
        let out = "\
default via 192.168.10.1 dev eth0 proto static metric 10
default via 10.0.0.1 dev usb0 metric 200
default dev pppoe-wan scope link
";
        let routes = parse_ipv4_default_routes(out);
        assert_eq!(routes.len(), 3);
        assert_eq!(
            routes[0],
            DefaultRouteEntry {
                dev: "eth0".to_string(),
                via: Some("192.168.10.1".to_string()),
                metric: 10,
            }
        );
        assert_eq!(
            routes[1],
            DefaultRouteEntry {
                dev: "usb0".to_string(),
                via: Some("10.0.0.1".to_string()),
                metric: 200,
            }
        );
        assert_eq!(
            routes[2],
            DefaultRouteEntry {
                dev: "pppoe-wan".to_string(),
                via: None,
                metric: 0,
            }
        );
    }

    #[test]
    fn parse_ubus_interface_status_extracts_up_l3_device_and_gateway() {
        let raw = r#"{
            "up": true,
            "l3_device": "pppoe-wan",
            "device": "eth0.2",
            "route": [
                { "target": "192.168.1.0", "mask": 24, "nexthop": "0.0.0.0" },
                { "target": "0.0.0.0", "mask": 0, "nexthop": "100.64.0.1" }
            ]
        }"#;
        let parsed = parse_ubus_interface_status(raw).expect("valid ubus status");
        assert!(parsed.up);
        assert_eq!(parsed.device.as_deref(), Some("pppoe-wan"));
        assert_eq!(parsed.gateway.as_deref(), Some("100.64.0.1"));
    }

    #[test]
    fn evaluate_wan_failover_transition_switches_and_recovers_with_hysteresis() {
        let settings = crate::store::GlobalSettings {
            wan_failover_enabled: true,
            wan_failover_primary: "wan".to_string(),
            wan_failover_backup: "wan2".to_string(),
            wan_failover_failure_threshold: 3,
            wan_failover_recovery_threshold: 2,
            ..Default::default()
        };
        let mut st = WanFailoverState::default();

        // 1 & 2 primary failures do not switch yet
        assert_eq!(
            evaluate_wan_failover_transition(&mut st, &settings, false, true, 100),
            None
        );
        assert_eq!(st.fail_count, 1);
        assert_eq!(st.active_wan, "primary");

        assert_eq!(
            evaluate_wan_failover_transition(&mut st, &settings, false, true, 115),
            None
        );
        assert_eq!(st.fail_count, 2);

        // If backup is also down at threshold, no switch happens
        assert_eq!(
            evaluate_wan_failover_transition(&mut st, &settings, false, false, 130),
            None
        );
        assert_eq!(st.active_wan, "primary");

        // Next check with backup alive triggers switch to backup
        let sw_back = evaluate_wan_failover_transition(&mut st, &settings, false, true, 145);
        assert!(matches!(sw_back, Some(WanFailoverSwitch::ToBackup { .. })));
        assert_eq!(st.active_wan, "backup");
        assert_eq!(st.active_interface, "wan2");
        assert_eq!(st.fail_count, 0);

        // First recovery probe increments ok_count but waits for threshold=2
        assert_eq!(
            evaluate_wan_failover_transition(&mut st, &settings, true, true, 160),
            None
        );
        assert_eq!(st.ok_count, 1);
        assert_eq!(st.active_wan, "backup");

        // Flap resets ok_count
        assert_eq!(
            evaluate_wan_failover_transition(&mut st, &settings, false, true, 175),
            None
        );
        assert_eq!(st.ok_count, 0);

        // Two consecutive successes restore primary
        assert_eq!(
            evaluate_wan_failover_transition(&mut st, &settings, true, true, 190),
            None
        );
        let sw_prim = evaluate_wan_failover_transition(&mut st, &settings, true, true, 205);
        assert!(matches!(sw_prim, Some(WanFailoverSwitch::ToPrimary { .. })));
        assert_eq!(st.active_wan, "primary");
        assert_eq!(st.active_interface, "wan");
        assert_eq!(st.ok_count, 0);
    }

    #[test]
    fn test_detect_config_drift_no_false_drift_after_quarantine_and_store_gen_bump() {
        let mut wd = WatchdogState::default();
        wd.record_applied_config_with_prepared(
            "raw-52-nodes".to_string(),
            "prepared-51-nodes".to_string(),
        );
        // First tick calibrates applied_digest ("core-51")
        assert!(!detect_config_drift(
            &mut wd,
            true,
            true,
            "raw-52-nodes",
            "core-51",
            Some("prepared-51-nodes"),
        ));
        assert_eq!(wd.last_applied_core_digest, "core-51");

        // Hourly subscription metadata refresh bumps store_generation, desired_digest stays "raw-52-nodes",
        // disk stays "prepared-51-nodes", core stays "core-51" -> MUST NOT raise false config_drift!
        assert!(!detect_config_drift(
            &mut wd,
            true,
            true,
            "raw-52-nodes",
            "core-51",
            Some("prepared-51-nodes"),
        ));

        // Even if disk digest is explicitly compared again, expected_disk_digest is "prepared-51-nodes"
        assert!(!detect_config_drift(
            &mut wd,
            true,
            true,
            "raw-52-nodes",
            "core-51-new",
            Some("prepared-51-nodes"),
        ));

        // Real user config change -> desired_digest becomes "raw-53-nodes" -> MUST detect drift
        assert!(detect_config_drift(
            &mut wd,
            true,
            true,
            "raw-53-nodes",
            "core-51-new",
            Some("prepared-51-nodes"),
        ));

        // Reset and verify external file modification on disk still triggers drift
        wd.record_applied_config_with_prepared(
            "raw-52-nodes".to_string(),
            "prepared-51-nodes".to_string(),
        );
        assert!(detect_config_drift(
            &mut wd,
            true,
            true,
            "raw-52-nodes",
            "core-51",
            Some("tampered-disk"),
        ));
    }

    #[test]
    fn test_read_disk_config_digest_supports_yaml_runtime_without_false_drift() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon-wd-yaml-digest-{}-{}",
            std::process::id(),
            crate::store::unix_now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let runtime_yaml = dir.join("tachyon.yaml");
        let ir = serde_json::json!({
            "log": { "level": "warn" },
            "outbounds": [{ "type": "direct", "tag": "direct" }],
            "route": { "final": "direct" }
        });
        let v1 = crate::yaml_codec::migrate_legacy_json_to_tachyon_v1(&ir);
        let mut unified_map = v1.as_object().cloned().unwrap_or_default();
        unified_map.insert(
            "router".to_string(),
            serde_json::json!({ "settings": { "listen_port": 1680 } }),
        );
        let yaml_str = format!(
            "# Unified router config\n{}",
            crate::yaml_codec::to_yaml_string(&Value::Object(unified_map))
        );
        std::fs::write(&runtime_yaml, &yaml_str).unwrap();

        let expected_prepared = compute_config_digest(&v1);
        let disk_digest = read_disk_config_digest(&runtime_yaml.to_string_lossy())
            .expect("disk digest must parse unified YAML");
        assert_eq!(disk_digest, expected_prepared);

        let mut wd = WatchdogState::default();
        wd.record_applied_config_with_prepared("raw-1".to_string(), expected_prepared);
        assert!(!detect_config_drift(
            &mut wd,
            true,
            true,
            "raw-1",
            "core-ir-1",
            Some(&disk_digest),
        ));

        // Cold daemon restart while core already runs on unified tachyon.yaml must calibrate without false drift
        let store_data = crate::store::RouterStoreData::factory_defaults();
        let desired_json = compute_desired_digest_with_wan6(&store_data, false);
        let desired_yaml = compute_yaml_desired_digest_with_wan6(&store_data, false);
        let mut cold_yaml_wd = WatchdogState::default();
        calibrate_cold_yaml_watchdog_if_needed(
            &mut cold_yaml_wd,
            true,
            &desired_json,
            Some(&desired_yaml),
            || desired_yaml.clone(),
        );
        assert!(!detect_config_drift(
            &mut cold_yaml_wd,
            true,
            true,
            &desired_json,
            "core-canonical-digest",
            Some(&desired_yaml),
        ));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_global_settings_service_health_and_adaptive_probes_roundtrip_defaults() {
        let mut base = serde_json::to_value(crate::store::GlobalSettings::default())
            .expect("serialize default settings");
        if let Some(map) = base.as_object_mut() {
            map.remove("service_health_mode");
            map.remove("adaptive_probes_enabled");
            map.insert("lang".to_string(), json!("en"));
        }
        let bare: crate::store::GlobalSettings = serde_json::from_value(base)
            .expect("legacy settings without monitoring-full keys should default cleanly");
        assert_eq!(bare.service_health_mode, "off");
        assert!(!bare.adaptive_probes_enabled);

        let mut with_full = serde_json::to_value(bare).expect("re-serialize bare settings");
        if let Some(map) = with_full.as_object_mut() {
            map.insert("service_health_mode".to_string(), json!("assist"));
            map.insert("adaptive_probes_enabled".to_string(), json!(true));
        }
        let populated: crate::store::GlobalSettings = serde_json::from_value(with_full)
            .expect("explicit monitoring-full fields must deserialize in both Full and Light");
        assert_eq!(populated.service_health_mode, "assist");
        assert!(populated.adaptive_probes_enabled);
        let serialized = serde_json::to_string(&populated).expect("serialize settings");
        let reparsed: crate::store::GlobalSettings =
            serde_json::from_str(&serialized).expect("round-trip reparsed settings");
        assert_eq!(reparsed.service_health_mode, "assist");
        assert!(reparsed.adaptive_probes_enabled);

        // Unified tachyon.yaml Full -> Light -> Full round-trip
        let mut full_store = crate::store::RouterStoreData::factory_defaults();
        full_store.settings.service_health_mode = "assist".to_string();
        full_store.settings.adaptive_probes_enabled = true;
        let full_yaml_map = crate::store::build_unified_tachyon_yaml_map(&full_store);
        let full_yaml = crate::yaml_codec::to_yaml_string(&Value::Object(full_yaml_map));

        let (mut light_store, _) = crate::store::parse_store_from_str_tolerant(&full_yaml)
            .expect("parse unified tachyon.yaml in Light");
        assert_eq!(light_store.settings.service_health_mode, "assist");
        assert!(light_store.settings.adaptive_probes_enabled);

        let light_form_payload = serde_json::json!({
            "settings": {
                ".type": "settings",
                ".name": "settings",
                "log_level": "warn"
            }
        });
        light_store.import_from_json_sections(light_form_payload.as_object().unwrap());
        assert_eq!(light_store.settings.service_health_mode, "assist");
        assert!(light_store.settings.adaptive_probes_enabled);

        let light_yaml_map = crate::store::build_unified_tachyon_yaml_map(&light_store);
        let light_yaml = crate::yaml_codec::to_yaml_string(&Value::Object(light_yaml_map));
        let (restored_full, _) = crate::store::parse_store_from_str_tolerant(&light_yaml)
            .expect("re-parse unified tachyon.yaml back in Full");
        assert_eq!(restored_full.settings.service_health_mode, "assist");
        assert!(restored_full.settings.adaptive_probes_enabled);
    }

    #[cfg(feature = "monitoring-full")]
    #[test]
    fn test_watchdog_service_health_snapshot_cache_and_adaptive_fault_snap() {
        let mut store = crate::store::RouterStoreData::default();
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "src_1".to_string(),
            enabled: true,
            name: "Primary".to_string(),
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-2222-4333-8444-555555555555@127.0.0.1:20443?encryption=none#Leaf-Only".to_string(),
            ],
            cached_nodes: vec![crate::store::ParsedProxyNode {
                tag: "Leaf-Only".to_string(),
                protocol: "vless".to_string(),
                server: "127.0.0.1".to_string(),
                server_port: 20443,
                raw_uri: "vless://11111111-2222-4333-8444-555555555555@127.0.0.1:20443?encryption=none#Leaf-Only".to_string(),
                outbound_json: serde_json::json!({
                    "type": "vless",
                    "tag": "Leaf-Only",
                    "server": "127.0.0.1",
                    "server_port": 20443,
                    "uuid": "11111111-2222-4333-8444-555555555555"
                }),
                ..Default::default()
            }],
            ..Default::default()
        });
        store.sections.push(crate::store::RoutingSection {
            id: "sec_single".to_string(),
            enabled: true,
            label: "Single".to_string(),
            connection_type: "proxy".to_string(),
            action: "proxy".to_string(),
            outbound_source_refs: vec!["src_1".to_string()],
            ..Default::default()
        });

        let snap = std::sync::Arc::new(crate::service_health::ServiceHealthStoreSnap::from_store(
            &store,
        ));
        let single_sec = snap
            .sections
            .iter()
            .find(|s| s.id == "sec_single")
            .expect("sec_single present in snapshot");
        assert_eq!(single_sec.fallback_single_outbound, "Leaf-Only");
        assert!(!single_sec.has_backup_candidates);

        let mut wd = WatchdogState {
            monitoring: Box::new(WatchdogMonitoringState {
                cached_sh_store_generation: 7,
                cached_sh_snap: Some(snap),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(
            wd.monitoring
                .cached_sh_snap
                .as_ref()
                .is_some_and(|s| s.sections.iter().any(|sec| sec.id == "sec_single"))
        );

        // Verify passive fault detection snaps adaptive scheduler cleanly on firewall drift.
        let p0 = wd
            .monitoring
            .adaptive_probes
            .plan_tick(1000, true, false, true, true, true);
        assert!(p0.run_wan_dns_probes);
        wd.monitoring
            .adaptive_probes
            .record_probe_outcome(1000, true, true, false, true, true);
        assert_eq!(wd.monitoring.adaptive_probes.current_interval_secs, 30);

        let pf = wd
            .monitoring
            .adaptive_probes
            .detect_passive_fault(Some(42), None, false, true);
        assert!(pf);
        let p_snap = wd
            .monitoring
            .adaptive_probes
            .plan_tick(1015, true, pf, true, true, true);
        assert_eq!(p_snap.current_interval_secs, 15);
        assert_eq!(p_snap.reason, "fault_snap");
    }

    #[tokio::test]
    async fn probe_local_dns_health_multi_falls_back_to_second_domain() {
        let sock = UdpSocket::bind("127.0.0.1:0").await.expect("bind");
        let dns_addr = sock.local_addr().expect("addr");
        let srv = tokio::spawn(async move {
            let mut buf = [0u8; 512];
            for idx in 0..2 {
                let (n, peer) = sock.recv_from(&mut buf).await.expect("recv");
                assert!(n >= 12);
                let mut resp = buf[..n].to_vec();
                resp[2] |= 0x80; // QR=1 response
                resp[3] = (resp[3] & 0xf0) | if idx == 0 { 2 } else { 0 }; // first SERVFAIL, second NOERROR
                sock.send_to(&resp, peer).await.expect("send");
            }
        });

        let (ok, _) =
            probe_local_dns_health_multi(dns_addr, &["connectivitycheck.gstatic.com", "ya.ru"])
                .await;
        assert!(
            ok,
            "second healthy domain must succeed after first SERVFAIL"
        );
        srv.await.expect("server");
    }

    #[test]
    fn test_always_on_outbound_delta_burst_reset_and_recovery() {
        let mut live = crate::store::LiveTelemetry {
            core_running: true,
            core_pid: Some(7001),
            core_uptime_secs: 100,
            ..Default::default()
        };

        let feed =
            |live: &mut crate::store::LiveTelemetry, health: Value, core_alive: bool, now: i64| {
                let parsed = extract_core_health_scalars(Some(&health), core_alive);
                write_common_live_fields(
                    live,
                    true,
                    true,
                    20,
                    15,
                    0,
                    0,
                    0,
                    &parsed,
                    String::new(),
                    String::new(),
                    false,
                    true,
                    String::new(),
                    0,
                    0,
                    0,
                    Vec::new(),
                    "healthy".to_string(),
                    core_alive,
                    true,
                    now,
                );
            };

        // Tick 1: baseline with high cumulative dial_ok = 5000.
        feed(
            &mut live,
            json!({"outbounds": [{"tag": "hy2-eu", "type": "hysteria2", "dial_ok": 5000, "dial_fail": 0}]}),
            true,
            1_000,
        );
        let d1 = &live.outbound_deltas["hy2-eu"];
        assert_eq!((d1.dial_ok_delta, d1.dial_fail_delta), (0, 0));

        // Tick 2: healthy traffic continues (+40 ok).
        live.core_uptime_secs = 115;
        feed(
            &mut live,
            json!({"outbounds": [{"tag": "hy2-eu", "type": "hysteria2", "dial_ok": 5040, "dial_fail": 0}]}),
            true,
            1_015,
        );
        let d2 = &live.outbound_deltas["hy2-eu"];
        assert_eq!((d2.dial_ok_delta, d2.dial_fail_delta), (40, 0));

        // Tick 3: sudden quic_timeout burst (+4 fail, +0 ok) — must NOT be masked by earlier +40 ok.
        live.core_uptime_secs = 130;
        feed(
            &mut live,
            json!({"outbounds": [{"tag": "hy2-eu", "type": "hysteria2", "dial_ok": 5040, "dial_fail": 4, "last_err_class": "quic_timeout"}]}),
            true,
            1_030,
        );
        let d3 = &live.outbound_deltas["hy2-eu"];
        assert_eq!((d3.dial_ok_delta, d3.dial_fail_delta), (0, 4));

        // Tick 4: idle poll keeps recent burst visible for DoctorReport within TTL.
        live.core_uptime_secs = 145;
        feed(
            &mut live,
            json!({"outbounds": [{"tag": "hy2-eu", "type": "hysteria2", "dial_ok": 5040, "dial_fail": 4, "last_err_class": "quic_timeout"}]}),
            true,
            1_045,
        );
        let d4 = &live.outbound_deltas["hy2-eu"];
        assert_eq!((d4.dial_ok_delta, d4.dial_fail_delta), (0, 4));

        // Tick 5: counter reset on core restart (new < prev and new PID) -> zero false positive.
        live.core_pid = Some(7002);
        live.core_uptime_secs = 5;
        feed(
            &mut live,
            json!({"outbounds": [{"tag": "hy2-eu", "type": "hysteria2", "dial_ok": 1, "dial_fail": 2, "last_err_class": "quic_timeout"}]}),
            true,
            1_060,
        );
        let d5 = &live.outbound_deltas["hy2-eu"];
        assert_eq!((d5.dial_ok_delta, d5.dial_fail_delta), (0, 0));

        // Tick 6: counter drop without PID change (e.g. reload reset) -> also zero false positive.
        live.core_uptime_secs = 20;
        feed(
            &mut live,
            json!({"outbounds": [{"tag": "hy2-eu", "type": "hysteria2", "dial_ok": 10, "dial_fail": 6}]}),
            true,
            1_075,
        );
        assert_eq!(live.outbound_deltas["hy2-eu"].dial_fail_delta, 4);
        live.core_uptime_secs = 35;
        feed(
            &mut live,
            json!({"outbounds": [{"tag": "hy2-eu", "type": "hysteria2", "dial_ok": 2, "dial_fail": 1}]}),
            true,
            1_090,
        );
        let d_reset = &live.outbound_deltas["hy2-eu"];
        assert_eq!((d_reset.dial_ok_delta, d_reset.dial_fail_delta), (0, 0));

        // Tick 7..8: burst then recovery clears failure delta cleanly.
        live.core_uptime_secs = 50;
        feed(
            &mut live,
            json!({"outbounds": [{"tag": "hy2-eu", "type": "hysteria2", "dial_ok": 2, "dial_fail": 5}]}),
            true,
            1_105,
        );
        assert_eq!(live.outbound_deltas["hy2-eu"].dial_fail_delta, 4);
        live.core_uptime_secs = 65;
        feed(
            &mut live,
            json!({"outbounds": [{"tag": "hy2-eu", "type": "hysteria2", "dial_ok": 8, "dial_fail": 5}]}),
            true,
            1_120,
        );
        let d_rec = &live.outbound_deltas["hy2-eu"];
        assert_eq!((d_rec.dial_ok_delta, d_rec.dial_fail_delta), (6, 0));
    }

    #[test]
    fn test_always_on_group_flapping_rolling_window_and_expiry() {
        let mut live = crate::store::LiveTelemetry {
            core_running: true,
            core_pid: Some(8001),
            core_uptime_secs: 10,
            ..Default::default()
        };

        let poll = |live: &mut crate::store::LiveTelemetry, sel: &str, now: i64| {
            live.core_uptime_secs += 15;
            let entries = vec![OutboundHealthEntry {
                tag: "bal-Main-auto".to_string(),
                kind: "urltest".to_string(),
                selected: Some(sel.to_string()),
                ..Default::default()
            }];
            live.record_outbound_poll_at(
                &entries,
                true,
                true,
                live.core_pid,
                live.core_uptime_secs,
                now,
            );
        };

        // Initial observation and unchanged selection must produce 0 switches.
        poll(&mut live, "hy2-a", 1_000);
        poll(&mut live, "hy2-a", 1_015);
        assert_eq!(
            live.group_selection_history["bal-Main-auto"]
                .switch_timestamps
                .len(),
            0
        );

        // Two switches at t=1030, 1060 -> below flapping threshold (< 4).
        poll(&mut live, "hy2-b", 1_030);
        poll(&mut live, "hy2-a", 1_060);
        assert_eq!(
            live.group_selection_history["bal-Main-auto"]
                .switch_timestamps
                .len(),
            2
        );

        // Two more switches within 10m -> reaches 4 switches.
        poll(&mut live, "hy2-b", 1_120);
        poll(&mut live, "hy2-a", 1_180);
        let hist = &live.group_selection_history["bal-Main-auto"];
        assert_eq!(hist.switch_timestamps.len(), 4);
        assert_eq!(
            hist.recent_targets,
            vec!["hy2-a", "hy2-b", "hy2-a", "hy2-b", "hy2-a"]
        );

        // Advancing beyond 10m (> 600s) prunes expired transitions.
        poll(&mut live, "hy2-a", 1_800);
        assert_eq!(
            live.group_selection_history["bal-Main-auto"]
                .switch_timestamps
                .len(),
            0
        );
    }

    #[test]
    fn resolve_priority_group_testing_url_prefers_balancer_then_section_health_url() {
        let mut store = crate::store::RouterStoreData::default();
        store.balancers.push(crate::store::BalancerConfig {
            id: "prio-custom".to_string(),
            balancer_type: "priority".to_string(),
            testing_url: "https://probe.example/custom".to_string(),
            ..Default::default()
        });
        store.balancers.push(crate::store::BalancerConfig {
            id: "prio-empty".to_string(),
            balancer_type: "priority".to_string(),
            testing_url: String::new(),
            ..Default::default()
        });
        store.sections.push(crate::store::RoutingSection {
            id: "sec-hyphen".to_string(),
            section_health_url: "https://fallback.example/204".to_string(),
            balancer_refs: vec!["prio-custom".to_string(), "prio-empty".to_string()],
            ..Default::default()
        });
        store.sections.push(crate::store::RoutingSection {
            id: "sec".to_string(),
            section_health_url: String::new(),
            ..Default::default()
        });

        assert_eq!(
            resolve_priority_group_testing_url(&store, "bal-sec-hyphen-prio-custom").as_deref(),
            Some("https://probe.example/custom")
        );
        assert_eq!(
            resolve_priority_group_testing_url(&store, "bal-sec-hyphen-prio-empty").as_deref(),
            Some("https://fallback.example/204")
        );
        assert_eq!(
            resolve_priority_group_testing_url(&store, "bal-sec-unknown"),
            None
        );
        assert_eq!(
            resolve_priority_group_testing_url(&store, "sel-sec-hyphen"),
            None
        );
    }

    #[test]
    fn resolve_wan_probe_targets_avoids_doh_blocked_ports_and_honors_custom_hosts() {
        let defaults_blocked = resolve_wan_probe_targets(&[], true);
        assert!(
            defaults_blocked
                .iter()
                .all(|a| !(a.ip() == IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)) && a.port() == 443))
        );
        assert!(defaults_blocked.contains(&SocketAddr::new(
            IpAddr::V4(Ipv4Addr::new(77, 88, 55, 242)),
            443
        )));
        assert!(
            defaults_blocked.contains(&SocketAddr::new(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), 80))
        );
        assert!(
            defaults_blocked.contains(&SocketAddr::new(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)), 53))
        );

        let custom = vec!["77.88.44.242".to_string(), "1.1.1.1:443".to_string()];
        let resolved_custom = resolve_wan_probe_targets(&custom, true);
        assert!(resolved_custom.contains(&SocketAddr::new(
            IpAddr::V4(Ipv4Addr::new(77, 88, 44, 242)),
            443
        )));
        assert!(
            resolved_custom.contains(&SocketAddr::new(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), 80))
        );
        assert!(
            !resolved_custom.contains(&SocketAddr::new(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), 443))
        );
    }

    #[test]
    fn plan_dns_escalation_requires_sustained_failures_and_wait_after_flush() {
        // Recovering DNS probe (`fail_streak == 0` while hysteresis still catches up) must never flush.
        assert_eq!(
            plan_dns_escalation(1000, 0, 0, false, false, true),
            DnsEscalationStep::Wait
        );
        // Fresh failure window > 90s since last flush -> L1 flush first.
        assert_eq!(
            plan_dns_escalation(1000, 900, 3, false, false, true),
            DnsEscalationStep::Flush
        );
        // Right after flush (since_flush < 30s or low streak) -> wait cleanly.
        assert_eq!(
            plan_dns_escalation(1020, 1000, 3, false, false, true),
            DnsEscalationStep::Wait
        );
        assert_eq!(
            plan_dns_escalation(1035, 1000, 4, false, false, true),
            DnsEscalationStep::Wait
        );
        // Sustained failure (>= 30s after flush & streak >= 5) -> L3 restart.
        assert_eq!(
            plan_dns_escalation(1035, 1000, 5, false, false, true),
            DnsEscalationStep::L3Restart
        );
        // During LKG observation window, rollback requires >= 45s after flush & streak >= 6.
        assert_eq!(
            plan_dns_escalation(1035, 1000, 5, true, false, true),
            DnsEscalationStep::L3Restart
        );
        assert_eq!(
            plan_dns_escalation(1045, 1000, 6, true, false, true),
            DnsEscalationStep::L4Rollback
        );
    }

    #[test]
    fn test_section_fail_policy_transitions_direct_block_and_recovery() {
        let mut st = SectionFailPolicyState::default();
        let default_t = SectionFailPolicyThresholds {
            fail_threshold: 3,
            recover_threshold: 2,
            cooldown_secs: 60,
        };
        let fast_t = SectionFailPolicyThresholds {
            fail_threshold: 1,
            recover_threshold: 2,
            cooldown_secs: 60,
        };
        let instant_t = SectionFailPolicyThresholds {
            fail_threshold: 1,
            recover_threshold: 1,
            cooldown_secs: 0,
        };

        // Fails 1 & 2 (< threshold 3): do not trip yet.
        assert_eq!(
            evaluate_section_fail_policy_step(
                &mut st,
                "bal-vpn-Stability",
                "direct",
                false,
                Some(true),
                default_t,
                100,
            ),
            SectionFailPolicyAction::None
        );
        assert_eq!(st.fail_streak, 1);
        assert!(!st.tripped);

        assert_eq!(
            evaluate_section_fail_policy_step(
                &mut st,
                "bal-vpn-Stability",
                "direct",
                false,
                Some(true),
                default_t,
                115,
            ),
            SectionFailPolicyAction::None
        );
        assert_eq!(st.fail_streak, 2);

        // Fail 3 with direct_ok == Some(false) (WAN offline): veto switching to direct.
        assert_eq!(
            evaluate_section_fail_policy_step(
                &mut st,
                "bal-vpn-Stability",
                "direct",
                false,
                Some(false),
                default_t,
                130,
            ),
            SectionFailPolicyAction::None
        );
        assert!(!st.tripped);

        // Fail 4 with direct_ok == Some(true): trip Fail-Open to direct and remember target.
        assert_eq!(
            evaluate_section_fail_policy_step(
                &mut st,
                "bal-vpn-Stability",
                "direct",
                false,
                Some(true),
                default_t,
                145,
            ),
            SectionFailPolicyAction::ActivateFallback {
                target: "direct".to_string()
            }
        );
        assert!(st.tripped);
        assert_eq!(st.original_target, "bal-vpn-Stability");

        // Tripped failure resets recovery streak.
        assert_eq!(
            evaluate_section_fail_policy_step(
                &mut st, "direct", "direct", false, None, default_t, 175,
            ),
            SectionFailPolicyAction::None
        );
        assert_eq!(st.recover_streak, 0);

        // 1st healthy probe: need 2 consecutive successes.
        assert_eq!(
            evaluate_section_fail_policy_step(
                &mut st, "direct", "direct", true, None, default_t, 205,
            ),
            SectionFailPolicyAction::None
        );
        assert_eq!(st.recover_streak, 1);

        // 2nd healthy probe: restore original target.
        assert_eq!(
            evaluate_section_fail_policy_step(
                &mut st, "direct", "direct", true, None, default_t, 235,
            ),
            SectionFailPolicyAction::RestoreOriginal {
                target: "bal-vpn-Stability".to_string()
            }
        );
        assert!(!st.tripped);
        assert_eq!(st.last_switch_ts, 235);

        // Fail within cooldown (235 + 15 < 235 + 60) even after threshold reached -> suppressed.
        assert_eq!(
            evaluate_section_fail_policy_step(
                &mut st,
                "bal-vpn-Stability",
                "direct",
                false,
                None,
                fast_t,
                250,
            ),
            SectionFailPolicyAction::None
        );
        assert!(!st.tripped);

        // After cooldown (300 - 235 >= 60), direct_ok == None (check_direct=false) trips cleanly.
        assert_eq!(
            evaluate_section_fail_policy_step(
                &mut st,
                "bal-vpn-Stability",
                "direct",
                false,
                None,
                fast_t,
                300,
            ),
            SectionFailPolicyAction::ActivateFallback {
                target: "direct".to_string()
            }
        );
        assert!(st.tripped);

        // Fail-Closed (`block`) ignores direct_ok=Some(false) and still trips to `block`.
        let mut st_block = SectionFailPolicyState::default();
        assert_eq!(
            evaluate_section_fail_policy_step(
                &mut st_block,
                "node-1",
                "block",
                false,
                Some(false),
                instant_t,
                100,
            ),
            SectionFailPolicyAction::ActivateFallback {
                target: "block".to_string()
            }
        );
        assert_eq!(
            evaluate_section_fail_policy_step(
                &mut st_block,
                "block",
                "block",
                true,
                None,
                instant_t,
                130,
            ),
            SectionFailPolicyAction::RestoreOriginal {
                target: "node-1".to_string()
            }
        );
    }

    #[test]
    fn test_is_delay_probe_response_ok() {
        assert!(CoreManager::is_delay_probe_response_ok(
            &json!({ "delay": 124 })
        ));
        assert!(!CoreManager::is_delay_probe_response_ok(
            &json!({ "delay": 0 })
        ));
        assert!(!CoreManager::is_delay_probe_response_ok(
            &json!({ "message": "Service Unavailable" })
        ));
    }

    #[test]
    fn test_watchdog_ebpf_mac_policy_sync_only_pushes_on_change_and_respects_cooldown() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("build tokio rt");
        rt.block_on(async {
            let _clash_guard = CoreManager::test_clash_cred_lock().lock().await;
            use std::sync::Mutex;
            use std::sync::atomic::{AtomicUsize, Ordering};
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            use tokio::net::TcpListener;

            let dir = std::env::temp_dir().join(format!(
                "tachyon_wd_ebpf_mac_{}_{:08x}",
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
                d.settings.proxy_mode = "ebpf".into();
                d.settings.selective_tproxy = false;
                d.settings.excluded_ips = vec!["02:aa:bb:cc:dd:ee".into()];
                d.settings.core_config_path = cfg_file.to_string_lossy().to_string();
                d.settings.clash_api_addr = format!("127.0.0.1:{port}");
                d.settings.clash_api_secret.clear();
            }
            let mgr = CoreManager::new(Arc::clone(&state));
            CoreManager::invalidate_clash_cred_cache();

            let put_count = Arc::new(AtomicUsize::new(0));
            let last_body = Arc::new(Mutex::new(String::new()));
            let put_srv = Arc::clone(&put_count);
            let body_srv = Arc::clone(&last_body);
            let srv = tokio::spawn(async move {
                while let Ok((mut stream, _)) = listener.accept().await {
                    let put_srv = Arc::clone(&put_srv);
                    let body_srv = Arc::clone(&body_srv);
                    tokio::spawn(async move {
                        let mut buf = vec![0u8; 32768];
                        let n = stream.read(&mut buf).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let line0 = req.lines().next().unwrap_or("");
                        let body = req.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");
                        let resp = if line0.starts_with("PUT /tachyon/ebpf/policy ") {
                            put_srv.fetch_add(1, Ordering::AcqRel);
                            *body_srv.lock().unwrap() = body.to_string();
                            let ok_body = r#"{"ok":true}"#;
                            format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                ok_body.len(),
                                ok_body
                            )
                        } else {
                            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                                .to_string()
                        };
                        let _ = stream.write_all(resp.as_bytes()).await;
                    });
                }
            });

            let arp_v1 = "IP address HW type Flags HW address Mask Device\n\
                          10.200.1.77 0x1 0x2 02:aa:bb:cc:dd:ee * br-lan\n";
            let arp_v2 = "IP address HW type Flags HW address Mask Device\n\
                          10.200.1.88 0x1 0x2 02:aa:bb:cc:dd:ee * br-lan\n";

            // First tick pushes initial resolved MAC policy.
            assert!(
                sync_ebpf_mac_policy_if_changed_with_tables(
                    &mgr,
                    true,
                    1000,
                    false,
                    Some((arp_v1, ""))
                )
                .await
            );
            assert_eq!(put_count.load(Ordering::Acquire), 1);
            let parsed_v1: Value = serde_json::from_str(&last_body.lock().unwrap()).unwrap();
            assert!(
                parsed_v1["clients"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|c| c["cidr"] == "10.200.1.77/32" && c["action"] == "direct")
            );

            // Within 60s cooldown, even a changed IP is skipped.
            assert!(
                !sync_ebpf_mac_policy_if_changed_with_tables(
                    &mgr,
                    true,
                    1030,
                    false,
                    Some((arp_v2, ""))
                )
                .await
            );
            assert_eq!(put_count.load(Ordering::Acquire), 1);

            // After 60s cooldown with unchanged ARP, no PUT is sent.
            assert!(
                !sync_ebpf_mac_policy_if_changed_with_tables(
                    &mgr,
                    true,
                    1061,
                    false,
                    Some((arp_v1, ""))
                )
                .await
            );
            assert_eq!(put_count.load(Ordering::Acquire), 1);

            // After another 60s cooldown with changed ARP IP, updated policy is pushed.
            assert!(
                sync_ebpf_mac_policy_if_changed_with_tables(
                    &mgr,
                    true,
                    1122,
                    false,
                    Some((arp_v2, ""))
                )
                .await
            );
            assert_eq!(put_count.load(Ordering::Acquire), 2);
            let parsed_v2: Value = serde_json::from_str(&last_body.lock().unwrap()).unwrap();
            assert!(
                parsed_v2["clients"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|c| c["cidr"] == "10.200.1.88/32" && c["action"] == "direct")
            );

            srv.abort();
            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    #[test]
    fn single_scheduler_skips_legacy_dns_escalations_when_self_heal_active_or_observe() {
        use crate::self_heal::SelfHealMode;

        assert!(!should_run_non_overlapping_watchdog_recovery(
            SelfHealMode::Observe
        ));
        assert!(should_run_non_overlapping_watchdog_recovery(
            SelfHealMode::SafeAuto
        ));
        assert!(should_run_non_overlapping_watchdog_recovery(
            SelfHealMode::FullAuto
        ));

        assert!(!should_run_legacy_watchdog_escalations(
            true,
            SelfHealMode::SafeAuto
        ));
        assert!(!should_run_legacy_watchdog_escalations(
            true,
            SelfHealMode::FullAuto
        ));
        assert!(!should_run_legacy_watchdog_escalations(
            false,
            SelfHealMode::Observe
        ));
        assert!(should_run_legacy_watchdog_escalations(
            false,
            SelfHealMode::SafeAuto
        ));

        // Observe performs no DNS action at all, even during LKG observation failure.
        assert_eq!(
            plan_watchdog_dns_action(
                false,
                SelfHealMode::Observe,
                500,
                100,
                10,
                true,
                false,
                true
            ),
            WatchdogDnsAction::Wait
        );
        // Active self_heal suppresses legacy Flush and L3Restart so it never double-acts.
        assert_eq!(
            plan_watchdog_dns_action(
                true,
                SelfHealMode::SafeAuto,
                500,
                100,
                5,
                false,
                false,
                true
            ),
            WatchdogDnsAction::Wait
        );
        assert_eq!(
            plan_watchdog_dns_action(
                true,
                SelfHealMode::FullAuto,
                140,
                100,
                5,
                false,
                false,
                true
            ),
            WatchdogDnsAction::Wait
        );
        // Non-overlapping LKG rollback stays available even when since_flush > 90s.
        assert_eq!(
            plan_watchdog_dns_action(true, SelfHealMode::FullAuto, 500, 100, 6, true, false, true),
            WatchdogDnsAction::L4Rollback
        );
    }

    #[test]
    fn format_self_heal_outcome_treats_unresolved_as_failure() {
        let unresolved = crate::diagnostics::VerifiedFixResult {
            ok: false,
            fix_id: "flush_core_dns".into(),
            risk_tier: "safe".into(),
            dry_run: false,
            message: "DNS still failing".into(),
            before_healthy: false,
            after_healthy: false,
            before_findings: 1,
            after_findings: 1,
            rolled_back: false,
            cooldown_blocked: false,
            duration_ms: 100,
            target_resolved: false,
            cooldown_remaining_secs: 0,
            new_critical_findings: 0,
            label: "Flush DNS".into(),
            trigger: "auto".into(),
            status: "unresolved".into(),
            preview: None,
        };
        let (ok, label, detail) = format_self_heal_outcome(&Ok(unresolved));
        assert!(!ok);
        assert_eq!(label, "UNRESOLVED");
        assert!(detail.contains("DNS still failing"));

        // Defensive guard: even if ok were somehow true, non-resolved status is rejected.
        let inconsistent = crate::diagnostics::VerifiedFixResult {
            ok: true,
            status: "unresolved".into(),
            ..Default::default()
        };
        let (ok2, label2, _) = format_self_heal_outcome(&Ok(inconsistent));
        assert!(!ok2);
        assert_eq!(label2, "UNRESOLVED");

        let resolved = crate::diagnostics::VerifiedFixResult {
            ok: true,
            status: "resolved".into(),
            ..Default::default()
        };
        let (ok3, label3, _) = format_self_heal_outcome(&Ok(resolved));
        assert!(ok3);
        assert_eq!(label3, "RESOLVED");
    }

    #[tokio::test]
    async fn cached_bootstrap_dns_broken_respects_ttl_and_classification() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let dir = std::env::temp_dir().join(format!(
            "tachyon_wd_bs_probe_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
        let core = CoreManager::new(Arc::clone(&state));
        let servers = vec!["77.88.8.8".to_string(), "1.1.1.1".to_string()];
        let calls = Arc::new(AtomicUsize::new(0));

        // Healthy DNS with <3 upstream errors never probes.
        let c0 = Arc::clone(&calls);
        assert!(
            !cached_bootstrap_dns_broken_with(&core, 1000, true, true, 2, &servers, "", |_, _| {
                c0.fetch_add(1, Ordering::AcqRel);
                async { Vec::new() }
            })
            .await
        );
        assert_eq!(calls.load(Ordering::Acquire), 0);

        // WAN down suppresses probe even when DNS is unhealthy.
        let c1 = Arc::clone(&calls);
        assert!(
            !cached_bootstrap_dns_broken_with(
                &core,
                1000,
                false,
                false,
                9,
                &servers,
                "",
                |_, _| {
                    c1.fetch_add(1, Ordering::AcqRel);
                    async { Vec::new() }
                }
            )
            .await
        );
        assert_eq!(calls.load(Ordering::Acquire), 0);

        // Empty bootstrap list returns false without probing.
        let c_empty = Arc::clone(&calls);
        assert!(
            !cached_bootstrap_dns_broken_with(&core, 1000, true, false, 5, &[], "", |_, _| {
                c_empty.fetch_add(1, Ordering::AcqRel);
                async { Vec::new() }
            })
            .await
        );
        assert_eq!(calls.load(Ordering::Acquire), 0);

        // First unhealthy tick probes: unreachable + fakeip_loop => broken == true.
        let c2 = Arc::clone(&calls);
        let broken1 =
            cached_bootstrap_dns_broken_with(&core, 1000, true, false, 5, &servers, "", |_, _| {
                c2.fetch_add(1, Ordering::AcqRel);
                async {
                    vec![
                        BootstrapProbeOutcome {
                            reachable: false,
                            fakeip_loop: false,
                        },
                        BootstrapProbeOutcome {
                            reachable: true,
                            fakeip_loop: true,
                        },
                    ]
                }
            })
            .await;
        assert!(broken1);
        assert_eq!(calls.load(Ordering::Acquire), 1);

        // Within 120s TTL: returns cached true without re-probing.
        let c3 = Arc::clone(&calls);
        let broken_cached =
            cached_bootstrap_dns_broken_with(&core, 1119, true, false, 5, &servers, "", |_, _| {
                c3.fetch_add(1, Ordering::AcqRel);
                async { Vec::new() }
            })
            .await;
        assert!(broken_cached);
        assert_eq!(calls.load(Ordering::Acquire), 1);

        // At 120s TTL boundary: re-probes; one healthy server => false.
        let c4 = Arc::clone(&calls);
        let broken2 =
            cached_bootstrap_dns_broken_with(&core, 1120, true, false, 5, &servers, "", |_, _| {
                c4.fetch_add(1, Ordering::AcqRel);
                async {
                    vec![
                        BootstrapProbeOutcome {
                            reachable: false,
                            fakeip_loop: false,
                        },
                        BootstrapProbeOutcome {
                            reachable: true,
                            fakeip_loop: false,
                        },
                    ]
                }
            })
            .await;
        assert!(!broken2);
        assert_eq!(calls.load(Ordering::Acquire), 2);

        // Healthy recovery clears a previously cached broken flag.
        core.watchdog.lock().await.cached_dns_bootstrap_broken = true;
        let c5 = Arc::clone(&calls);
        assert!(
            !cached_bootstrap_dns_broken_with(&core, 1130, true, true, 0, &servers, "", |_, _| {
                c5.fetch_add(1, Ordering::AcqRel);
                async { Vec::new() }
            })
            .await
        );
        assert!(!core.watchdog.lock().await.cached_dns_bootstrap_broken);
        assert_eq!(calls.load(Ordering::Acquire), 2);

        // Upstream error burst (>= 3) triggers probe even while dns_healthy is still true.
        let c6 = Arc::clone(&calls);
        let broken3 =
            cached_bootstrap_dns_broken_with(&core, 1240, true, true, 3, &servers, "", |_, _| {
                c6.fetch_add(1, Ordering::AcqRel);
                async {
                    vec![BootstrapProbeOutcome {
                        reachable: false,
                        fakeip_loop: false,
                    }]
                }
            })
            .await;
        assert!(broken3);
        assert_eq!(calls.load(Ordering::Acquire), 3);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "monitoring-full")]
    #[test]
    fn test_ai_proxy_health_candidates_ignore_inactive_unselected_and_builtins() {
        let mut store = crate::store::RouterStoreData::empty_base();
        store.sections.push(crate::store::RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            active_selected_tag: "healthy_active".to_string(),
            ..Default::default()
        });
        store.sections.push(crate::store::RoutingSection {
            id: "YT".to_string(),
            enabled: true,
            action: "desync".to_string(),
            connection_type: "desync".to_string(),
            active_selected_tag: "desync-yt".to_string(),
            ..Default::default()
        });
        let live_outbounds = vec![
            crate::store::OutboundHealthEntry {
                tag: "dead_unused_sub0".to_string(),
                ..Default::default()
            },
            crate::store::OutboundHealthEntry {
                tag: "block-out".to_string(),
                ..Default::default()
            },
            crate::store::OutboundHealthEntry {
                tag: "dns-out".to_string(),
                ..Default::default()
            },
            crate::store::OutboundHealthEntry {
                tag: "desync-yt".to_string(),
                ..Default::default()
            },
            crate::store::OutboundHealthEntry {
                tag: "sel-Main".to_string(),
                selected: Some("healthy_active".to_string()),
                ..Default::default()
            },
            crate::store::OutboundHealthEntry {
                tag: "healthy_active".to_string(),
                ..Default::default()
            },
        ];

        let cands = crate::diagnostics::collect_live_selected_proxy_tags(&live_outbounds, &store);
        assert_eq!(cands, vec!["healthy_active".to_string()]);

        // Empty active selection must yield zero candidates (never fall back to index [0])
        let empty_store = crate::store::RouterStoreData::empty_base();
        let empty_cands = crate::diagnostics::collect_live_selected_proxy_tags(
            &live_outbounds[..4],
            &empty_store,
        );
        assert!(empty_cands.is_empty());
    }

    #[test]
    fn test_empty_subs_ignores_disabled_auto_update_subscriptions() {
        let mut store = crate::store::RouterStoreData::empty_base();
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "sub_manual".to_string(),
            enabled: true,
            source_type: "subscription".to_string(),
            subscription_update_enabled: false,
            ..Default::default()
        });
        assert_eq!(count_auto_update_empty_subscriptions(&store), 0);

        store.outbound_sources.push(crate::store::OutboundSource {
            id: "sub_auto".to_string(),
            enabled: true,
            source_type: "subscription".to_string(),
            subscription_update_enabled: true,
            ..Default::default()
        });
        assert_eq!(count_auto_update_empty_subscriptions(&store), 1);
    }

    #[cfg(not(feature = "monitoring-full"))]
    #[tokio::test]
    async fn probe_bootstrap_servers_light_succeeds_against_mock_listener() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let accept_task = tokio::spawn(async move {
            let _ = listener.accept().await;
        });
        let outcomes = probe_bootstrap_servers_light(&[format!("tls://127.0.0.1:{port}")]).await;
        let _ = accept_task.await;
        assert_eq!(outcomes.len(), 1);
        assert!(outcomes[0].reachable);
        assert!(!outcomes[0].fakeip_loop);
    }
}
