use super::*;

pub const DESYNC_DEGRADATION_FAIL_THRESHOLD: u32 = 2;
pub const DESYNC_DEGRADATION_RECOVERY_THRESHOLD: u32 = 2;
pub const DESYNC_DEGRADATION_MIN_BPS: u64 = 262_144;
pub const DESYNC_HEALTHY_BULK_BPS: u64 = 307_200;
pub const DESYNC_ACTIVE_DEMAND_MIN_BYTES: u64 = 16_384;
pub const DESYNC_ACTIVE_DEMAND_MIN_AGE_MS: i64 = 2_500;
pub const DESYNC_STALL_MIN_BYTES: u64 = 12_288;
pub const DESYNC_STALL_MAX_BYTES: u64 = 32_768;
pub const DESYNC_RECOVERY_SHAPED_MIN_BPS: u64 = 204_800;
pub const DESYNC_RECOVERY_SHAPED_MIN_RTT_MS: u64 = 180;
pub const DESYNC_BACKUP_IDLE_MAX_BPS: u64 = 32_768;
pub const DESYNC_BACKUP_IDLE_TICKS_REQUIRED: u32 = 2;
pub const DESYNC_RECOVERY_DEFERRAL_CAP_SECS: i64 = 1_800;
pub const DESYNC_HEALTHY_STEP_RESET_SECS: i64 = 1_800;
pub const DESYNC_DEGRADATION_PROBE_COOLDOWN_SECS: i64 = 15;
pub const DESYNC_DEGRADATION_HEALTHY_PROBE_BACKOFF_SECS: i64 = 60;
pub const DESYNC_DEGRADATION_RESET_STALLED_MS: u64 = 5_000;
pub const DESYNC_QUARANTINE_LADDER_SECS: [i64; 4] = [120, 900, 2_700, 7_200];
pub(super) const DESYNC_CONN_TRACK_CAP: usize = 512;
pub(super) const DESYNC_GROUP_TRACK_CAP: usize = 64;
pub(super) const DESYNC_VERIFIED_IDLE_CAP: usize = 128;
pub(super) const DESYNC_PROBE_CACHE_CAP: usize = 128;
pub(super) const DESYNC_VERIFIED_BULK_HOSTS_CAP: usize = 128;
pub(super) const DESYNC_VERIFIED_BULK_MIN_BYTES: u64 = 65_536;

#[derive(Debug, Clone, Default)]
pub struct NodeDesyncTelemetry {
    pub stall_count: u32,
    pub truncated_responses: u32,
    pub avg_throughput_bps: Option<u64>,
    pub handshake_ok: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum DesyncSuspectKind {
    Cap16kStall = 0,
    FlightError = 1,
    Throttle = 2,
    ShortCompleted = 3,
}

#[derive(Debug, Clone, Default)]
pub struct PriorityDesyncFailoverState {
    pub consecutive_degraded: HashMap<String, u32>,
    pub consecutive_healthy: HashMap<String, u32>,
    pub on_backup: bool,
    pub last_reason: Option<String>,
    pub override_selector: Option<String>,
    pub override_target: Option<String>,
    pub override_section_id: Option<String>,
    pub restore_target: Option<String>,
    pub is_balancer_group: bool,
    pub override_since_unix: i64,
    pub quarantine_until_unix: i64,
    pub quarantine_step: usize,
    pub last_recovered_unix: i64,
    pub degraded_host_port: Option<(String, u16)>,
    pub degraded_by_connect_err: bool,
    pub degraded_by_shaping: bool,
    pub last_control_target: Option<(String, u16)>,
    pub last_seen_host_port: Option<(String, u16)>,
    pub pending_suspect: Option<(String, u16, u8)>,
    pub last_recovery_probe_unix: i64,
    pub recovery_probes_passed_at_unix: Option<i64>,
    pub backup_idle_streak: u32,
    pub failover_health_desync_total: u64,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesyncProbeVerdict {
    Healthy,
    CleanMediaClosedShort,
    Degraded(String),
    Inconclusive,
}

#[derive(Debug, Clone)]
pub(super) struct DesyncSuspectTarget {
    conn_id: Option<(String, u64)>,
    group_tag: String,
    node: String,
    host: String,
    port: u16,
    kind: DesyncSuspectKind,
}

#[derive(Debug, Clone)]
pub(super) struct DesyncConnSample {
    outbound: String,
    window_download: u64,
    window_observed_at_ms: i64,
    first_seen_at_ms: i64,
}

#[derive(Debug, Clone)]
pub(super) struct DesyncProbeCacheEntry {
    last_probed_ms: i64,
    verdict: DesyncProbeVerdict,
}

#[derive(Debug, Default)]
pub(super) struct DesyncRuntimeTelemetryTracker {
    pub(super) last_core_pid: Option<u64>,
    pub(super) last_core_uptime_secs: Option<u64>,
    pub(super) prev_conns: HashMap<String, DesyncConnSample>,
    pub(super) verified_idle_conns: HashMap<String, u64>,
    pub(super) prev_health_desync: Option<(u64, u64, u64)>,
    pub(super) last_seen_flight_id: u64,
    pub(super) last_seen_flight_ms: u64,
    pub(super) prev_anomalies: HashMap<(String, String), (u32, u32, u32)>,
    pub(super) probe_cache: HashMap<(String, String, u16), DesyncProbeCacheEntry>,
    pub(super) last_control_targets: HashMap<String, (String, u16)>,
    pub(super) last_seen_targets: HashMap<String, (String, u16)>,
    pub(super) verified_bulk_hosts: HashSet<String>,
    pub(super) verified_bulk_order: VecDeque<String>,
}

impl DesyncRuntimeTelemetryTracker {
    pub(super) fn reset(&mut self) {
        self.prev_conns.clear();
        self.verified_idle_conns.clear();
        self.prev_health_desync = None;
        self.last_seen_flight_id = 0;
        self.last_seen_flight_ms = 0;
        self.prev_anomalies.clear();
        self.probe_cache.clear();
        self.last_control_targets.clear();
        self.last_seen_targets.clear();
        self.verified_bulk_hosts.clear();
        self.verified_bulk_order.clear();
    }

    pub(super) fn sync_core_identity(&mut self, health_val: Option<&Value>) -> bool {
        let Some(h) = health_val else {
            return false;
        };
        let pid = h
            .pointer("/config_state/pid")
            .and_then(Value::as_u64)
            .filter(|p| *p > 0);
        let uptime = h.get("uptime_secs").and_then(Value::as_u64);
        let pid_changed = pid.is_some() && self.last_core_pid.is_some_and(|p| Some(p) != pid);
        let uptime_dropped = pid.is_none()
            && uptime.is_some()
            && self
                .last_core_uptime_secs
                .is_some_and(|u| uptime.is_some_and(|cur| cur.saturating_add(2) < u));
        let restarted = pid_changed || uptime_dropped;
        if restarted {
            self.reset();
        }
        if pid.is_some() {
            self.last_core_pid = pid;
        }
        if uptime.is_some() {
            self.last_core_uptime_secs = uptime;
        }
        restarted
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct RuntimePriorityMetadata {
    source_path: String,
    source_mtime_ns: u128,
    tiers_by_group: HashMap<String, Vec<Vec<String>>>,
    selectors: HashMap<String, (Vec<String>, String)>,
    desync_tags: HashSet<String>,
}

#[derive(Debug, Clone)]
pub(super) struct EligibleSectionPlan {
    sel_tag: String,
    has_balancer: bool,
    active_selected_tag: String,
}

#[derive(Debug, Clone, Default)]
pub(super) struct DesyncEligibilityCache {
    store_gen: u64,
    sections_fp: u64,
    config_path: String,
    config_mtime_ns: u128,
    enabled: bool,
    has_eligible_section: bool,
    has_any_balancer: bool,
    eligible_sections: Vec<EligibleSectionPlan>,
}

pub(super) static HAS_ACTIVE_DESYNC_OVERRIDE: AtomicBool = AtomicBool::new(false);

pub(super) fn has_active_desync_override() -> bool {
    HAS_ACTIVE_DESYNC_OVERRIDE.load(Ordering::Acquire)
}

pub(super) fn refresh_has_active_desync_override_locked(
    guard: &HashMap<String, PriorityDesyncFailoverState>,
) {
    let any = guard.values().any(|s| s.override_target.is_some());
    HAS_ACTIVE_DESYNC_OVERRIDE.store(any, Ordering::Release);
}

pub(super) fn clear_override_fields(st: &mut PriorityDesyncFailoverState) {
    st.override_selector = None;
    st.override_target = None;
    st.override_section_id = None;
    st.restore_target = None;
    st.is_balancer_group = false;
    st.degraded_host_port = None;
    st.degraded_by_connect_err = false;
    st.degraded_by_shaping = false;
    st.pending_suspect = None;
    st.recovery_probes_passed_at_unix = None;
    st.backup_idle_streak = 0;
    st.failover_health_desync_total = 0;
    st.on_backup = false;
}

pub(super) fn fnv1a_update(hash: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *hash ^= u64::from(b);
        *hash = hash.wrapping_mul(0x100000001b3);
    }
    *hash ^= 0xff;
    *hash = hash.wrapping_mul(0x100000001b3);
}

pub(super) fn compute_sections_desync_fingerprint(store: &crate::store::RouterStoreData) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    fnv1a_update(
        &mut h,
        &[u8::from(
            store.settings.priority_desync_degradation_failover,
        )],
    );
    fnv1a_update(&mut h, store.settings.core_config_path.as_bytes());
    for sec in &store.sections {
        fnv1a_update(&mut h, &[u8::from(sec.enabled)]);
        fnv1a_update(&mut h, sec.id.as_bytes());
        fnv1a_update(&mut h, sec.active_selected_tag.as_bytes());
        fnv1a_update(&mut h, sec.section_selection_mode.as_bytes());
        fnv1a_update(&mut h, sec.connection_type.as_bytes());
        for b in &sec.balancer_refs {
            fnv1a_update(&mut h, b.as_bytes());
        }
        for s in &sec.outbound_source_refs {
            fnv1a_update(&mut h, s.as_bytes());
        }
        for sr in &sec.section_refs {
            fnv1a_update(&mut h, sr.as_bytes());
        }
    }
    h
}

pub(super) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub(super) fn parse_iso8601_utc_millis(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if s.len() < 19 {
        return None;
    }
    let bytes = s.as_bytes();
    if bytes.get(4) != Some(&b'-')
        || bytes.get(7) != Some(&b'-')
        || !matches!(bytes.get(10), Some(b'T' | b't' | b' '))
        || bytes.get(13) != Some(&b':')
        || bytes.get(16) != Some(&b':')
    {
        return None;
    }
    let year: i64 = s.get(0..4)?.parse().ok()?;
    let month: i64 = s.get(5..7)?.parse().ok()?;
    let day: i64 = s.get(8..10)?.parse().ok()?;
    let hour: i64 = s.get(11..13)?.parse().ok()?;
    let min: i64 = s.get(14..16)?.parse().ok()?;
    let sec: i64 = s.get(17..19)?.parse().ok()?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&min)
        || !(0..=60).contains(&sec)
    {
        return None;
    }
    let mut rest = &s[19..];
    let mut sub_ms: i64 = 0;
    if let Some(after_dot) = rest.strip_prefix('.') {
        let digits_len = after_dot.bytes().take_while(|b| b.is_ascii_digit()).count();
        let frac = &after_dot[..digits_len];
        if !frac.is_empty() {
            let mut ms_chars = [b'0'; 3];
            for (idx, b) in frac.bytes().take(3).enumerate() {
                ms_chars[idx] = b;
            }
            sub_ms = std::str::from_utf8(&ms_chars).ok()?.parse().ok()?;
        }
        rest = &after_dot[digits_len..];
    }
    let tz_offset_secs: i64 = if rest.is_empty() || rest == "Z" || rest == "z" {
        0
    } else if (rest.starts_with('+') || rest.starts_with('-')) && rest.len() >= 6 {
        let sign = if rest.starts_with('-') { -1i64 } else { 1i64 };
        let tz_h: i64 = rest.get(1..3)?.parse().ok()?;
        let tz_m: i64 = rest.get(4..6)?.parse().ok()?;
        sign * (tz_h * 3600 + tz_m * 60)
    } else {
        0
    };
    let days = days_from_civil(year, month, day);
    let total_secs = days
        .saturating_mul(86_400)
        .saturating_add(hour * 3600 + min * 60 + sec)
        .saturating_sub(tz_offset_secs);
    Some(total_secs.saturating_mul(1_000).saturating_add(sub_ms))
}

pub(super) fn split_host_and_optional_port(raw: &str) -> Option<(String, Option<u16>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('[')
        && let Some((h, port_str)) = rest.split_once("]:")
        && let Ok(port) = port_str.trim().parse::<u16>()
        && !h.trim().is_empty()
        && port > 0
    {
        return Some((h.trim().to_string(), Some(port)));
    }
    if let Some((h, port_str)) = trimmed.rsplit_once(':')
        && !h.contains(':')
        && let Ok(port) = port_str.trim().parse::<u16>()
        && !h.trim().is_empty()
        && port > 0
    {
        return Some((h.trim().to_string(), Some(port)));
    }
    Some((
        trimmed
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_string(),
        None,
    ))
}

pub(super) fn normalize_desync_host(host: &str) -> String {
    let clean = split_host_and_optional_port(host)
        .map(|(h, _)| h)
        .unwrap_or_else(|| host.trim().to_string());
    clean.trim_end_matches('.').to_ascii_lowercase()
}

pub(super) fn is_structural_segmented_cdn_host(host_lower: &str) -> bool {
    let first_label = host_lower.split('.').next().unwrap_or("");
    first_label.starts_with("rr") && first_label.contains("---sn-")
}

pub(super) fn record_verified_bulk_host(
    hosts: &mut HashSet<String>,
    order: &mut VecDeque<String>,
    host: &str,
) {
    let norm = normalize_desync_host(host);
    if norm.is_empty() || hosts.contains(&norm) {
        return;
    }
    while hosts.len() >= DESYNC_VERIFIED_BULK_HOSTS_CAP {
        if let Some(oldest) = order.pop_front() {
            hosts.remove(&oldest);
        } else {
            hosts.clear();
            break;
        }
    }
    hosts.insert(norm.clone());
    order.push_back(norm);
}

pub(super) fn is_short_root_media_edge_host(
    host: &str,
    verified_bulk_hosts: &HashSet<String>,
) -> bool {
    let h = normalize_desync_host(host);
    if h.is_empty() {
        return false;
    }
    is_structural_segmented_cdn_host(&h) || verified_bulk_hosts.contains(&h)
}

pub(super) fn is_cached_clean_media_closed_short(
    probe_cache: &HashMap<(String, String, u16), DesyncProbeCacheEntry>,
    group_tag: &str,
    norm_host: &str,
    port: u16,
) -> bool {
    probe_cache.iter().any(|((g, h, p), entry)| {
        g == group_tag
            && *p == port
            && normalize_desync_host(h) == norm_host
            && matches!(entry.verdict, DesyncProbeVerdict::CleanMediaClosedShort)
    })
}

pub(super) fn is_non_proxy_builtin_tag(tag: &str) -> bool {
    matches!(
        tag.trim().to_ascii_lowercase().as_str(),
        "direct"
            | "direct-out"
            | "block"
            | "reject"
            | "dns"
            | "dns-out"
            | "lo-direct-out"
            | "lan-direct-out"
    )
}

pub(super) fn parse_desync_host_port(host_raw: &str, dest_raw: &str) -> Option<(String, u16)> {
    let dest = split_host_and_optional_port(dest_raw).and_then(|(h, p)| p.map(|port| (h, port)));
    if let Some((host, host_port)) = split_host_and_optional_port(host_raw) {
        let port = host_port
            .or_else(|| dest.as_ref().map(|(_, p)| *p))
            .unwrap_or(443);
        return Some((host, port));
    }
    dest
}

pub(super) fn parse_conn_port(meta: Option<&Value>, dest_ip: &str, host: &str) -> u16 {
    if let Some(p) = meta.and_then(|m| m.get("destinationPort")).and_then(|v| {
        v.as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u16>().ok()))
    }) && p > 0
    {
        return p;
    }
    parse_desync_host_port(host, dest_ip)
        .map(|(_, p)| p)
        .unwrap_or(443)
}

pub(super) fn classify_desync_probe_outcome_internal(
    resp: &Value,
    host: &str,
    after_shaping_failover: bool,
    allow_media_closed_short: bool,
    verified_bulk_hosts: &HashSet<String>,
) -> DesyncProbeVerdict {
    let Some(outcome) = resp.get("outcome").and_then(Value::as_object) else {
        return DesyncProbeVerdict::Inconclusive;
    };
    let Some(ok) = outcome.get("ok").and_then(Value::as_bool) else {
        return DesyncProbeVerdict::Inconclusive;
    };
    let block_reason = outcome
        .get("block_reason")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let rtt_ms = outcome.get("rtt_ms").and_then(Value::as_u64).unwrap_or(0);
    if !ok {
        if block_reason.is_empty() || block_reason == "ok" {
            return DesyncProbeVerdict::Inconclusive;
        }
        if block_reason == "closed_short"
            && rtt_ms < 1_000
            && is_short_root_media_edge_host(host, verified_bulk_hosts)
        {
            return if allow_media_closed_short {
                DesyncProbeVerdict::Healthy
            } else {
                DesyncProbeVerdict::CleanMediaClosedShort
            };
        }
        return DesyncProbeVerdict::Degraded(block_reason);
    }
    let verified_32k = outcome
        .get("verified_32k")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !verified_32k {
        return DesyncProbeVerdict::Inconclusive;
    }
    let rx_wire_bytes = outcome
        .get("rx_wire_bytes")
        .and_then(Value::as_u64)
        .filter(|&b| b > 0);
    let rx_app_bytes = outcome
        .get("rx_app_bytes")
        .and_then(Value::as_u64)
        .filter(|&b| b > 0);
    let rx_bytes = rx_wire_bytes.or(rx_app_bytes).unwrap_or(0);
    if after_shaping_failover && rx_bytes > 0 && rtt_ms >= DESYNC_RECOVERY_SHAPED_MIN_RTT_MS {
        let rate_bps = rx_bytes.saturating_mul(1_000) / rtt_ms.max(1);
        if rate_bps < DESYNC_RECOVERY_SHAPED_MIN_BPS {
            return DesyncProbeVerdict::Degraded("throttled_probe".to_string());
        }
    }
    if rtt_ms >= 1_500 && rx_bytes > 0 {
        let rate_bps = rx_bytes.saturating_mul(1_000) / rtt_ms;
        if rate_bps < 16_384 {
            return DesyncProbeVerdict::Degraded("throttled_probe".to_string());
        }
    }
    DesyncProbeVerdict::Healthy
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn classify_desync_probe_outcome(resp: &Value) -> DesyncProbeVerdict {
    let host = resp.get("host").and_then(Value::as_str).unwrap_or("");
    let empty_bulk = HashSet::new();
    classify_desync_probe_outcome_internal(resp, host, false, false, &empty_bulk)
}

#[cfg(test)]
pub(crate) fn classify_desync_probe_outcome_with_bulk_hosts(
    resp: &Value,
    verified_bulk_hosts: &HashSet<String>,
) -> DesyncProbeVerdict {
    let host = resp.get("host").and_then(Value::as_str).unwrap_or("");
    classify_desync_probe_outcome_internal(resp, host, false, false, verified_bulk_hosts)
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn classify_desync_recovery_probe_outcome(
    resp: &Value,
    host: &str,
    after_shaping_failover: bool,
    allow_media_closed_short: bool,
) -> DesyncProbeVerdict {
    let empty_bulk = HashSet::new();
    classify_desync_probe_outcome_internal(
        resp,
        host,
        after_shaping_failover,
        allow_media_closed_short,
        &empty_bulk,
    )
}

pub(crate) fn lookup_desync_recipe_id(domains_val: Option<&Value>, host: &str) -> Option<u64> {
    let dv = domains_val?;
    let host_clean = host.trim().to_ascii_lowercase();
    if !host_clean.is_empty()
        && let Some(entries) = dv.get("domains").and_then(Value::as_array)
    {
        for entry in entries {
            let Some(rid) = entry.get("recipe_id").and_then(Value::as_u64) else {
                continue;
            };
            let raw_host = entry
                .get("host")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let base_host = raw_host
                .split('|')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            if !base_host.is_empty() && base_host == host_clean {
                return Some(rid);
            }
        }
        let mut best_parent: Option<(usize, u64)> = None;
        for entry in entries {
            let Some(rid) = entry.get("recipe_id").and_then(Value::as_u64) else {
                continue;
            };
            let raw_host = entry
                .get("host")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let base_host = raw_host
                .split('|')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            if !base_host.is_empty()
                && host_clean.ends_with(&format!(".{base_host}"))
                && best_parent.is_none_or(|(best_len, _)| base_host.len() > best_len)
            {
                best_parent = Some((base_host.len(), rid));
            }
        }
        if let Some((_, rid)) = best_parent {
            return Some(rid);
        }
    }
    if let Some(subnets) = dv
        .pointer("/diagnostics/subnet_profiles")
        .and_then(Value::as_array)
    {
        for item in subnets {
            if let Some(rid) = item.get("verified_tcp_recipe").and_then(Value::as_u64) {
                return Some(rid);
            }
        }
    }
    if let Some(stats) = dv
        .pointer("/diagnostics/recipe_stats")
        .and_then(Value::as_array)
    {
        let mut best: Option<(u64, u64)> = None;
        for item in stats {
            let wins = item
                .get("verified_wins")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            if wins > 0
                && let Some(rid) = item.get("id").and_then(Value::as_u64)
                && best.is_none_or(|(bw, _)| wins > bw)
            {
                best = Some((wins, rid));
            }
        }
        if let Some((_, rid)) = best {
            return Some(rid);
        }
    }
    None
}

pub(super) fn extract_priority_metadata_from_value(cfg: &Value) -> RuntimePriorityMetadata {
    let mut meta = RuntimePriorityMetadata::default();
    let Some(items) = cfg
        .get("outbounds")
        .or_else(|| cfg.get("upstreams"))
        .and_then(Value::as_array)
    else {
        return meta;
    };
    for item in items {
        let Some(tag) = item
            .get("tag")
            .or_else(|| item.get("id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let ty = item
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let mode = item
            .get("mode")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if ty == "desync" || tag.starts_with("desync-") || tag == "adaptive-desync-default" {
            meta.desync_tags.insert(tag.to_string());
        }
        if ty == "selector" {
            let members: Vec<String> = item
                .get("outbounds")
                .or_else(|| item.get("members"))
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
            let def = item
                .get("default")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("")
                .to_string();
            if !members.is_empty() {
                meta.selectors.insert(tag.to_string(), (members, def));
            }
            continue;
        }
        let is_priority_group = (ty == "urltest"
            && matches!(mode.as_str(), "priority" | "failover"))
            || matches!(ty.as_str(), "priority" | "fallback");
        if !is_priority_group {
            continue;
        }
        let mut tiers: Vec<Vec<String>> = Vec::new();
        if let Some(raw_tiers) = item
            .pointer("/balancer/tiers")
            .or_else(|| item.get("tiers"))
            .and_then(Value::as_array)
        {
            for tier in raw_tiers {
                if let Some(arr) = tier.as_array() {
                    let row: Vec<String> = arr
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect();
                    if !row.is_empty() {
                        tiers.push(row);
                    }
                }
            }
        }
        if tiers.is_empty()
            && let Some(members) = item
                .get("outbounds")
                .or_else(|| item.get("members"))
                .and_then(Value::as_array)
        {
            let flat: Vec<String> = members
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            if flat.len() >= 2 {
                tiers.push(vec![flat[0].clone()]);
                tiers.push(flat[1..].to_vec());
            }
        }
        if !tiers.is_empty() {
            meta.tiers_by_group.insert(tag.to_string(), tiers);
        }
    }
    meta
}

pub(super) fn is_desync_outbound_tag(tag: &str, desync_tags: &HashSet<String>) -> bool {
    desync_tags.contains(tag) || tag.starts_with("desync-") || tag == "adaptive-desync-default"
}

pub(super) fn build_desync_eligibility_plan(
    enabled: bool,
    sections: &[DesyncSectionSnap],
    runtime_meta: &RuntimePriorityMetadata,
    store_gen: u64,
    sections_fp: u64,
    cfg_path: String,
    cfg_mtime_ns: u128,
) -> DesyncEligibilityCache {
    let mut cache = DesyncEligibilityCache {
        store_gen,
        sections_fp,
        config_path: cfg_path,
        config_mtime_ns: cfg_mtime_ns,
        enabled,
        ..Default::default()
    };
    if !enabled {
        return cache;
    }

    let mut seen_sel_tags: HashSet<String> = HashSet::new();
    for sec in sections {
        if !sec.enabled {
            continue;
        }
        let sel_tag = format!("sel-{}", sec.id);
        let mut balancer_tags: Vec<String> = Vec::new();
        let auto_bal = format!("bal-{}-auto-failover", sec.id);
        if runtime_meta.tiers_by_group.contains_key(&auto_bal) {
            balancer_tags.push(auto_bal);
        }
        for bal_id in &sec.balancer_refs {
            let bal_tag = format!("bal-{}-{bal_id}", sec.id);
            if runtime_meta.tiers_by_group.contains_key(&bal_tag)
                && !balancer_tags.contains(&bal_tag)
            {
                balancer_tags.push(bal_tag);
            }
        }

        if !balancer_tags.is_empty() {
            let has_desync_bal = balancer_tags.iter().any(|btag| {
                runtime_meta.tiers_by_group.get(btag).is_some_and(|tiers| {
                    tiers.len() >= 2
                        && tiers.first().is_some_and(|t0| {
                            t0.iter()
                                .any(|n| is_desync_outbound_tag(n, &runtime_meta.desync_tags))
                        })
                        && tiers.iter().skip(1).flatten().any(|n| {
                            !is_desync_outbound_tag(n, &runtime_meta.desync_tags)
                                && !is_non_proxy_builtin_tag(n)
                        })
                })
            });
            if has_desync_bal && seen_sel_tags.insert(sel_tag.clone()) {
                cache.eligible_sections.push(EligibleSectionPlan {
                    sel_tag,
                    has_balancer: true,
                    active_selected_tag: sec.active_selected_tag.clone(),
                });
            }
            continue;
        }

        if let Some((members, def_tag)) = runtime_meta.selectors.get(&sel_tag) {
            let active_trim = sec.active_selected_tag.trim();
            let baseline_primary = if !active_trim.is_empty()
                && members.iter().any(|m| m == active_trim)
            {
                active_trim
            } else if !def_tag.trim().is_empty() && members.iter().any(|m| m == def_tag.trim()) {
                def_tag.trim()
            } else {
                members.first().map(String::as_str).unwrap_or("")
            };
            let has_backup = members.iter().any(|m| {
                !is_desync_outbound_tag(m, &runtime_meta.desync_tags)
                    && !is_non_proxy_builtin_tag(m)
                    && !m.starts_with("bal-")
            });
            if is_desync_outbound_tag(baseline_primary, &runtime_meta.desync_tags)
                && has_backup
                && seen_sel_tags.insert(sel_tag.clone())
            {
                cache.eligible_sections.push(EligibleSectionPlan {
                    sel_tag,
                    has_balancer: false,
                    active_selected_tag: sec.active_selected_tag.clone(),
                });
            }
        }
    }

    if sections.is_empty() {
        for (btag, tiers) in &runtime_meta.tiers_by_group {
            let has_desync_bal = tiers.len() >= 2
                && tiers.first().is_some_and(|t0| {
                    t0.iter()
                        .any(|n| is_desync_outbound_tag(n, &runtime_meta.desync_tags))
                });
            if has_desync_bal
                && let Some((sel_tag, _)) = runtime_meta
                    .selectors
                    .iter()
                    .find(|(_, (members, _))| members.iter().any(|m| m == btag))
                && seen_sel_tags.insert(sel_tag.clone())
            {
                cache.eligible_sections.push(EligibleSectionPlan {
                    sel_tag: sel_tag.clone(),
                    has_balancer: true,
                    active_selected_tag: String::new(),
                });
            }
        }
        for (sel_tag, (members, def_tag)) in &runtime_meta.selectors {
            if !sel_tag.starts_with("sel-") || seen_sel_tags.contains(sel_tag) {
                continue;
            }
            if members.iter().any(|m| m.starts_with("bal-")) {
                continue;
            }
            let baseline_primary =
                if !def_tag.trim().is_empty() && members.iter().any(|m| m == def_tag.trim()) {
                    def_tag.trim()
                } else {
                    members.first().map(String::as_str).unwrap_or("")
                };
            let has_backup = members.iter().any(|m| {
                !is_desync_outbound_tag(m, &runtime_meta.desync_tags)
                    && !is_non_proxy_builtin_tag(m)
            });
            if is_desync_outbound_tag(baseline_primary, &runtime_meta.desync_tags)
                && has_backup
                && seen_sel_tags.insert(sel_tag.clone())
            {
                cache.eligible_sections.push(EligibleSectionPlan {
                    sel_tag: sel_tag.clone(),
                    has_balancer: false,
                    active_selected_tag: String::new(),
                });
            }
        }
    }

    cache.has_eligible_section = !cache.eligible_sections.is_empty();
    cache.has_any_balancer = cache.eligible_sections.iter().any(|s| s.has_balancer);
    cache
}

pub(super) fn resolve_proxy_node_healthy(
    node: &str,
    group_tag: &str,
    proxies_map: Option<&serde_json::Map<String, Value>>,
) -> bool {
    let Some(pmap) = proxies_map else {
        return true;
    };
    if let Some(tel) = pmap
        .get(group_tag)
        .and_then(|g| g.get("telemetry"))
        .and_then(|t| t.get(node))
    {
        if tel.get("quarantined").and_then(Value::as_bool) == Some(true) {
            return false;
        }
        if tel.get("rtt_ms").and_then(Value::as_u64) == Some(0)
            && tel
                .get("loss_penalty_ms")
                .and_then(Value::as_u64)
                .is_some_and(|p| p > 0)
        {
            return false;
        }
    }
    if let Some(obj) = pmap.get(node) {
        if obj.get("alive").and_then(Value::as_bool) == Some(false) {
            return false;
        }
        if obj.get("type").and_then(Value::as_str).is_some_and(|t| {
            t.eq_ignore_ascii_case("selector") || t.eq_ignore_ascii_case("urltest")
        }) && let Some(now_tag) = obj.get("now").and_then(Value::as_str).map(str::trim)
            && !now_tag.is_empty()
            && now_tag != node
        {
            return resolve_proxy_node_healthy(now_tag, node, proxies_map);
        }
        if let Some(last_delay) = obj
            .get("history")
            .and_then(Value::as_array)
            .and_then(|h| h.last())
            .and_then(|entry| entry.get("delay"))
            .and_then(Value::as_u64)
            && last_delay == 0
        {
            return false;
        }
    }
    true
}

pub(super) fn proxy_last_delay_ms(
    node: &str,
    proxies_map: Option<&serde_json::Map<String, Value>>,
) -> u32 {
    proxies_map
        .and_then(|pmap| pmap.get(node))
        .and_then(|v| v.get("history"))
        .and_then(Value::as_array)
        .and_then(|h| h.last())
        .and_then(|entry| entry.get("delay"))
        .and_then(Value::as_u64)
        .and_then(|d| u32::try_from(d).ok())
        .filter(|&d| d > 0)
        .unwrap_or(u32::MAX)
}

pub(super) type BackupRankKey = (usize, u32, usize);

pub(super) fn backup_candidate_rank_key(
    cand: &str,
    tier_idx: usize,
    order_idx: usize,
    proxies_map: Option<&serde_json::Map<String, Value>>,
) -> BackupRankKey {
    let eff_tag = proxies_map
        .and_then(|pmap| pmap.get(cand))
        .filter(|obj| {
            obj.get("type").and_then(Value::as_str).is_some_and(|t| {
                t.eq_ignore_ascii_case("selector") || t.eq_ignore_ascii_case("urltest")
            })
        })
        .and_then(|obj| obj.get("now").and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(cand);
    (
        tier_idx,
        proxy_last_delay_ms(eff_tag, proxies_map),
        order_idx,
    )
}

pub(super) fn pick_best_backup_candidate(
    tiers: &[Vec<String>],
    sel_members: &[String],
    exclude_node: Option<&str>,
    group_tag: &str,
    desync_tags: &HashSet<String>,
    proxies_map: Option<&serde_json::Map<String, Value>>,
) -> Option<String> {
    let mut best: Option<(BackupRankKey, String)> = None;
    for (tier_offset, tier) in tiers.iter().skip(1).enumerate() {
        for (order_idx, cand) in tier.iter().enumerate() {
            if exclude_node.is_some_and(|ex| ex == cand) {
                continue;
            }
            if is_desync_outbound_tag(cand, desync_tags) || is_non_proxy_builtin_tag(cand) {
                continue;
            }
            if !sel_members.iter().any(|m| m == cand) {
                continue;
            }
            if !resolve_proxy_node_healthy(cand, group_tag, proxies_map) {
                continue;
            }
            let key = backup_candidate_rank_key(cand, tier_offset, order_idx, proxies_map);
            if best.as_ref().is_none_or(|(best_key, _)| key < *best_key) {
                best = Some((key, cand.clone()));
            }
        }
    }
    best.map(|(_, tag)| tag)
}

pub(super) fn resolve_controlling_selector_for_priority_group(
    group_tag: &str,
    sections: &[DesyncSectionSnap],
    proxies_map: Option<&serde_json::Map<String, Value>>,
) -> Option<(String, String, String, Vec<String>)> {
    let pmap = proxies_map?;
    let mut candidate_pairs: Vec<(String, String)> = Vec::new();
    for sec in sections {
        if !sec.enabled {
            continue;
        }
        let matches_auto = format!("bal-{}-auto-failover", sec.id) == group_tag;
        let matches_bal = sec
            .balancer_refs
            .iter()
            .any(|b| format!("bal-{}-{b}", sec.id) == group_tag);
        if matches_auto || matches_bal {
            candidate_pairs.push((sec.id.clone(), format!("sel-{}", sec.id)));
        }
    }
    for (sec_id, sel_tag) in candidate_pairs {
        if let Some(sel_obj) = pmap.get(&sel_tag)
            && sel_obj
                .get("type")
                .and_then(Value::as_str)
                .is_some_and(|t| t.eq_ignore_ascii_case("selector"))
            && let Some(all_arr) = sel_obj.get("all").and_then(Value::as_array)
        {
            let members: Vec<String> = all_arr
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect();
            if members.iter().any(|m| m == group_tag) {
                let now = sel_obj
                    .get("now")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                return Some((sec_id, sel_tag, now, members));
            }
        }
    }
    for (sel_tag, sel_obj) in pmap {
        let Some(sec_id) = sel_tag.strip_prefix("sel-") else {
            continue;
        };
        if !sel_obj
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|t| t.eq_ignore_ascii_case("selector"))
        {
            continue;
        }
        if let Some(all_arr) = sel_obj.get("all").and_then(Value::as_array) {
            let members: Vec<String> = all_arr
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect();
            if members.iter().any(|m| m == group_tag) {
                let now = sel_obj
                    .get("now")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                return Some((sec_id.to_string(), sel_tag.clone(), now, members));
            }
        }
    }
    None
}

pub fn is_node_desync_degraded(t: &NodeDesyncTelemetry) -> bool {
    if t.stall_count > 0 || t.truncated_responses > 0 {
        return true;
    }
    t.handshake_ok
        && t.avg_throughput_bps
            .is_some_and(|bps| bps < DESYNC_DEGRADATION_MIN_BPS)
}

pub(crate) fn collect_blocked_outbound_tags(d: &crate::store::RouterStoreData) -> HashSet<String> {
    let mut tags: HashSet<String> = ["block", "reject", "drop"]
        .into_iter()
        .map(str::to_string)
        .collect();
    for sec in &d.sections {
        let act = sec.action.trim().to_ascii_lowercase();
        let ct = sec.connection_type.trim().to_ascii_lowercase();
        if matches!(act.as_str(), "block" | "reject" | "drop")
            || matches!(ct.as_str(), "block" | "reject" | "drop")
        {
            let id = sec.id.trim().to_ascii_lowercase();
            if !id.is_empty() {
                tags.insert(format!("block-{id}"));
                tags.insert(format!("sel-{id}"));
                tags.insert(id);
            }
        }
    }
    for src in &d.outbound_sources {
        let st = src.source_type.trim().to_ascii_lowercase();
        if matches!(st.as_str(), "block" | "reject" | "drop") {
            let id = src.id.trim().to_ascii_lowercase();
            if !id.is_empty() {
                tags.insert(id);
            }
        }
    }
    tags
}

pub(crate) fn filter_anomalies_payload(
    mut val: Value,
    blocked_outbounds: &HashSet<String>,
) -> Value {
    let Some(obj) = val.as_object_mut() else {
        return val;
    };
    let filtered_hosts: Option<Vec<Value>> =
        obj.get("hosts").and_then(Value::as_array).map(|arr| {
            arr.iter()
                .filter(|item| {
                    let tag = item
                        .get("last_outbound")
                        .and_then(Value::as_str)
                        .map(|s| s.trim().to_ascii_lowercase())
                        .unwrap_or_default();
                    !matches!(tag.as_str(), "block" | "reject" | "drop")
                        && !blocked_outbounds.contains(&tag)
                })
                .cloned()
                .collect()
        });
    if let Some(hosts) = filtered_hosts {
        let count = hosts.len();
        obj.insert("hosts".to_string(), Value::Array(hosts));
        obj.insert("count".to_string(), json!(count));
    }
    val
}

#[cfg_attr(not(test), allow(dead_code))]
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
                .and_then(|c| c.last())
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
                .filter(|bps| *bps > 0)
            {
                entry.avg_throughput_bps = Some(match entry.avg_throughput_bps {
                    Some(prev) => prev.max(bps),
                    None => bps,
                });
            }
        }
    }

    map
}

#[derive(Debug, Default)]
pub(super) struct TrackedDesyncInputs {
    telemetry: HashMap<String, NodeDesyncTelemetry>,
    suspect_targets: Vec<DesyncSuspectTarget>,
    has_healthy_bulk: HashSet<String>,
    shaping_nodes: HashSet<String>,
    health_caps_or_degs_delta: u64,
    health_desync_total: u64,
    backup_bps_by_group: HashMap<String, u64>,
    backup_sampled_groups: HashSet<String>,
    control_targets: HashMap<String, (String, u16)>,
    seen_targets: HashMap<String, (String, u16)>,
}

pub(super) struct DesyncTelemetryBatch<'a> {
    anomalies: Option<&'a Value>,
    connections: Option<&'a Value>,
    health: Option<&'a Value>,
    flight: Option<&'a Value>,
}

pub(super) fn collect_desync_runtime_telemetry(
    tracker: &mut DesyncRuntimeTelemetryTracker,
    now_ms: i64,
    batch: DesyncTelemetryBatch<'_>,
    group_contexts: &[(String, String, Vec<String>)],
    backup_selectors: &[(String, String)],
    allow_short_shaping_window: bool,
) -> TrackedDesyncInputs {
    let DesyncTelemetryBatch {
        anomalies,
        connections,
        health,
        flight,
    } = batch;
    let mut out = TrackedDesyncInputs::default();

    let mut tag_to_leaf: HashMap<String, (String, String)> = HashMap::new();
    let mut active_leaves: Vec<(String, String)> = Vec::new();
    for (group_tag, active_leaf, aliases) in group_contexts {
        active_leaves.push((group_tag.clone(), active_leaf.clone()));
        tag_to_leaf.insert(
            active_leaf.clone(),
            (group_tag.clone(), active_leaf.clone()),
        );
        tag_to_leaf.insert(group_tag.clone(), (group_tag.clone(), active_leaf.clone()));
        for alias in aliases {
            tag_to_leaf.insert(alias.clone(), (group_tag.clone(), active_leaf.clone()));
        }
    }

    let mut backup_sel_to_group: HashMap<String, String> = HashMap::new();
    for (group_tag, sel_tag) in backup_selectors {
        backup_sel_to_group.insert(sel_tag.clone(), group_tag.clone());
    }

    // 1. Optional anomalies deltas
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
            let host = item
                .get("host")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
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

            let key = (outbound.to_string(), host);
            let prev = tracker
                .prev_anomalies
                .get(&key)
                .copied()
                .unwrap_or((0, 0, 0));
            let d_fails = fails.saturating_sub(prev.0);
            let d_stalls = explicit_stalls.saturating_sub(prev.1);
            let d_trunc = explicit_trunc.saturating_sub(prev.2);
            tracker
                .prev_anomalies
                .insert(key, (fails, explicit_stalls, explicit_trunc));
            if tracker.prev_anomalies.len() > DESYNC_CONN_TRACK_CAP {
                tracker.prev_anomalies.clear();
            }

            if d_fails == 0 && d_stalls == 0 && d_trunc == 0 {
                continue;
            }
            let entry = out.telemetry.entry(outbound.to_string()).or_default();
            entry.handshake_ok = true;
            entry.stall_count = entry.stall_count.saturating_add(d_stalls);
            entry.truncated_responses = entry.truncated_responses.saturating_add(d_trunc);
            if explicit_stalls == 0
                && explicit_trunc == 0
                && d_fails > 0
                && (err_class.contains("stall")
                    || err_class.contains("timeout")
                    || err_class.contains("reset"))
            {
                entry.stall_count = entry.stall_count.saturating_add(1);
            }
            if explicit_trunc == 0
                && d_fails > 0
                && (err_class.contains("truncat") || err_class.contains("eof"))
            {
                entry.truncated_responses = entry.truncated_responses.saturating_add(1);
            }
        }
    }

    // 2. Live `/connections` byte-delta tracking (`chains.last()` == leaf outbound)
    let mut active_traffic_leaves: HashSet<String> = HashSet::new();
    let mut live_ids: HashSet<String> = HashSet::new();
    let mut next_samples: Vec<(String, DesyncConnSample)> = Vec::new();
    let mut active_goodput_sum: HashMap<String, u64> = HashMap::new();
    let mut saw_backup_conn_groups: HashSet<String> = HashSet::new();

    if let Some(conns) = connections
        .and_then(|v| v.get("connections"))
        .and_then(Value::as_array)
    {
        for conn in conns {
            let Some(id) = conn.get("id").and_then(|v| {
                v.as_str()
                    .map(str::to_string)
                    .or_else(|| v.as_u64().map(|n| n.to_string()))
            }) else {
                continue;
            };
            let chains_arr = conn.get("chains").and_then(Value::as_array);
            let Some(outbound) = chains_arr
                .and_then(|c| c.last())
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            active_traffic_leaves.insert(outbound.to_string());
            let meta = conn.get("metadata");
            let raw_host = meta
                .and_then(|m| m.get("host"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let dest_ip = meta
                .and_then(|m| m.get("destinationIP"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let host = if !raw_host.is_empty() {
                raw_host.to_string()
            } else {
                dest_ip.to_string()
            };
            let port = parse_conn_port(meta, dest_ip, &host);
            let upload = conn.get("upload").and_then(Value::as_u64).unwrap_or(0);
            let download = conn.get("download").and_then(Value::as_u64).unwrap_or(0);
            let start_ms = conn
                .get("start")
                .and_then(Value::as_str)
                .and_then(parse_iso8601_utc_millis);

            live_ids.insert(id.clone());
            if let Some(&verified_dl) = tracker.verified_idle_conns.get(&id)
                && verified_dl != download
            {
                tracker.verified_idle_conns.remove(&id);
            }

            if let Some((grp, _)) = tag_to_leaf.get(outbound)
                && !host.is_empty()
            {
                let norm_host = normalize_desync_host(&host);
                if download >= DESYNC_VERIFIED_BULK_MIN_BYTES {
                    record_verified_bulk_host(
                        &mut tracker.verified_bulk_hosts,
                        &mut tracker.verified_bulk_order,
                        &norm_host,
                    );
                }
                if download > DESYNC_STALL_MAX_BYTES
                    && !norm_host.is_empty()
                    && !is_structural_segmented_cdn_host(&norm_host)
                    && !is_cached_clean_media_closed_short(
                        &tracker.probe_cache,
                        grp,
                        &norm_host,
                        port,
                    )
                {
                    out.control_targets
                        .entry(grp.clone())
                        .or_insert_with(|| (host.clone(), port));
                }
                out.seen_targets
                    .entry(grp.clone())
                    .or_insert_with(|| (host.clone(), port));
            }

            let matched_backup_group = chains_arr.and_then(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .find_map(|c| backup_sel_to_group.get(c).cloned())
            });

            if let Some(prev) = tracker.prev_conns.get(&id)
                && prev.outbound == outbound
            {
                let dt_ms = now_ms.saturating_sub(prev.window_observed_at_ms);
                let age_ms = now_ms.saturating_sub(prev.first_seen_at_ms).max(dt_ms);
                let delta_down = download.saturating_sub(prev.window_download);

                if let Some(ref bgrp) = matched_backup_group
                    && !outbound.starts_with("desync-")
                    && outbound != "adaptive-desync-default"
                {
                    saw_backup_conn_groups.insert(bgrp.clone());
                    if dt_ms >= 1_200 {
                        out.backup_sampled_groups.insert(bgrp.clone());
                        if delta_down > 0 {
                            let bps = delta_down.saturating_mul(1_000) / (dt_ms as u64);
                            *out.backup_bps_by_group.entry(bgrp.clone()).or_insert(0) += bps;
                        }
                    }
                }

                if let Some((grp, leaf)) = tag_to_leaf.get(outbound) {
                    let shaping_window_ok =
                        dt_ms >= 2_500 || (allow_short_shaping_window && dt_ms >= 1_200);
                    if shaping_window_ok
                        && age_ms >= DESYNC_ACTIVE_DEMAND_MIN_AGE_MS
                        && delta_down >= DESYNC_ACTIVE_DEMAND_MIN_BYTES
                    {
                        let rate_bps = delta_down.saturating_mul(1_000) / (dt_ms as u64);
                        *active_goodput_sum.entry(outbound.to_string()).or_insert(0) += rate_bps;
                    } else if delta_down == 0
                        && dt_ms >= 2_500
                        && upload >= 256
                        && (DESYNC_STALL_MIN_BYTES..=DESYNC_STALL_MAX_BYTES).contains(&download)
                        && !host.is_empty()
                        && tracker.verified_idle_conns.get(&id) != Some(&download)
                    {
                        out.suspect_targets.push(DesyncSuspectTarget {
                            conn_id: Some((id.clone(), download)),
                            group_tag: grp.clone(),
                            node: leaf.clone(),
                            host: host.clone(),
                            port,
                            kind: DesyncSuspectKind::Cap16kStall,
                        });
                    }
                }

                let should_roll = dt_ms >= 2_400 || download < prev.window_download;
                next_samples.push((
                    id,
                    DesyncConnSample {
                        outbound: outbound.to_string(),
                        window_download: if should_roll {
                            download
                        } else {
                            prev.window_download
                        },
                        window_observed_at_ms: if should_roll {
                            now_ms
                        } else {
                            prev.window_observed_at_ms
                        },
                        first_seen_at_ms: prev.first_seen_at_ms,
                    },
                ));
            } else {
                let first_seen = start_ms.map(|s| s.min(now_ms)).unwrap_or(now_ms);
                let age_ms = now_ms.saturating_sub(first_seen);
                if let Some(ref bgrp) = matched_backup_group
                    && !outbound.starts_with("desync-")
                    && outbound != "adaptive-desync-default"
                {
                    saw_backup_conn_groups.insert(bgrp.clone());
                }
                if let Some((grp, leaf)) = tag_to_leaf.get(outbound)
                    && age_ms >= DESYNC_ACTIVE_DEMAND_MIN_AGE_MS
                    && upload >= 256
                    && (DESYNC_STALL_MIN_BYTES..=DESYNC_STALL_MAX_BYTES).contains(&download)
                    && !host.is_empty()
                    && tracker.verified_idle_conns.get(&id) != Some(&download)
                {
                    out.suspect_targets.push(DesyncSuspectTarget {
                        conn_id: Some((id.clone(), download)),
                        group_tag: grp.clone(),
                        node: leaf.clone(),
                        host: host.clone(),
                        port,
                        kind: DesyncSuspectKind::Cap16kStall,
                    });
                }
                next_samples.push((
                    id,
                    DesyncConnSample {
                        outbound: outbound.to_string(),
                        window_download: download,
                        window_observed_at_ms: now_ms,
                        first_seen_at_ms: first_seen,
                    },
                ));
            }
        }
    }

    for (bgrp, _) in backup_selectors {
        if !saw_backup_conn_groups.contains(bgrp) {
            out.backup_sampled_groups.insert(bgrp.clone());
        }
    }

    tracker.prev_conns.retain(|id, _| live_ids.contains(id));
    tracker
        .verified_idle_conns
        .retain(|id, _| live_ids.contains(id));
    for (id, sample) in next_samples {
        if tracker.prev_conns.len() < DESYNC_CONN_TRACK_CAP || tracker.prev_conns.contains_key(&id)
        {
            tracker.prev_conns.insert(id, sample);
        }
    }

    for (outbound, sum_bps) in active_goodput_sum {
        if sum_bps >= DESYNC_HEALTHY_BULK_BPS {
            out.has_healthy_bulk.insert(outbound);
        } else if sum_bps < DESYNC_DEGRADATION_MIN_BPS {
            let entry = out.telemetry.entry(outbound.clone()).or_default();
            entry.handshake_ok = true;
            entry.avg_throughput_bps = Some(sum_bps);
            out.shaping_nodes.insert(outbound);
        }
    }

    // 3. `/tachyon/health` `desync` delta counters
    if let Some(hd) = health
        .and_then(|h| h.get("desync"))
        .and_then(Value::as_object)
    {
        let caps = hd.get("post_hs_caps").and_then(Value::as_u64).unwrap_or(0);
        let degs = hd
            .get("adaptive_degradations")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let ip_drops = hd
            .get("ip_drop_events")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        out.health_desync_total = caps.saturating_add(degs);
        let is_fresh_core = health
            .and_then(|h| h.get("uptime_secs"))
            .and_then(Value::as_u64)
            .is_none_or(|u| u <= 5);
        let prev = match tracker.prev_health_desync {
            Some(p) => p,
            None if is_fresh_core => (0, 0, 0),
            None => (caps, degs, ip_drops),
        };
        let caps_degs_delta = caps
            .saturating_sub(prev.0)
            .saturating_add(degs.saturating_sub(prev.1));
        out.health_caps_or_degs_delta = caps_degs_delta;
        let delta = caps_degs_delta.saturating_add(ip_drops.saturating_sub(prev.2));
        tracker.prev_health_desync = Some((caps, degs, ip_drops));
        if delta > 0 {
            let targets: Vec<String> = active_leaves
                .iter()
                .map(|(_, leaf)| leaf.clone())
                .filter(|leaf| active_traffic_leaves.contains(leaf))
                .collect();
            let chosen = if targets.is_empty() && active_leaves.len() == 1 {
                vec![active_leaves[0].1.clone()]
            } else {
                targets
            };
            for leaf in chosen {
                let entry = out.telemetry.entry(leaf).or_default();
                entry.handshake_ok = true;
                entry.stall_count = entry.stall_count.saturating_add(delta.min(100) as u32);
            }
        }
    }

    // 4. `/tachyon/flight` incremental cursor correlation
    if let Some(entries) = flight
        .and_then(|f| f.get("entries").or_else(|| f.get("records")))
        .and_then(Value::as_array)
    {
        let mut max_id = tracker.last_seen_flight_id;
        let mut max_ts_ms = tracker.last_seen_flight_ms;
        let mut err_counts: HashMap<(String, String, String, u16), u32> = HashMap::new();
        let mut short_counts: HashMap<(String, String, String, u16), u32> = HashMap::new();
        for item in entries {
            let id = item.get("id").and_then(Value::as_u64).unwrap_or(0);
            let ts_ms = item
                .get("timestamp_ms")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            max_ts_ms = max_ts_ms.max(ts_ms);
            if id <= tracker.last_seen_flight_id {
                continue;
            }
            max_id = max_id.max(id);
            let outbound = item
                .get("outbound")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let Some((grp_tag, leaf)) = tag_to_leaf.get(outbound) else {
                continue;
            };
            let status = item
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let err_kind = item
                .get("error_kind")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let download = item.get("download").and_then(Value::as_u64).unwrap_or(0);
            let duration_ms = item.get("duration_ms").and_then(Value::as_u64).unwrap_or(0);
            let host_raw = item.get("host").and_then(Value::as_str).unwrap_or("");
            let dest_raw = item
                .get("destination")
                .and_then(Value::as_str)
                .unwrap_or("");
            let parsed_hp = parse_desync_host_port(host_raw, dest_raw);
            if let Some((ref h, p)) = parsed_hp {
                let norm_h = normalize_desync_host(h);
                if status == "completed" && download >= DESYNC_VERIFIED_BULK_MIN_BYTES {
                    record_verified_bulk_host(
                        &mut tracker.verified_bulk_hosts,
                        &mut tracker.verified_bulk_order,
                        &norm_h,
                    );
                }
                if status == "completed"
                    && download > DESYNC_STALL_MAX_BYTES
                    && !norm_h.is_empty()
                    && !is_structural_segmented_cdn_host(&norm_h)
                    && !is_cached_clean_media_closed_short(
                        &tracker.probe_cache,
                        grp_tag,
                        &norm_h,
                        p,
                    )
                {
                    out.control_targets
                        .entry(grp_tag.clone())
                        .or_insert_with(|| (h.clone(), p));
                }
                out.seen_targets
                    .entry(grp_tag.clone())
                    .or_insert_with(|| (h.clone(), p));
            }

            if status == "completed"
                && download >= 65_536
                && duration_ms > 0
                && download.saturating_mul(1_000) / duration_ms >= DESYNC_HEALTHY_BULK_BPS
            {
                out.has_healthy_bulk.insert(leaf.clone());
                continue;
            }
            let Some((host, port)) = parsed_hp else {
                continue;
            };
            let key = (grp_tag.clone(), leaf.clone(), host.clone(), port);
            if status == "error"
                && matches!(
                    err_kind.as_str(),
                    "tcp_reset" | "eof_early" | "tls_handshake_fail" | "connect_timeout"
                )
            {
                *err_counts.entry(key).or_insert(0) += 1;
            } else if status == "completed"
                && err_kind.is_empty()
                && !is_short_root_media_edge_host(&host, &tracker.verified_bulk_hosts)
                && (2_048..28_672).contains(&download)
                && duration_ms < 2_000
            {
                *short_counts.entry(key).or_insert(0) += 1;
            }
        }
        tracker.last_seen_flight_id = max_id;
        tracker.last_seen_flight_ms = max_ts_ms;

        for ((grp_tag, leaf, host, port), cnt) in err_counts {
            if cnt >= 2 {
                out.suspect_targets.push(DesyncSuspectTarget {
                    conn_id: None,
                    group_tag: grp_tag,
                    node: leaf.clone(),
                    host,
                    port,
                    kind: DesyncSuspectKind::FlightError,
                });
            }
            if cnt >= 3 && !out.has_healthy_bulk.contains(&leaf) {
                let entry = out.telemetry.entry(leaf).or_default();
                entry.handshake_ok = true;
                entry.stall_count = entry.stall_count.saturating_add(1);
            }
        }
        for ((grp_tag, leaf, host, port), cnt) in short_counts {
            if cnt >= 3 && !out.has_healthy_bulk.contains(&leaf) {
                out.suspect_targets.push(DesyncSuspectTarget {
                    conn_id: None,
                    group_tag: grp_tag,
                    node: leaf,
                    host,
                    port,
                    kind: DesyncSuspectKind::ShortCompleted,
                });
            }
        }
    }

    out.suspect_targets.sort_by_key(|t| t.kind);
    out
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

pub(super) fn priority_desync_states()
-> &'static std::sync::Mutex<HashMap<String, PriorityDesyncFailoverState>> {
    static STATES: std::sync::OnceLock<
        std::sync::Mutex<HashMap<String, PriorityDesyncFailoverState>>,
    > = std::sync::OnceLock::new();
    STATES.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

pub(super) fn desync_telemetry_tracker() -> &'static std::sync::Mutex<DesyncRuntimeTelemetryTracker>
{
    static TRACKER: std::sync::OnceLock<std::sync::Mutex<DesyncRuntimeTelemetryTracker>> =
        std::sync::OnceLock::new();
    TRACKER.get_or_init(|| std::sync::Mutex::new(DesyncRuntimeTelemetryTracker::default()))
}

pub(super) fn runtime_priority_meta_cache()
-> &'static std::sync::Mutex<Option<RuntimePriorityMetadata>> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<Option<RuntimePriorityMetadata>>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(None))
}

pub(super) fn desync_eligibility_cache() -> &'static std::sync::Mutex<Option<DesyncEligibilityCache>>
{
    static CACHE: std::sync::OnceLock<std::sync::Mutex<Option<DesyncEligibilityCache>>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(None))
}

#[cfg(test)]
pub(crate) fn reset_priority_desync_runtime_state() {
    if let Ok(mut g) = priority_desync_states().lock() {
        g.clear();
        refresh_has_active_desync_override_locked(&g);
    }
    if let Ok(mut t) = desync_telemetry_tracker().lock() {
        *t = DesyncRuntimeTelemetryTracker::default();
    }
    if let Ok(mut c) = runtime_priority_meta_cache().lock() {
        *c = None;
    }
    if let Ok(mut e) = desync_eligibility_cache().lock() {
        *e = None;
    }
}

pub(crate) fn active_desync_selector_overrides() -> Vec<(String, String, String)> {
    let Ok(guard) = priority_desync_states().lock() else {
        return Vec::new();
    };
    guard
        .values()
        .filter_map(|st| {
            let sec_id = st.override_section_id.as_ref()?.trim();
            let sel_tag = st.override_selector.as_ref()?.trim();
            let target = st.override_target.as_ref()?.trim();
            if sec_id.is_empty() || sel_tag.is_empty() || target.is_empty() {
                return None;
            }
            Some((sec_id.to_string(), sel_tag.to_string(), target.to_string()))
        })
        .collect()
}

pub(crate) fn cancel_diverged_desync_overrides(proxies_resp: &Value) {
    let Some(pmap) = proxies_resp.get("proxies").and_then(Value::as_object) else {
        return;
    };
    let Ok(mut guard) = priority_desync_states().lock() else {
        return;
    };
    for st in guard.values_mut() {
        let Some(sel_tag) = st.override_selector.as_ref() else {
            continue;
        };
        let Some(expected_target) = st.override_target.as_ref() else {
            continue;
        };
        let live_now = pmap
            .get(sel_tag)
            .and_then(|v| v.get("now"))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if !live_now.is_empty() && live_now != expected_target {
            clear_override_fields(st);
        }
    }
    refresh_has_active_desync_override_locked(&guard);
}

pub(crate) fn check_or_cancel_desync_override_for_section(sec_id: &str, runtime_now: &str) -> bool {
    let Ok(mut guard) = priority_desync_states().lock() else {
        return false;
    };
    let clean_now = runtime_now.trim();
    let mut matched = false;
    for st in guard.values_mut() {
        if st.override_section_id.as_deref() != Some(sec_id) {
            continue;
        }
        let Some(target) = st.override_target.as_deref() else {
            continue;
        };
        if target == clean_now {
            matched = true;
            break;
        }
        clear_override_fields(st);
    }
    refresh_has_active_desync_override_locked(&guard);
    matched
}

#[derive(Debug, Clone)]
pub(super) struct DesyncSectionSnap {
    id: String,
    enabled: bool,
    balancer_refs: Vec<String>,
    active_selected_tag: String,
}

pub(super) struct CandidateDesyncGroup {
    group_tag: String,
    tiers: Vec<Vec<String>>,
    sel_tag: String,
    sel_members: Vec<String>,
    restore_target: String,
    is_balancer_group: bool,
    effective_current: String,
    override_active: bool,
}

pub(super) enum DesyncTickAction {
    SwitchToBackup {
        group_tag: String,
        sel_tag: String,
        restore_target: String,
        is_balancer_group: bool,
        from_leaf: String,
        to_backup: String,
        old_level: u32,
        new_level: u32,
        primary: Option<String>,
        degraded_target: Option<(String, u16)>,
        degraded_by_connect_err: bool,
        degraded_by_shaping: bool,
        control_target: Option<(String, u16)>,
        health_desync_total: u64,
        quarantine_secs: i64,
        quarantine_step: usize,
        reason: String,
    },
    SwitchBackupPeer {
        group_tag: String,
        put_selector: String,
        keep_override_target: Option<String>,
        from_backup: String,
        to_backup: String,
        primary: Option<String>,
        reason: String,
    },
    RestorePriorityGroup {
        group_tag: String,
        sel_tag: String,
        restore_target: String,
        from_backup: String,
        old_level: u32,
        new_level: u32,
        primary: Option<String>,
    },
}

pub(super) struct PendingDesyncGroup {
    group_tag: String,
    tiers: Vec<Vec<String>>,
    sel_tag: String,
    sel_members: Vec<String>,
    restore_target: String,
    is_balancer_group: bool,
    effective_current: String,
    urltest_healthy: HashMap<String, bool>,
    primary_node: String,
    override_active: bool,
    hold_within_cooldown: bool,
    hold_backup_busy: bool,
    recovery_probe_throttled: bool,
    recovery_probe_outcome: Option<DesyncProbeVerdict>,
    backup_unhealthy: bool,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn register_desync_candidate_group(
    states_guard: &mut HashMap<String, PriorityDesyncFailoverState>,
    group_tag: String,
    tiers: Vec<Vec<String>>,
    sel_tag: String,
    sel_now: &str,
    sel_members: Vec<String>,
    restore_target: String,
    is_balancer_group: bool,
    group_current: &str,
    now_unix: i64,
    cooldown_override_secs: Option<i64>,
    desync_tags: &HashSet<String>,
    verified_bulk_hosts: &HashSet<String>,
    proxies_map: Option<&serde_json::Map<String, Value>>,
    aliases: Vec<String>,
    group_contexts: &mut Vec<(String, String, Vec<String>)>,
    backup_selectors: &mut Vec<(String, String)>,
    pending_confirm_targets: &mut Vec<(String, String, String, u16, DesyncSuspectKind)>,
    recovery_probes_needed: &mut Vec<(String, String, u16, bool, bool, bool)>,
    candidate_groups: &mut Vec<CandidateDesyncGroup>,
) {
    let st = states_guard.entry(group_tag.clone()).or_default();
    let override_active = if let Some(ov) = st.override_target.clone() {
        if !sel_now.is_empty() && sel_now != ov {
            clear_override_fields(st);
            return;
        }
        true
    } else {
        if !sel_now.is_empty() && sel_now != restore_target {
            st.consecutive_degraded.clear();
            st.consecutive_healthy.clear();
            st.pending_suspect = None;
            st.on_backup = false;
            return;
        }
        false
    };

    if !override_active
        && st.quarantine_step > 0
        && st.last_recovered_unix > 0
        && now_unix.saturating_sub(st.last_recovered_unix) >= DESYNC_HEALTHY_STEP_RESET_SECS
        && st
            .consecutive_degraded
            .get(group_current)
            .copied()
            .unwrap_or(0)
            == 0
    {
        st.quarantine_step = 0;
    }

    let effective_current = if override_active {
        st.override_target
            .clone()
            .unwrap_or_else(|| group_current.to_string())
    } else {
        group_current.to_string()
    };

    if !override_active && is_desync_outbound_tag(&effective_current, desync_tags) {
        group_contexts.push((group_tag.clone(), effective_current.clone(), aliases));
        if st
            .consecutive_degraded
            .get(&effective_current)
            .copied()
            .unwrap_or(0)
            == 1
            && let Some((host, port, kind_code)) = st.pending_suspect.as_ref()
        {
            let kind = match kind_code {
                1 => DesyncSuspectKind::FlightError,
                2 => DesyncSuspectKind::Throttle,
                3 => DesyncSuspectKind::ShortCompleted,
                _ => DesyncSuspectKind::Cap16kStall,
            };
            pending_confirm_targets.push((
                group_tag.clone(),
                effective_current.clone(),
                host.clone(),
                *port,
                kind,
            ));
        }
    } else if override_active {
        backup_selectors.push((group_tag.clone(), sel_tag.clone()));
        let q_until = if let Some(ov_secs) = cooldown_override_secs {
            st.override_since_unix.saturating_add(ov_secs)
        } else {
            let step_secs = DESYNC_QUARANTINE_LADDER_SECS[st.quarantine_step.min(3)];
            st.quarantine_until_unix
                .max(st.override_since_unix.saturating_add(step_secs))
        };
        if now_unix >= q_until
            && st.recovery_probes_passed_at_unix.is_none()
            && let Some(primary) = tiers.first().and_then(|t| t.first())
            && resolve_proxy_node_healthy(primary, &group_tag, proxies_map)
            && now_unix.saturating_sub(st.last_recovery_probe_unix)
                >= DESYNC_DEGRADATION_PROBE_COOLDOWN_SECS
        {
            let probe_target = st
                .last_control_target
                .as_ref()
                .or(st.degraded_host_port.as_ref())
                .or(st.last_seen_host_port.as_ref());
            if let Some((host, port)) = probe_target {
                let allow_media_closed = st.last_control_target.is_none()
                    && is_short_root_media_edge_host(host, verified_bulk_hosts);
                recovery_probes_needed.push((
                    group_tag.clone(),
                    host.clone(),
                    *port,
                    st.degraded_by_connect_err,
                    st.degraded_by_shaping,
                    allow_media_closed,
                ));
            }
        }
    }

    candidate_groups.push(CandidateDesyncGroup {
        group_tag,
        tiers,
        sel_tag,
        sel_members,
        restore_target,
        is_balancer_group,
        effective_current,
        override_active,
    });
}

impl CoreManager {
    pub(super) fn resolve_runtime_config_mtime(
        state: &AppState,
        settings: &crate::store::GlobalSettings,
    ) -> (String, u128) {
        let eff_path = Self::effective_core_config_path_for(state, settings);
        let mut candidates = vec![eff_path];
        for p in Self::candidate_runtime_core_config_paths(&settings.core_config_path) {
            if !candidates.contains(&p) {
                candidates.push(p);
            }
        }
        for path in candidates {
            if let Ok(meta) = std::fs::metadata(&path) {
                let mtime_ns = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                return (path.to_string_lossy().into_owned(), mtime_ns);
            }
        }
        (String::new(), 0)
    }

    pub(super) fn load_runtime_priority_metadata_for(
        state: &AppState,
        settings: &crate::store::GlobalSettings,
        store_opt: Option<&crate::store::RouterStoreData>,
    ) -> RuntimePriorityMetadata {
        let eff_path = Self::effective_core_config_path_for(state, settings);
        let mut candidates = vec![eff_path];
        for p in Self::candidate_runtime_core_config_paths(&settings.core_config_path) {
            if !candidates.contains(&p) {
                candidates.push(p);
            }
        }
        for path in candidates {
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            let mtime_ns = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let path_str = path.to_string_lossy().into_owned();
            if let Ok(guard) = runtime_priority_meta_cache().lock()
                && let Some(cached) = guard.as_ref()
                && cached.source_path == path_str
                && cached.source_mtime_ns == mtime_ns
            {
                return cached.clone();
            }
            if let Ok(raw) = std::fs::read_to_string(&path)
                && let Some(val) = crate::yaml_codec::parse_json_or_yaml(&raw)
            {
                let mut parsed = extract_priority_metadata_from_value(&val);
                parsed.source_path = path_str;
                parsed.source_mtime_ns = mtime_ns;
                if let Ok(mut guard) = runtime_priority_meta_cache().lock() {
                    *guard = Some(parsed.clone());
                }
                return parsed;
            }
        }
        if let Some(store) = store_opt
            && let Ok(compiled) = config_gen::compile_core_config_with_wan6(store, false)
        {
            return extract_priority_metadata_from_value(&compiled);
        }
        RuntimePriorityMetadata::default()
    }

    pub(super) fn check_desync_failover_fast_gate(
        &self,
        store: &crate::store::RouterStoreData,
    ) -> bool {
        let enabled = store.settings.priority_desync_degradation_failover;
        let has_override = has_active_desync_override();
        if !enabled && !has_override {
            return false;
        }
        let store_gen = self.state.store_generation();
        let sections_fp = compute_sections_desync_fingerprint(store);
        let (cfg_path, cfg_mtime_ns) =
            Self::resolve_runtime_config_mtime(&self.state, &store.settings);
        if let Ok(guard) = desync_eligibility_cache().lock()
            && let Some(cached) = guard.as_ref()
            && cached.store_gen == store_gen
            && cached.sections_fp == sections_fp
            && cached.config_path == cfg_path
            && cached.config_mtime_ns == cfg_mtime_ns
            && cached.enabled == enabled
        {
            return (cached.enabled && cached.has_eligible_section) || has_override;
        }
        let sections: Vec<DesyncSectionSnap> = store
            .sections
            .iter()
            .map(|s| DesyncSectionSnap {
                id: s.id.clone(),
                enabled: s.enabled,
                balancer_refs: s.balancer_refs.clone(),
                active_selected_tag: s.active_selected_tag.clone(),
            })
            .collect();
        let meta =
            Self::load_runtime_priority_metadata_for(&self.state, &store.settings, Some(store));
        let plan = build_desync_eligibility_plan(
            enabled,
            &sections,
            &meta,
            store_gen,
            sections_fp,
            cfg_path,
            cfg_mtime_ns,
        );
        let res = (plan.enabled && plan.has_eligible_section) || has_override;
        if let Ok(mut guard) = desync_eligibility_cache().lock() {
            *guard = Some(plan);
        }
        res
    }

    pub(super) fn dispatch_desync_failover_tick_3s(&self, raw_conns: Option<String>) {
        if self.desync_confirm_in_flight.load(Ordering::Acquire) {
            return;
        }
        if self
            .desync_tick_in_flight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let Some(mgr) = self.self_weak.upgrade() else {
            self.desync_tick_in_flight.store(false, Ordering::Release);
            return;
        };
        tokio::spawn(async move {
            struct TickGuard<'a>(&'a AtomicBool);
            impl Drop for TickGuard<'_> {
                fn drop(&mut self) {
                    self.0.store(false, Ordering::Release);
                }
            }
            let _guard = TickGuard(&mgr.desync_tick_in_flight);
            let _eval = mgr.desync_eval_lock.lock().await;
            Box::pin(mgr.tick_priority_desync_failover_live(raw_conns, true)).await;
        });
    }

    pub(super) async fn probe_desync_target_verdict(
        &self,
        host: &str,
        port: u16,
        recipe_id: Option<u64>,
        after_shaping_failover: bool,
        allow_media_closed_short: bool,
        verified_bulk_hosts: &HashSet<String>,
    ) -> DesyncProbeVerdict {
        let body = if let Some(rid) = recipe_id {
            json!({ "host": host, "port": port, "recipe_id": rid }).to_string()
        } else {
            json!({ "host": host, "port": port }).to_string()
        };
        let fut = self.clash_request("POST", "/tachyon/desync/probe", Some(&body));
        match tokio::time::timeout(Duration::from_secs(10), Box::pin(fut)).await {
            Ok(Ok(resp)) => classify_desync_probe_outcome_internal(
                &resp,
                host,
                after_shaping_failover,
                allow_media_closed_short,
                verified_bulk_hosts,
            ),
            _ => DesyncProbeVerdict::Inconclusive,
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub async fn tick_priority_desync_failover(&self) {
        Box::pin(self.tick_priority_desync_failover_live(None, false)).await;
    }

    pub(super) fn tick_priority_desync_failover_live<'a>(
        &'a self,
        pre_fetched_conns: Option<String>,
        allow_oneshot_confirm: bool,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
        Box::pin(async move {
            let now_unix = crate::store::unix_now_secs();
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(now_unix.saturating_mul(1_000));
            Box::pin(self.tick_priority_desync_failover_core(
                now_unix,
                now_ms,
                None,
                pre_fetched_conns,
                allow_oneshot_confirm,
            ))
            .await;
        })
    }

    #[cfg(test)]
    pub async fn tick_priority_desync_failover_at(
        &self,
        now_unix: i64,
        now_ms: i64,
        recovery_cooldown_secs: i64,
    ) {
        Box::pin(self.tick_priority_desync_failover_core(
            now_unix,
            now_ms,
            Some(recovery_cooldown_secs),
            None,
            false,
        ))
        .await;
    }

    #[cfg(test)]
    pub async fn tick_priority_desync_failover_with_ladder_at(&self, now_unix: i64, now_ms: i64) {
        Box::pin(self.tick_priority_desync_failover_core(now_unix, now_ms, None, None, false))
            .await;
    }

    pub(super) async fn cleanup_disabled_desync_overrides(&self, now_unix: i64) {
        let to_restore: Vec<(String, String, String, String, Option<String>)> = {
            let Ok(guard) = priority_desync_states().lock() else {
                return;
            };
            guard
                .iter()
                .filter_map(|(group_tag, st)| {
                    let sel_tag = st.override_selector.clone()?;
                    let from_backup = st.override_target.clone()?;
                    let restore_target = st
                        .restore_target
                        .clone()
                        .unwrap_or_else(|| group_tag.clone());
                    Some((
                        group_tag.clone(),
                        sel_tag,
                        restore_target,
                        from_backup,
                        None,
                    ))
                })
                .collect()
        };
        for (group_tag, sel_tag, restore_target, from_backup, primary) in to_restore {
            let encoded = crate::store::url_encode_component(&sel_tag);
            let payload = json!({ "name": restore_target }).to_string();
            let _ =
                Box::pin(self.clash_request("PUT", &format!("/proxies/{encoded}"), Some(&payload)))
                    .await;
            #[cfg(feature = "switch-history")]
            if let Some(rec) = self.switch_history.get() {
                rec.record_desync_degradation_switch(
                    now_unix.max(0) as u64,
                    &group_tag,
                    &from_backup,
                    &restore_target,
                    2,
                    1,
                    false,
                    primary.as_deref(),
                    true,
                );
            }
            #[cfg(not(feature = "switch-history"))]
            let _ = (&group_tag, &from_backup, &primary, now_unix);
        }
        if let Ok(mut guard) = priority_desync_states().lock() {
            guard.clear();
            refresh_has_active_desync_override_locked(&guard);
        }
    }

    pub(super) async fn tick_priority_desync_failover_core(
        &self,
        now_unix: i64,
        now_ms: i64,
        cooldown_override_secs: Option<i64>,
        pre_fetched_conns: Option<String>,
        allow_oneshot_confirm: bool,
    ) {
        let (enabled, settings_snap, sections_snap, store_gen, sections_fp) = {
            let d = self.state.data.read().await;
            let enabled = d.settings.priority_desync_degradation_failover;
            let has_ov = has_active_desync_override();
            if !enabled && !has_ov {
                return;
            }
            let sections: Vec<DesyncSectionSnap> = d
                .sections
                .iter()
                .map(|s| DesyncSectionSnap {
                    id: s.id.clone(),
                    enabled: s.enabled,
                    balancer_refs: s.balancer_refs.clone(),
                    active_selected_tag: s.active_selected_tag.clone(),
                })
                .collect();
            let fp = compute_sections_desync_fingerprint(&d);
            (
                enabled,
                d.settings.clone(),
                sections,
                self.state.store_generation(),
                fp,
            )
        };

        if !enabled {
            Box::pin(self.cleanup_disabled_desync_overrides(now_unix)).await;
            return;
        }

        let (cfg_path, cfg_mtime_ns) =
            Self::resolve_runtime_config_mtime(&self.state, &settings_snap);
        let runtime_meta =
            Self::load_runtime_priority_metadata_for(&self.state, &settings_snap, None);
        let cached_plan = desync_eligibility_cache().lock().ok().and_then(|g| {
            g.as_ref()
                .filter(|c| {
                    c.store_gen == store_gen
                        && c.sections_fp == sections_fp
                        && c.config_path == cfg_path
                        && c.config_mtime_ns == cfg_mtime_ns
                        && c.enabled == enabled
                })
                .cloned()
        });
        let eligibility_plan = match cached_plan {
            Some(p) => p,
            None => {
                let meta_with_fallback = if runtime_meta.tiers_by_group.is_empty()
                    && runtime_meta.selectors.is_empty()
                {
                    let store_guard = self.state.data.read().await;
                    Self::load_runtime_priority_metadata_for(
                        &self.state,
                        &settings_snap,
                        Some(&store_guard),
                    )
                } else {
                    runtime_meta.clone()
                };
                let p = build_desync_eligibility_plan(
                    enabled,
                    &sections_snap,
                    &meta_with_fallback,
                    store_gen,
                    sections_fp,
                    cfg_path,
                    cfg_mtime_ns,
                );
                if let Ok(mut guard) = desync_eligibility_cache().lock() {
                    *guard = Some(p.clone());
                }
                p
            }
        };

        let has_active_bal_override = priority_desync_states().lock().ok().is_some_and(|g| {
            g.values()
                .any(|s| s.override_target.is_some() && s.is_balancer_group)
        });
        let has_any_ov = has_active_desync_override();
        if !eligibility_plan.has_eligible_section && !has_any_ov {
            return;
        }

        let need_failover_api = eligibility_plan.has_any_balancer || has_active_bal_override;
        let since_ms_opt = desync_telemetry_tracker()
            .lock()
            .ok()
            .map(|t| t.last_seen_flight_ms)
            .filter(|&ms| ms > 0);

        let conns_fut = async {
            if let Some(raw) = pre_fetched_conns {
                serde_json::from_str::<Value>(&raw).ok()
            } else {
                Box::pin(self.clash_request("GET", "/connections", None))
                    .await
                    .ok()
            }
        };
        let proxies_fut = Box::pin(self.clash_request("GET", "/proxies", None));
        let health_fut = Box::pin(self.get_core_health());
        let flight_fut =
            Box::pin(self.get_core_flight_query(false, None, None, None, None, since_ms_opt, 100));
        let failover_fut = async {
            if need_failover_api {
                Some(Box::pin(self.get_core_failover()).await)
            } else {
                None
            }
        };

        let (conns_val, proxies_res, health_res, flight_res, failover_val) =
            tokio::join!(conns_fut, proxies_fut, health_fut, flight_fut, failover_fut);

        let proxies_map = proxies_res
            .as_ref()
            .ok()
            .and_then(|v| v.get("proxies"))
            .and_then(Value::as_object);
        let health_val = health_res.ok();
        let flight_val = flight_res.ok();

        let mut group_contexts: Vec<(String, String, Vec<String>)> = Vec::new();
        let mut backup_selectors: Vec<(String, String)> = Vec::new();
        let mut candidate_groups: Vec<CandidateDesyncGroup> = Vec::new();
        let mut recovery_probes_needed: Vec<(String, String, u16, bool, bool, bool)> = Vec::new();
        let mut pending_confirm_targets: Vec<(String, String, String, u16, DesyncSuspectKind)> =
            Vec::new();
        let mut handled_selectors: HashSet<String> = HashSet::new();
        let mut nested_rotations: Vec<DesyncTickAction> = Vec::new();

        let mut verified_bulk_hosts: HashSet<String> = HashSet::new();
        {
            let core_restarted = if let Ok(mut tr) = desync_telemetry_tracker().lock() {
                let restarted = tr.sync_core_identity(health_val.as_ref());
                verified_bulk_hosts = tr.verified_bulk_hosts.clone();
                restarted
            } else {
                false
            };
            let Ok(mut states_guard) = priority_desync_states().lock() else {
                return;
            };
            if core_restarted {
                states_guard.clear();
                refresh_has_active_desync_override_locked(&states_guard);
            }
            if states_guard.len() > DESYNC_GROUP_TRACK_CAP {
                states_guard.retain(|_, s| s.override_target.is_some());
            }

            // Topology 1: `bal-<sec>-*` priority balancers from `/tachyon/failover`
            if let Some(groups) = failover_val
                .as_ref()
                .and_then(|v| v.get("groups"))
                .and_then(Value::as_array)
            {
                for group in groups {
                    let mode = group.get("mode").and_then(Value::as_str).unwrap_or("");
                    if !matches!(mode, "priority" | "failover" | "fallback") {
                        continue;
                    }
                    let Some(group_tag) = group.get("tag").and_then(Value::as_str) else {
                        continue;
                    };
                    let Some(group_current) = group
                        .get("current")
                        .or_else(|| group.get("now"))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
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
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .map(str::to_string)
                                    .collect();
                                if !items.is_empty() {
                                    tiers.push(items);
                                }
                            }
                        }
                    }
                    if tiers.is_empty()
                        && let Some(cfg_tiers) = runtime_meta.tiers_by_group.get(group_tag)
                    {
                        tiers = cfg_tiers.clone();
                    }
                    if tiers.is_empty()
                        && let Some(members) = group.get("members").and_then(Value::as_array)
                    {
                        let flat: Vec<String> = members
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .collect();
                        if flat.len() >= 2 {
                            tiers.push(vec![flat[0].clone()]);
                            tiers.push(flat[1..].to_vec());
                        }
                    }
                    if tiers.len() < 2 {
                        continue;
                    }
                    let has_desync_primary = tiers.first().is_some_and(|t0| {
                        t0.iter()
                            .any(|n| is_desync_outbound_tag(n, &runtime_meta.desync_tags))
                    });
                    let has_active_override = states_guard
                        .get(group_tag)
                        .is_some_and(|s| s.override_target.is_some());
                    if !has_desync_primary && !has_active_override {
                        continue;
                    }

                    let Some((_sec_id, sel_tag, sel_now, sel_members)) =
                        resolve_controlling_selector_for_priority_group(
                            group_tag,
                            &sections_snap,
                            proxies_map,
                        )
                    else {
                        continue;
                    };
                    handled_selectors.insert(sel_tag.clone());
                    let aliases = vec![sel_tag.clone()];
                    register_desync_candidate_group(
                        &mut states_guard,
                        group_tag.to_string(),
                        tiers,
                        sel_tag,
                        &sel_now,
                        sel_members,
                        group_tag.to_string(),
                        true,
                        group_current,
                        now_unix,
                        cooldown_override_secs,
                        &runtime_meta.desync_tags,
                        &verified_bulk_hosts,
                        proxies_map,
                        aliases,
                        &mut group_contexts,
                        &mut backup_selectors,
                        &mut pending_confirm_targets,
                        &mut recovery_probes_needed,
                        &mut candidate_groups,
                    );
                }
            }

            // Topology 2: Direct `sel-<sec>` Selectors without `bal-*`
            for sec_plan in &eligibility_plan.eligible_sections {
                if sec_plan.has_balancer || handled_selectors.contains(&sec_plan.sel_tag) {
                    continue;
                }
                let sel_tag = &sec_plan.sel_tag;
                let Some(pmap) = proxies_map else {
                    continue;
                };
                let Some(sel_obj) = pmap.get(sel_tag) else {
                    continue;
                };
                if !sel_obj
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|t| t.eq_ignore_ascii_case("selector"))
                {
                    continue;
                }
                let sel_members: Vec<String> = sel_obj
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
                if sel_members.len() < 2 {
                    continue;
                }
                let active_trim = sec_plan.active_selected_tag.trim();
                let meta_def = runtime_meta
                    .selectors
                    .get(sel_tag)
                    .map(|(_, d)| d.trim())
                    .unwrap_or("");
                let baseline_primary =
                    if !active_trim.is_empty() && sel_members.iter().any(|m| m == active_trim) {
                        active_trim.to_string()
                    } else if !meta_def.is_empty() && sel_members.iter().any(|m| m == meta_def) {
                        meta_def.to_string()
                    } else {
                        sel_members.first().cloned().unwrap_or_default()
                    };
                if !is_desync_outbound_tag(&baseline_primary, &runtime_meta.desync_tags) {
                    continue;
                }
                let backups: Vec<String> = sel_members
                    .iter()
                    .filter(|m| {
                        !is_desync_outbound_tag(m, &runtime_meta.desync_tags)
                            && !is_non_proxy_builtin_tag(m)
                            && !m.starts_with("bal-")
                    })
                    .cloned()
                    .collect();
                if backups.is_empty() {
                    continue;
                }
                let sel_now = sel_obj
                    .get("now")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let group_tag = sel_tag.clone();
                let tiers = vec![vec![baseline_primary.clone()], backups];
                register_desync_candidate_group(
                    &mut states_guard,
                    group_tag,
                    tiers,
                    sel_tag.clone(),
                    &sel_now,
                    sel_members,
                    baseline_primary.clone(),
                    false,
                    &baseline_primary,
                    now_unix,
                    cooldown_override_secs,
                    &runtime_meta.desync_tags,
                    &verified_bulk_hosts,
                    proxies_map,
                    Vec::new(),
                    &mut group_contexts,
                    &mut backup_selectors,
                    &mut pending_confirm_targets,
                    &mut recovery_probes_needed,
                    &mut candidate_groups,
                );
            }

            refresh_has_active_desync_override_locked(&states_guard);
        }

        if candidate_groups.is_empty() {
            return;
        }

        // Ingest runtime telemetry and decide active suspect probes under tracker lock.
        let allow_short_shaping_window =
            !allow_oneshot_confirm && !pending_confirm_targets.is_empty();
        let mut tracked = if let Ok(mut tr) = desync_telemetry_tracker().lock() {
            let mut t = collect_desync_runtime_telemetry(
                &mut tr,
                now_ms,
                DesyncTelemetryBatch {
                    anomalies: None,
                    connections: conns_val.as_ref(),
                    health: health_val.as_ref(),
                    flight: flight_val.as_ref(),
                },
                &group_contexts,
                &backup_selectors,
                allow_short_shaping_window,
            );
            for (grp, target) in &t.control_targets {
                if tr.last_control_targets.len() >= DESYNC_GROUP_TRACK_CAP
                    && !tr.last_control_targets.contains_key(grp)
                {
                    tr.last_control_targets.clear();
                }
                tr.last_control_targets.insert(grp.clone(), target.clone());
            }
            for (grp, target) in &t.seen_targets {
                if tr.last_seen_targets.len() >= DESYNC_GROUP_TRACK_CAP
                    && !tr.last_seen_targets.contains_key(grp)
                {
                    tr.last_seen_targets.clear();
                }
                tr.last_seen_targets.insert(grp.clone(), target.clone());
            }
            // Merge persisted last_control_targets into out for groups without fresh control targets this tick
            for (grp, target) in &tr.last_control_targets {
                t.control_targets
                    .entry(grp.clone())
                    .or_insert_with(|| target.clone());
            }
            for (grp, target) in &tr.last_seen_targets {
                t.seen_targets
                    .entry(grp.clone())
                    .or_insert_with(|| target.clone());
            }
            verified_bulk_hosts = tr.verified_bulk_hosts.clone();
            t
        } else {
            TrackedDesyncInputs::default()
        };

        let mut suspect_probes_to_run: Vec<DesyncSuspectTarget> = Vec::new();
        {
            let Ok(tr) = desync_telemetry_tracker().lock() else {
                return;
            };
            let Ok(states_guard) = priority_desync_states().lock() else {
                return;
            };
            let mut seen_probe_keys: HashSet<(String, String, u16)> = HashSet::new();
            for cand in &tracked.suspect_targets {
                if cand.kind == DesyncSuspectKind::Throttle {
                    continue;
                }
                let pkey = (cand.group_tag.clone(), cand.host.clone(), cand.port);
                if !seen_probe_keys.insert(pkey.clone()) {
                    continue;
                }
                let cached = tr.probe_cache.get(&pkey);
                let pending_confirm = states_guard
                    .get(&cand.group_tag)
                    .and_then(|s| s.consecutive_degraded.get(&cand.node))
                    .copied()
                    .unwrap_or(0)
                    == 1;
                if let Some(c) = cached {
                    let age_ms = now_ms.saturating_sub(c.last_probed_ms);
                    let age_secs = age_ms / 1_000;
                    match (&c.verdict, cand.kind) {
                        (DesyncProbeVerdict::Healthy, DesyncSuspectKind::ShortCompleted)
                            if age_secs < DESYNC_DEGRADATION_HEALTHY_PROBE_BACKOFF_SECS =>
                        {
                            continue;
                        }
                        (
                            DesyncProbeVerdict::Healthy | DesyncProbeVerdict::CleanMediaClosedShort,
                            _,
                        ) if age_secs < DESYNC_DEGRADATION_PROBE_COOLDOWN_SECS => {
                            continue;
                        }
                        (DesyncProbeVerdict::Degraded(_), _)
                            if !pending_confirm
                                && age_secs < DESYNC_DEGRADATION_PROBE_COOLDOWN_SECS =>
                        {
                            let entry = tracked.telemetry.entry(cand.node.clone()).or_default();
                            entry.handshake_ok = true;
                            entry.stall_count = entry.stall_count.saturating_add(1);
                            continue;
                        }
                        (DesyncProbeVerdict::Degraded(_), _)
                            if pending_confirm && age_ms < 1_200 =>
                        {
                            continue;
                        }
                        _ => {}
                    }
                }
                suspect_probes_to_run.push(cand.clone());
                if suspect_probes_to_run.len() >= 2 {
                    break;
                }
            }

            for (group_tag, node, host, port, kind) in pending_confirm_targets {
                if kind == DesyncSuspectKind::Throttle {
                    continue;
                }
                if suspect_probes_to_run.len() >= 2 || tracked.has_healthy_bulk.contains(&node) {
                    continue;
                }
                let pkey = (group_tag.clone(), host.clone(), port);
                if !seen_probe_keys.insert(pkey.clone()) {
                    continue;
                }
                let can_probe = tr
                    .probe_cache
                    .get(&pkey)
                    .is_none_or(|c| now_ms.saturating_sub(c.last_probed_ms) >= 1_200);
                if can_probe {
                    suspect_probes_to_run.push(DesyncSuspectTarget {
                        conn_id: None,
                        group_tag,
                        node,
                        host,
                        port,
                        kind,
                    });
                }
            }
        }

        // Lazy fetch `/tachyon/desync/domains` ONLY when active probe(s) will actually be issued.
        let domains_val = if !suspect_probes_to_run.is_empty() || !recovery_probes_needed.is_empty()
        {
            Box::pin(self.clash_request("GET", "/tachyon/desync/domains", None))
                .await
                .ok()
        } else {
            None
        };

        let mut suspect_probe_results: Vec<(DesyncSuspectTarget, DesyncProbeVerdict)> = Vec::new();
        let mut probed_hosts: HashSet<(String, String, u16)> = HashSet::new();
        for cand in suspect_probes_to_run {
            probed_hosts.insert((cand.group_tag.clone(), cand.host.clone(), cand.port));
            let recipe_id = lookup_desync_recipe_id(domains_val.as_ref(), &cand.host);
            let mut verdict = self
                .probe_desync_target_verdict(
                    &cand.host,
                    cand.port,
                    recipe_id,
                    false,
                    false,
                    &verified_bulk_hosts,
                )
                .await;
            if recipe_id.is_none()
                && matches!(&verdict, DesyncProbeVerdict::Degraded(r) if r == "connect_err")
                && cand.kind != DesyncSuspectKind::FlightError
            {
                verdict = DesyncProbeVerdict::Inconclusive;
            }
            if matches!(verdict, DesyncProbeVerdict::CleanMediaClosedShort) {
                // If a short-root media edge returned clean fast ClosedShort, also probe the group's
                // >32 KiB control-plane target if known (e.g. control.test.local) so link-wide Cap16k is caught.
                if let Some((ctrl_host, ctrl_port)) =
                    tracked.control_targets.get(&cand.group_tag).cloned()
                    && !probed_hosts.contains(&(
                        cand.group_tag.clone(),
                        ctrl_host.clone(),
                        ctrl_port,
                    ))
                {
                    probed_hosts.insert((cand.group_tag.clone(), ctrl_host.clone(), ctrl_port));
                    let ctrl_rid = lookup_desync_recipe_id(domains_val.as_ref(), &ctrl_host);
                    let mut ctrl_verdict = self
                        .probe_desync_target_verdict(
                            &ctrl_host,
                            ctrl_port,
                            ctrl_rid,
                            false,
                            false,
                            &verified_bulk_hosts,
                        )
                        .await;
                    if ctrl_rid.is_none()
                        && matches!(&ctrl_verdict, DesyncProbeVerdict::Degraded(r) if r == "connect_err")
                    {
                        ctrl_verdict = DesyncProbeVerdict::Inconclusive;
                    }
                    suspect_probe_results.push((
                        DesyncSuspectTarget {
                            conn_id: None,
                            group_tag: cand.group_tag.clone(),
                            node: cand.node.clone(),
                            host: ctrl_host,
                            port: ctrl_port,
                            kind: DesyncSuspectKind::Cap16kStall,
                        },
                        ctrl_verdict,
                    ));
                }
            }
            suspect_probe_results.push((cand, verdict));
        }

        let mut recovery_probe_results: HashMap<String, DesyncProbeVerdict> = HashMap::new();
        for (
            group_tag,
            host,
            port,
            degraded_by_connect_err,
            degraded_by_shaping,
            allow_media_closed,
        ) in recovery_probes_needed.into_iter().take(2)
        {
            let recipe_id = lookup_desync_recipe_id(domains_val.as_ref(), &host);
            let mut verdict = self
                .probe_desync_target_verdict(
                    &host,
                    port,
                    recipe_id,
                    degraded_by_shaping,
                    allow_media_closed,
                    &verified_bulk_hosts,
                )
                .await;
            if recipe_id.is_none()
                && matches!(&verdict, DesyncProbeVerdict::Degraded(r) if r == "connect_err")
                && !degraded_by_connect_err
            {
                verdict = DesyncProbeVerdict::Healthy;
            }
            if allow_media_closed
                && matches!(verdict, DesyncProbeVerdict::Healthy)
                && tracked.health_caps_or_degs_delta > 0
            {
                verdict = DesyncProbeVerdict::Degraded("media_post_hs_cap".to_string());
            }
            recovery_probe_results.insert(group_tag, verdict);
        }

        // Apply probe verdicts into tracker cache & telemetry, including verified_idle_conns immunity.
        let mut confirmed_target_by_group: HashMap<String, (String, u16, bool, bool)> =
            HashMap::new();
        let mut verified_targets: HashSet<(String, String, u16)> = HashSet::new();
        let mut cleared_control_hosts: HashSet<(String, String)> = HashSet::new();
        if let Ok(mut tr) = desync_telemetry_tracker().lock() {
            for (cand, verdict) in suspect_probe_results {
                let pkey = (cand.group_tag.clone(), cand.host.clone(), cand.port);
                if tr.probe_cache.len() >= DESYNC_PROBE_CACHE_CAP
                    && !tr.probe_cache.contains_key(&pkey)
                {
                    tr.probe_cache.clear();
                }
                tr.probe_cache.insert(
                    pkey,
                    DesyncProbeCacheEntry {
                        last_probed_ms: now_ms,
                        verdict: verdict.clone(),
                    },
                );
                match verdict {
                    DesyncProbeVerdict::Healthy | DesyncProbeVerdict::CleanMediaClosedShort => {
                        if matches!(verdict, DesyncProbeVerdict::CleanMediaClosedShort) {
                            let norm = normalize_desync_host(&cand.host);
                            if tr
                                .last_control_targets
                                .get(&cand.group_tag)
                                .is_some_and(|(ch, _)| normalize_desync_host(ch) == norm)
                            {
                                tr.last_control_targets.remove(&cand.group_tag);
                            }
                            if tracked
                                .control_targets
                                .get(&cand.group_tag)
                                .is_some_and(|(ch, _)| normalize_desync_host(ch) == norm)
                            {
                                tracked.control_targets.remove(&cand.group_tag);
                            }
                            cleared_control_hosts.insert((cand.group_tag.clone(), norm));
                        }
                        verified_targets.insert((
                            cand.group_tag.clone(),
                            cand.host.clone(),
                            cand.port,
                        ));
                        if let Some((cid, dl)) = cand.conn_id {
                            if tr.verified_idle_conns.len() >= DESYNC_VERIFIED_IDLE_CAP
                                && !tr.verified_idle_conns.contains_key(&cid)
                            {
                                tr.verified_idle_conns.clear();
                            }
                            tr.verified_idle_conns.insert(cid, dl);
                        }
                    }
                    DesyncProbeVerdict::Degraded(ref why) => {
                        let entry = tracked.telemetry.entry(cand.node.clone()).or_default();
                        entry.handshake_ok = true;
                        entry.stall_count = entry.stall_count.saturating_add(1);
                        confirmed_target_by_group.entry(cand.group_tag).or_insert((
                            cand.host,
                            cand.port,
                            why == "connect_err",
                            false,
                        ));
                    }
                    DesyncProbeVerdict::Inconclusive => {}
                }
            }
            if !verified_targets.is_empty() {
                for cand in &tracked.suspect_targets {
                    if let Some((ref cid, dl)) = cand.conn_id
                        && verified_targets.contains(&(
                            cand.group_tag.clone(),
                            cand.host.clone(),
                            cand.port,
                        ))
                    {
                        if tr.verified_idle_conns.len() >= DESYNC_VERIFIED_IDLE_CAP
                            && !tr.verified_idle_conns.contains_key(cid)
                        {
                            tr.verified_idle_conns.clear();
                        }
                        tr.verified_idle_conns.insert(cid.clone(), dl);
                    }
                }
            }
        }

        for cand in &tracked.suspect_targets {
            confirmed_target_by_group
                .entry(cand.group_tag.clone())
                .or_insert_with(|| {
                    (
                        cand.host.clone(),
                        cand.port,
                        cand.kind == DesyncSuspectKind::FlightError,
                        cand.kind == DesyncSuspectKind::Throttle,
                    )
                });
        }

        let mut actions: Vec<DesyncTickAction> = Vec::new();
        let mut need_oneshot_confirm = false;
        {
            let Ok(mut states_guard) = priority_desync_states().lock() else {
                return;
            };
            for CandidateDesyncGroup {
                group_tag,
                tiers,
                sel_tag,
                sel_members,
                restore_target,
                is_balancer_group,
                effective_current,
                override_active,
            } in candidate_groups
            {
                let mut urltest_healthy = HashMap::new();
                for tier in &tiers {
                    for node in tier {
                        let ok = resolve_proxy_node_healthy(node, &group_tag, proxies_map);
                        urltest_healthy.insert(node.clone(), ok);
                    }
                }
                let primary_node = tiers
                    .first()
                    .and_then(|t| t.first())
                    .cloned()
                    .unwrap_or_default();

                let st = states_guard.entry(group_tag.clone()).or_default();
                if let Some((ref ch, _)) = st.last_control_target
                    && cleared_control_hosts
                        .contains(&(group_tag.clone(), normalize_desync_host(ch)))
                {
                    st.last_control_target = None;
                }
                if let Some(ctrl) = tracked.control_targets.get(&group_tag) {
                    st.last_control_target = Some(ctrl.clone());
                }
                if let Some(seen) = tracked.seen_targets.get(&group_tag) {
                    st.last_seen_host_port = Some(seen.clone());
                }
                if let Some((h, p, by_conn_err, by_shaping)) =
                    confirmed_target_by_group.get(&group_tag)
                {
                    if !override_active {
                        st.degraded_host_port = Some((h.clone(), *p));
                        st.degraded_by_connect_err = *by_conn_err;
                        st.degraded_by_shaping = *by_shaping;
                    }
                } else if !override_active
                    && tracked.shaping_nodes.contains(&effective_current)
                    && st.degraded_host_port.is_none()
                {
                    st.degraded_by_shaping = true;
                    if let Some(ctrl) = st
                        .last_control_target
                        .as_ref()
                        .or(st.last_seen_host_port.as_ref())
                    {
                        st.degraded_host_port = Some(ctrl.clone());
                    }
                }

                let mut pending = PendingDesyncGroup {
                    group_tag: group_tag.clone(),
                    tiers,
                    sel_tag,
                    sel_members,
                    restore_target,
                    is_balancer_group,
                    effective_current,
                    urltest_healthy,
                    primary_node: primary_node.clone(),
                    override_active,
                    hold_within_cooldown: false,
                    hold_backup_busy: false,
                    recovery_probe_throttled: false,
                    recovery_probe_outcome: recovery_probe_results.remove(&group_tag),
                    backup_unhealthy: false,
                };

                if pending.override_active {
                    let backup_bps = tracked
                        .backup_bps_by_group
                        .get(&pending.group_tag)
                        .copied()
                        .unwrap_or(0);
                    if tracked.backup_sampled_groups.contains(&pending.group_tag) {
                        if backup_bps >= DESYNC_BACKUP_IDLE_MAX_BPS {
                            st.backup_idle_streak = 0;
                        } else {
                            st.backup_idle_streak = st.backup_idle_streak.saturating_add(1);
                        }
                    }

                    let cur_healthy = pending
                        .urltest_healthy
                        .get(&pending.effective_current)
                        .copied()
                        .unwrap_or(true);
                    let q_until = if let Some(ov_secs) = cooldown_override_secs {
                        st.override_since_unix.saturating_add(ov_secs)
                    } else {
                        let step_secs = DESYNC_QUARANTINE_LADDER_SECS[st.quarantine_step.min(3)];
                        st.quarantine_until_unix
                            .max(st.override_since_unix.saturating_add(step_secs))
                    };
                    if !cur_healthy {
                        pending.backup_unhealthy = true;
                    } else if now_unix < q_until {
                        pending.hold_within_cooldown = true;
                    } else if let Some(passed_at) = st.recovery_probes_passed_at_unix {
                        let defer_elapsed = now_unix.saturating_sub(passed_at);
                        if defer_elapsed < DESYNC_RECOVERY_DEFERRAL_CAP_SECS
                            && (backup_bps >= DESYNC_BACKUP_IDLE_MAX_BPS
                                || st.backup_idle_streak < DESYNC_BACKUP_IDLE_TICKS_REQUIRED)
                        {
                            pending.hold_backup_busy = true;
                        }
                    } else if let Some(ref outcome) = pending.recovery_probe_outcome {
                        st.last_recovery_probe_unix = now_unix;
                        if matches!(outcome, DesyncProbeVerdict::Inconclusive) {
                            pending.recovery_probe_throttled = true;
                        } else if matches!(outcome, DesyncProbeVerdict::Healthy)
                            && st
                                .consecutive_healthy
                                .get(&pending.primary_node)
                                .copied()
                                .unwrap_or(0)
                                .saturating_add(1)
                                >= DESYNC_DEGRADATION_RECOVERY_THRESHOLD
                            && (backup_bps >= DESYNC_BACKUP_IDLE_MAX_BPS
                                || st.backup_idle_streak < DESYNC_BACKUP_IDLE_TICKS_REQUIRED)
                        {
                            // Healthy recovery probes just reached threshold, but backup is still busy;
                            // latch passed_at timestamp and hold until idle-window opens.
                            st.consecutive_healthy.insert(
                                pending.primary_node.clone(),
                                DESYNC_DEGRADATION_RECOVERY_THRESHOLD,
                            );
                            st.recovery_probes_passed_at_unix = Some(now_unix);
                            pending.hold_backup_busy = true;
                        }
                    } else if st
                        .last_control_target
                        .as_ref()
                        .or(st.degraded_host_port.as_ref())
                        .or(st.last_seen_host_port.as_ref())
                        .is_some()
                        && pending
                            .urltest_healthy
                            .get(&pending.primary_node)
                            .copied()
                            .unwrap_or(true)
                    {
                        pending.recovery_probe_throttled = true;
                    }
                }

                if pending.backup_unhealthy {
                    let nested_switch = proxies_map
                        .and_then(|pm| pm.get(&pending.effective_current))
                        .filter(|obj| {
                            obj.get("type")
                                .and_then(Value::as_str)
                                .is_some_and(|t| t.eq_ignore_ascii_case("selector"))
                        })
                        .and_then(|nested_obj| {
                            let nested_now = nested_obj
                                .get("now")
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|s| !s.is_empty())?;
                            let nested_members: Vec<String> = nested_obj
                                .get("all")
                                .and_then(Value::as_array)?
                                .iter()
                                .filter_map(Value::as_str)
                                .map(str::to_string)
                                .collect();
                            let nested_tiers = vec![vec![], nested_members.clone()];
                            let next_slot = pick_best_backup_candidate(
                                &nested_tiers,
                                &nested_members,
                                Some(nested_now),
                                &pending.effective_current,
                                &runtime_meta.desync_tags,
                                proxies_map,
                            )?;
                            Some((nested_now.to_string(), next_slot))
                        });
                    if let Some(next_bak) = pick_best_backup_candidate(
                        &pending.tiers,
                        &pending.sel_members,
                        Some(&pending.effective_current),
                        &pending.group_tag,
                        &runtime_meta.desync_tags,
                        proxies_map,
                    ) {
                        actions.push(DesyncTickAction::SwitchBackupPeer {
                            group_tag: pending.group_tag,
                            put_selector: pending.sel_tag,
                            keep_override_target: None,
                            from_backup: pending.effective_current,
                            to_backup: next_bak,
                            primary: (!pending.primary_node.is_empty())
                                .then_some(pending.primary_node),
                            reason: "backup_unhealthy".to_string(),
                        });
                    } else if let Some((nested_now, next_slot)) = nested_switch {
                        nested_rotations.push(DesyncTickAction::SwitchBackupPeer {
                            group_tag: pending.group_tag,
                            put_selector: pending.effective_current.clone(),
                            keep_override_target: Some(pending.effective_current),
                            from_backup: nested_now,
                            to_backup: next_slot,
                            primary: (!pending.primary_node.is_empty())
                                .then_some(pending.primary_node),
                            reason: "backup_slot_unhealthy".to_string(),
                        });
                    } else if pending
                        .urltest_healthy
                        .get(&pending.primary_node)
                        .copied()
                        .unwrap_or(true)
                    {
                        actions.push(DesyncTickAction::RestorePriorityGroup {
                            group_tag: pending.group_tag,
                            sel_tag: pending.sel_tag,
                            restore_target: pending.restore_target,
                            from_backup: pending.effective_current,
                            old_level: 2,
                            new_level: 1,
                            primary: (!pending.primary_node.is_empty())
                                .then_some(pending.primary_node),
                        });
                    }
                    continue;
                }

                if pending.hold_within_cooldown
                    || pending.hold_backup_busy
                    || pending.recovery_probe_throttled
                {
                    if let Some(DesyncProbeVerdict::Degraded(_)) = pending.recovery_probe_outcome {
                        st.consecutive_healthy.insert(pending.primary_node, 0);
                    }
                    continue;
                }

                let mut local_telemetry = tracked.telemetry.clone();
                if let Some(DesyncProbeVerdict::Degraded(_)) = pending.recovery_probe_outcome {
                    let entry = local_telemetry
                        .entry(pending.primary_node.clone())
                        .or_default();
                    entry.handshake_ok = true;
                    entry.stall_count = entry.stall_count.saturating_add(1);
                }

                // If backup already passed recovery probes and was waiting for idle window, restore directly.
                if pending.override_active && st.recovery_probes_passed_at_unix.is_some() {
                    actions.push(DesyncTickAction::RestorePriorityGroup {
                        group_tag: pending.group_tag,
                        sel_tag: pending.sel_tag,
                        restore_target: pending.restore_target,
                        from_backup: pending.effective_current,
                        old_level: 2,
                        new_level: 1,
                        primary: (!pending.primary_node.is_empty()).then_some(pending.primary_node),
                    });
                    continue;
                }

                let prev_streak = st
                    .consecutive_degraded
                    .get(&pending.primary_node)
                    .copied()
                    .unwrap_or(0);
                let decision = evaluate_priority_with_desync_degradation(
                    true,
                    &pending.tiers,
                    &pending.effective_current,
                    None,
                    &pending.urltest_healthy,
                    &local_telemetry,
                    st,
                );
                let new_streak = st
                    .consecutive_degraded
                    .get(&pending.primary_node)
                    .copied()
                    .unwrap_or(0);

                if !pending.override_active {
                    if new_streak == 0 {
                        st.pending_suspect = None;
                        if decision.is_none() {
                            st.degraded_host_port = None;
                            st.degraded_by_connect_err = false;
                            st.degraded_by_shaping = false;
                        }
                    } else if new_streak == 1 && prev_streak == 0 {
                        let is_shaping_only = tracked.shaping_nodes.contains(&pending.primary_node)
                            && local_telemetry
                                .get(&pending.primary_node)
                                .is_none_or(|t| t.stall_count == 0 && t.truncated_responses == 0)
                            && tracked.health_caps_or_degs_delta == 0;
                        if !is_shaping_only {
                            need_oneshot_confirm = true;
                        }
                        let kind_code = if tracked.suspect_targets.iter().any(|t| {
                            t.group_tag == pending.group_tag
                                && t.kind == DesyncSuspectKind::FlightError
                        }) {
                            1
                        } else if tracked.shaping_nodes.contains(&pending.primary_node) {
                            2
                        } else if tracked.suspect_targets.iter().any(|t| {
                            t.group_tag == pending.group_tag
                                && t.kind == DesyncSuspectKind::ShortCompleted
                        }) {
                            3
                        } else {
                            0
                        };
                        if let Some((h, p, _, _)) =
                            confirmed_target_by_group.get(&pending.group_tag)
                        {
                            st.pending_suspect = Some((h.clone(), *p, kind_code));
                        } else if let Some((h, p)) = st
                            .last_control_target
                            .as_ref()
                            .or(st.last_seen_host_port.as_ref())
                        {
                            st.pending_suspect = Some((h.clone(), *p, kind_code));
                        }
                    }
                }

                if let Some(decision) = decision {
                    if !decision.on_backup && pending.override_active {
                        actions.push(DesyncTickAction::RestorePriorityGroup {
                            group_tag: pending.group_tag,
                            sel_tag: pending.sel_tag,
                            restore_target: pending.restore_target,
                            from_backup: decision.from,
                            old_level: decision.old_level,
                            new_level: decision.new_level,
                            primary: (!pending.primary_node.is_empty())
                                .then_some(pending.primary_node),
                        });
                    } else if decision.on_backup {
                        let chosen_backup = pick_best_backup_candidate(
                            &pending.tiers,
                            &pending.sel_members,
                            None,
                            &pending.group_tag,
                            &runtime_meta.desync_tags,
                            proxies_map,
                        );
                        if let Some(to_backup) = chosen_backup {
                            let next_step = if st.last_recovered_unix > 0
                                && now_unix.saturating_sub(st.last_recovered_unix)
                                    <= DESYNC_HEALTHY_STEP_RESET_SECS
                            {
                                st.quarantine_step.saturating_add(1).min(3)
                            } else {
                                0
                            };
                            let quarantine_secs = cooldown_override_secs
                                .unwrap_or(DESYNC_QUARANTINE_LADDER_SECS[next_step]);
                            let by_shaping = st.degraded_by_shaping
                                || (tracked.shaping_nodes.contains(&pending.primary_node)
                                    && local_telemetry.get(&pending.primary_node).is_none_or(
                                        |t| t.stall_count == 0 && t.truncated_responses == 0,
                                    ));
                            actions.push(DesyncTickAction::SwitchToBackup {
                                group_tag: pending.group_tag,
                                sel_tag: pending.sel_tag,
                                restore_target: pending.restore_target,
                                is_balancer_group: pending.is_balancer_group,
                                from_leaf: decision.from,
                                to_backup,
                                old_level: decision.old_level,
                                new_level: decision.new_level,
                                primary: (!pending.primary_node.is_empty())
                                    .then_some(pending.primary_node),
                                degraded_target: st.degraded_host_port.clone(),
                                degraded_by_connect_err: st.degraded_by_connect_err,
                                degraded_by_shaping: by_shaping,
                                control_target: st.last_control_target.clone(),
                                health_desync_total: tracked.health_desync_total,
                                quarantine_secs,
                                quarantine_step: next_step,
                                reason: decision.reason,
                            });
                        }
                    }
                }
            }
        }
        actions.extend(nested_rotations);

        let mut switched_to_backup = false;
        for action in actions {
            match action {
                DesyncTickAction::SwitchToBackup {
                    group_tag,
                    sel_tag,
                    restore_target,
                    is_balancer_group,
                    from_leaf,
                    to_backup,
                    old_level,
                    new_level,
                    primary,
                    degraded_target,
                    degraded_by_connect_err,
                    degraded_by_shaping,
                    control_target,
                    health_desync_total,
                    quarantine_secs,
                    quarantine_step,
                    reason,
                } => {
                    let encoded = crate::store::url_encode_component(&sel_tag);
                    let payload = json!({ "name": to_backup }).to_string();
                    let put_res = Box::pin(self.clash_request(
                        "PUT",
                        &format!("/proxies/{encoded}"),
                        Some(&payload),
                    ))
                    .await;
                    if put_res.is_ok() {
                        switched_to_backup = true;
                        if let Ok(mut guard) = priority_desync_states().lock()
                            && let Some(st) = guard.get_mut(&group_tag)
                        {
                            st.override_selector = Some(sel_tag.clone());
                            st.override_target = Some(to_backup.clone());
                            st.override_section_id =
                                sel_tag.strip_prefix("sel-").map(str::to_string);
                            st.restore_target = Some(restore_target);
                            st.is_balancer_group = is_balancer_group;
                            st.override_since_unix = now_unix;
                            st.quarantine_until_unix = now_unix.saturating_add(quarantine_secs);
                            st.quarantine_step = quarantine_step;
                            if st.degraded_host_port.is_none() {
                                st.degraded_host_port = degraded_target;
                                st.degraded_by_connect_err = degraded_by_connect_err;
                            }
                            st.degraded_by_shaping = degraded_by_shaping;
                            if st.last_control_target.is_none() {
                                st.last_control_target = control_target;
                            }
                            st.pending_suspect = None;
                            st.recovery_probes_passed_at_unix = None;
                            st.backup_idle_streak = 0;
                            st.failover_health_desync_total = health_desync_total;
                            st.on_backup = true;
                            refresh_has_active_desync_override_locked(&guard);
                        }
                        let _ = Box::pin(self.reset_core_outbound(
                            &from_leaf,
                            true,
                            Some(DESYNC_DEGRADATION_RESET_STALLED_MS),
                        ))
                        .await;
                        #[cfg(feature = "switch-history")]
                        if let Some(rec) = self.switch_history.get() {
                            rec.record_desync_degradation_switch(
                                now_unix.max(0) as u64,
                                &group_tag,
                                &from_leaf,
                                &to_backup,
                                old_level,
                                new_level,
                                true,
                                primary.as_deref(),
                                false,
                            );
                        }
                        #[cfg(not(feature = "switch-history"))]
                        let _ = (&primary, old_level, new_level);

                        self.state.live.write().await.push_event(
                            "warn",
                            "priority_failover",
                            &format!(
                                "{sel_tag} ({group_tag}): {from_leaf} -> {to_backup} ({reason}, quarantine={quarantine_secs}s)"
                            ),
                        );
                    } else if let Ok(mut guard) = priority_desync_states().lock()
                        && let Some(st) = guard.get_mut(&group_tag)
                    {
                        st.on_backup = false;
                    }
                }
                DesyncTickAction::SwitchBackupPeer {
                    group_tag,
                    put_selector,
                    keep_override_target,
                    from_backup,
                    to_backup,
                    primary,
                    reason,
                } => {
                    let encoded = crate::store::url_encode_component(&put_selector);
                    let payload = json!({ "name": to_backup }).to_string();
                    let put_res = Box::pin(self.clash_request(
                        "PUT",
                        &format!("/proxies/{encoded}"),
                        Some(&payload),
                    ))
                    .await;
                    if put_res.is_ok() {
                        if let Ok(mut guard) = priority_desync_states().lock()
                            && let Some(st) = guard.get_mut(&group_tag)
                        {
                            // Preserve remaining quarantine timer and step during intra-quarantine rotation.
                            if keep_override_target.is_none() {
                                st.override_target = Some(to_backup.clone());
                            }
                            st.on_backup = true;
                            refresh_has_active_desync_override_locked(&guard);
                        }
                        #[cfg(feature = "switch-history")]
                        if let Some(rec) = self.switch_history.get() {
                            rec.record_desync_degradation_switch(
                                now_unix.max(0) as u64,
                                &group_tag,
                                &from_backup,
                                &to_backup,
                                2,
                                2,
                                true,
                                primary.as_deref(),
                                false,
                            );
                        }
                        #[cfg(not(feature = "switch-history"))]
                        let _ = &primary;

                        self.state.live.write().await.push_event(
                            "warn",
                            "priority_failover",
                            &format!(
                                "{put_selector} ({group_tag}): {from_backup} -> {to_backup} ({reason})"
                            ),
                        );
                    }
                }
                DesyncTickAction::RestorePriorityGroup {
                    group_tag,
                    sel_tag,
                    restore_target,
                    from_backup,
                    old_level,
                    new_level,
                    primary,
                } => {
                    let encoded = crate::store::url_encode_component(&sel_tag);
                    let payload = json!({ "name": restore_target }).to_string();
                    let put_res = Box::pin(self.clash_request(
                        "PUT",
                        &format!("/proxies/{encoded}"),
                        Some(&payload),
                    ))
                    .await;
                    if put_res.is_ok() {
                        if let Ok(mut guard) = priority_desync_states().lock()
                            && let Some(st) = guard.get_mut(&group_tag)
                        {
                            clear_override_fields(st);
                            st.last_recovered_unix = now_unix;
                            st.consecutive_degraded.clear();
                            st.consecutive_healthy.clear();
                            refresh_has_active_desync_override_locked(&guard);
                        }
                        #[cfg(feature = "switch-history")]
                        if let Some(rec) = self.switch_history.get() {
                            rec.record_desync_degradation_switch(
                                now_unix.max(0) as u64,
                                &group_tag,
                                &from_backup,
                                &restore_target,
                                old_level,
                                new_level,
                                false,
                                primary.as_deref(),
                                true,
                            );
                        }
                        #[cfg(not(feature = "switch-history"))]
                        let _ = (&primary, old_level, new_level);

                        self.state.live.write().await.push_event(
                            "info",
                            "priority_failover",
                            &format!(
                                "{sel_tag} ({group_tag}): {from_backup} -> {restore_target} (higher_priority_eligible)"
                            ),
                        );
                    } else if let Ok(mut guard) = priority_desync_states().lock()
                        && let Some(st) = guard.get_mut(&group_tag)
                    {
                        st.on_backup = true;
                    }
                }
            }
        }

        if allow_oneshot_confirm
            && need_oneshot_confirm
            && !switched_to_backup
            && self
                .desync_confirm_in_flight
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        {
            if let Some(mgr) = self.self_weak.upgrade() {
                tokio::spawn(async move {
                    struct ConfirmGuard<'a>(&'a AtomicBool);
                    impl Drop for ConfirmGuard<'_> {
                        fn drop(&mut self) {
                            self.0.store(false, Ordering::Release);
                        }
                    }
                    let _guard = ConfirmGuard(&mgr.desync_confirm_in_flight);
                    tokio::time::sleep(Duration::from_millis(1500)).await;
                    if mgr.is_manually_stopped() || !mgr.state.live.read().await.core_running {
                        return;
                    }
                    let _eval = mgr.desync_eval_lock.lock().await;
                    Box::pin(mgr.tick_priority_desync_failover_live(None, false)).await;
                });
            } else {
                self.desync_confirm_in_flight
                    .store(false, Ordering::Release);
            }
        }
    }
}
