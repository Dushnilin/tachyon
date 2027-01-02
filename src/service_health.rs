//! Deterministic Causal Service Health FSM for Tachyon Watchdog (Full-only).
//!
//! Computes global and per-section health with cold-start / insufficient-telemetry
//! `Unknown` handling, cumulative-counter delta tracking, WAN/DNS/firewall root-cause
//! isolation, `sel-*` -> `bal-*` -> leaf attribution (including single-outbound sections),
//! Kill Switch / manual-pin enforcement, and anti-flap hysteresis.
//!
//! Modes (`GlobalSettings::service_health_mode`):
//! - `"off"` (default): inactive, zero extra work or mutations.
//! - `"diagnostic"`: observes and reports causal health without mutating state.
//! - `"assist"`: additionally emits bounded recovery hints for non-pinned
//!   auto-failover selectors when WAN/DNS/firewall are healthy, a healthy backup
//!   exists, and Kill Switch stays intact. Never uses latency/jitter/loss/speed
//!   to auto-switch in Priority-only mode and never creates a second conflicting
//!   routing controller.

use std::collections::{HashMap, HashSet, VecDeque};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::store::{GlobalSettings, RouterStoreData, RoutingSection};

const MAX_SEEN_FLIGHT_IDS: usize = 512;
const ASSIST_COOLDOWN_SECS: i64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ServiceHealthMode {
    #[default]
    Off,
    Diagnostic,
    Assist,
}

impl ServiceHealthMode {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "diagnostic" | "diag" | "observe" => Self::Diagnostic,
            "assist" | "auto" | "active" => Self::Assist,
            _ => Self::Off,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Diagnostic => "diagnostic",
            Self::Assist => "assist",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HealthStatus {
    #[default]
    Unknown,
    Healthy,
    Degraded,
    Unhealthy,
    SuppressedWanDown,
}

impl HealthStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Healthy => "healthy",
            Self::Degraded => "degraded",
            Self::Unhealthy => "unhealthy",
            Self::SuppressedWanDown => "suppressed_wan_down",
        }
    }

    fn severity_rank(self) -> u8 {
        match self {
            Self::Unknown => 0,
            Self::Healthy => 1,
            Self::SuppressedWanDown => 2,
            Self::Degraded => 3,
            Self::Unhealthy => 4,
        }
    }
}

/// Narrow settings snapshot for Service Health evaluation (avoids cloning full `GlobalSettings`).
#[derive(Debug, Clone, Default)]
pub struct ServiceHealthSettingsSnap {
    pub tun_kill_switch: bool,
    pub emergency_direct_bypass: bool,
    pub selector_auto_failover: bool,
}

impl From<&GlobalSettings> for ServiceHealthSettingsSnap {
    fn from(s: &GlobalSettings) -> Self {
        Self {
            tun_kill_switch: s.tun_kill_switch,
            emergency_direct_bypass: s.emergency_direct_bypass,
            selector_auto_failover: s.selector_auto_failover,
        }
    }
}

/// Narrow section metadata snapshot for Service Health evaluation (zero domain/CIDR/ruleset clones).
#[derive(Debug, Clone, Default)]
pub struct ServiceHealthSectionSnap {
    pub id: String,
    pub label: String,
    pub enabled: bool,
    pub action: String,
    pub connection_type: String,
    pub fail_policy: String,
    pub has_outbound_target: bool,
    pub section_selection_mode: String,
    pub selector_auto_failover: bool,
    pub active_selected_tag: String,
    pub fallback_single_outbound: String,
    pub has_backup_candidates: bool,
}

impl From<&RoutingSection> for ServiceHealthSectionSnap {
    fn from(sec: &RoutingSection) -> Self {
        let has_outbound_target = !sec.outbound_source_refs.is_empty()
            || !sec.outbound_group_ref.trim().is_empty()
            || !sec.outbound_group_refs.is_empty()
            || !sec.balancer_refs.is_empty()
            || !sec.section_refs.is_empty()
            || !sec.active_selected_tag.trim().is_empty();
        let has_backup_candidates = !sec.balancer_refs.is_empty() || !sec.section_refs.is_empty();
        Self {
            id: sec.id.clone(),
            label: sec.label.clone(),
            enabled: sec.enabled,
            action: sec.action.clone(),
            connection_type: sec.connection_type.clone(),
            fail_policy: sec.fail_policy.clone(),
            has_outbound_target,
            section_selection_mode: sec.section_selection_mode.clone(),
            selector_auto_failover: sec.selector_auto_failover,
            active_selected_tag: sec.active_selected_tag.clone(),
            fallback_single_outbound: String::new(),
            has_backup_candidates,
        }
    }
}

/// Narrow store snapshot cached per `store_generation` in `WatchdogState`.
#[derive(Debug, Clone, Default)]
pub struct ServiceHealthStoreSnap {
    pub settings: ServiceHealthSettingsSnap,
    pub sections: Vec<ServiceHealthSectionSnap>,
}

impl ServiceHealthStoreSnap {
    /// Build a minimal snapshot from `RouterStoreData`, resolving single-outbound tags
    /// and backup availability via `PreparedSources` without cloning routing lists.
    pub fn from_store(store: &RouterStoreData) -> Self {
        let prepared = crate::config_gen::PreparedSources::build(store);
        let mut sections = Vec::with_capacity(store.sections.len());
        for sec in &store.sections {
            let mut snap = ServiceHealthSectionSnap::from(sec);
            if snap.enabled
                && !matches!(
                    snap.connection_type.trim().to_ascii_lowercase().as_str(),
                    "direct" | "block" | "hosts" | "dns" | "bypass"
                )
            {
                let mut candidates = Vec::new();
                if let Some(filtered) =
                    crate::config_gen::resolve_section_allowed_member_tags_with_prepared(
                        store, sec, &prepared,
                    )
                {
                    candidates.extend(filtered);
                } else {
                    crate::config_gen::collect_section_direct_candidate_tags(
                        sec,
                        &prepared.raw_source_tag_map,
                        &prepared.raw_group_tag_map,
                        &mut candidates,
                    );
                }
                if candidates.len() == 1
                    && sec.balancer_refs.is_empty()
                    && sec.section_refs.is_empty()
                {
                    snap.fallback_single_outbound = candidates[0].clone();
                    snap.has_backup_candidates = false;
                } else if candidates.len() > 1
                    || !sec.balancer_refs.is_empty()
                    || !sec.section_refs.is_empty()
                {
                    snap.has_backup_candidates = true;
                }
            }
            sections.push(snap);
        }
        Self {
            settings: ServiceHealthSettingsSnap::from(&store.settings),
            sections,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct SectionServiceHealth {
    pub section_id: String,
    pub section_label: String,
    pub selector_tag: String,
    pub selected_leaf: String,
    pub status: String,
    pub cause: String,
    pub detail: String,
    pub dial_ok_delta: u64,
    pub dial_fail_delta: u64,
    pub flight_failures: u64,
    pub ewma_ms: u64,
    pub last_err_class: String,
    pub manual_pinned: bool,
    pub consecutive_unhealthy: u32,
    pub consecutive_healthy: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServiceHealthSummary {
    pub mode: String,
    pub overall_status: String,
    pub root_cause: String,
    pub updated_at: i64,
    pub wan_healthy: bool,
    pub dns_healthy: bool,
    pub firewall_ok: bool,
    pub anomalies_count: usize,
    pub flight_failures_count: usize,
    pub suppressed_warnings: u32,
    pub assist_actions_taken: u64,
    pub last_assist_action: String,
    pub last_assist_ts: i64,
    pub sections: Vec<SectionServiceHealth>,
}

impl Default for ServiceHealthSummary {
    fn default() -> Self {
        Self {
            mode: "off".to_string(),
            overall_status: "unknown".to_string(),
            root_cause: "disabled".to_string(),
            updated_at: 0,
            wan_healthy: true,
            dns_healthy: true,
            firewall_ok: true,
            anomalies_count: 0,
            flight_failures_count: 0,
            suppressed_warnings: 0,
            assist_actions_taken: 0,
            last_assist_action: String::new(),
            last_assist_ts: 0,
            sections: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssistRecommendation {
    /// Core's Priority balancer already manages `sel-*`; only close wedged sockets on `failed_leaf`.
    ResetStalledLeaf {
        section_id: String,
        selector_tag: String,
        failed_leaf: String,
        cause: String,
    },
    /// Selector drifted from auto-failover group without manual pin; reset leaf + restore selector.
    RecoverSectionSelector {
        section_id: String,
        selector_tag: String,
        failed_leaf: String,
        cause: String,
    },
}

pub struct ServiceHealthInput<'a> {
    pub now: i64,
    pub mode: ServiceHealthMode,
    pub settings: &'a ServiceHealthSettingsSnap,
    pub sections: &'a [ServiceHealthSectionSnap],
    pub core_running: bool,
    pub core_pid: Option<u32>,
    pub core_uptime_secs: u64,
    pub wan_healthy: bool,
    pub dns_healthy: bool,
    pub firewall_ok: bool,
    pub health_val: Option<&'a Value>,
    pub anomalies_val: Option<&'a Value>,
    pub flight_val: Option<&'a Value>,
    pub failover_val: Option<&'a Value>,
}

#[derive(Debug, Clone)]
pub struct ServiceHealthEvaluation {
    pub summary: ServiceHealthSummary,
    pub recommendations: Vec<AssistRecommendation>,
}

#[derive(Debug, Clone, Default)]
struct RawOutboundStats {
    dial_ok: u64,
    dial_fail: u64,
    ewma_ms: u64,
    err_class: String,
    err_detail: String,
    wg_up: Option<bool>,
    wg_age_secs: Option<u64>,
    selected: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct FailoverGroupInfo {
    mode: String,
    primary: String,
    current: String,
    on_backup: bool,
    primary_healthy: bool,
    primary_failures: u64,
    members: Vec<String>,
}

#[derive(Debug, Clone, Default)]
struct SectionFsmMemory {
    status: HealthStatus,
    consecutive_unhealthy: u32,
    consecutive_healthy: u32,
    last_assist_ts: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TickSignal {
    ColdStart,
    InsufficientTelemetry,
    Idle,
    Healthy,
    LatencyDegraded,
    Degraded,
    Unhealthy,
    OnBackupDegraded,
}

/// Stateful per-watchdog evaluator implementing causal attribution & hysteresis.
#[derive(Debug, Default)]
pub struct ServiceHealthEngine {
    last_core_pid: Option<u32>,
    last_core_uptime_secs: u64,
    prev_outbound_counters: HashMap<String, (u64, u64)>,
    prev_dns_err_total: Option<u64>,
    section_memory: HashMap<String, SectionFsmMemory>,
    seen_flight_ids: HashSet<u64>,
    seen_flight_order: VecDeque<u64>,
    pub assist_actions_taken: u64,
    pub last_assist_action: String,
    pub last_assist_ts: i64,
}

impl ServiceHealthEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset_runtime_samples(&mut self) {
        self.prev_outbound_counters.clear();
        self.prev_dns_err_total = None;
        self.section_memory.clear();
        self.seen_flight_ids.clear();
        self.seen_flight_order.clear();
    }

    pub fn record_assist_executed(&mut self, now: i64, section_id: &str, action: &str) {
        self.assist_actions_taken = self.assist_actions_taken.saturating_add(1);
        self.last_assist_action = action.to_string();
        self.last_assist_ts = now;
        if let Some(mem) = self.section_memory.get_mut(section_id) {
            mem.last_assist_ts = now;
        }
    }

    #[inline(never)]
    pub fn evaluate_off(
        &mut self,
        now: i64,
        wan_healthy: bool,
        dns_healthy: bool,
        firewall_ok: bool,
        core_pid: Option<u32>,
        core_uptime_secs: u64,
    ) -> ServiceHealthEvaluation {
        self.reset_runtime_samples();
        self.last_core_pid = core_pid;
        self.last_core_uptime_secs = core_uptime_secs;
        ServiceHealthEvaluation {
            summary: ServiceHealthSummary {
                mode: "off".to_string(),
                overall_status: "unknown".to_string(),
                root_cause: "disabled".to_string(),
                updated_at: now,
                wan_healthy,
                dns_healthy,
                firewall_ok,
                ..Default::default()
            },
            recommendations: Vec::new(),
        }
    }

    #[inline(never)]
    pub fn evaluate(&mut self, input: ServiceHealthInput<'_>) -> ServiceHealthEvaluation {
        if input.mode == ServiceHealthMode::Off {
            return self.evaluate_off(
                input.now,
                input.wan_healthy,
                input.dns_healthy,
                input.firewall_ok,
                input.core_pid,
                input.core_uptime_secs,
            );
        }

        let core_restarted = !input.core_running
            || input.core_pid != self.last_core_pid
            || input.core_uptime_secs < self.last_core_uptime_secs;
        if core_restarted {
            self.reset_runtime_samples();
        }
        self.last_core_pid = input.core_pid;
        self.last_core_uptime_secs = input.core_uptime_secs;

        let raw_outbounds = parse_raw_outbounds(input.health_val);
        let selected_map: HashMap<String, String> = raw_outbounds
            .iter()
            .filter_map(|(tag, st)| st.selected.as_ref().map(|sel| (tag.clone(), sel.clone())))
            .collect();
        let failover_map = parse_failover_groups(input.failover_val);

        let (anomalies_count, _) = parse_anomalies(input.anomalies_val);
        let (flight_failures_count, new_flight_by_outbound) =
            self.collect_new_flight_failures(input.flight_val);
        let dns_err_delta = self.collect_dns_err_delta(input.health_val);

        let proxy_sections: Vec<&ServiceHealthSectionSnap> = input
            .sections
            .iter()
            .filter(|sec| is_monitored_section(sec, &selected_map))
            .collect();

        let kill_switch_active = input.settings.tun_kill_switch
            || !input.settings.emergency_direct_bypass
            || proxy_sections.iter().any(|s| is_section_fail_closed(s));

        if !input.core_running {
            let root_cause = if kill_switch_active {
                "core_stopped_kill_switch"
            } else {
                "core_stopped"
            };
            let sections = proxy_sections
                .iter()
                .map(|sec| {
                    let selector_tag = format!("sel-{}", sec.id);
                    SectionServiceHealth {
                        section_id: sec.id.clone(),
                        section_label: section_display_label(sec),
                        selector_tag: selector_tag.clone(),
                        selected_leaf: resolve_section_leaf(sec, &selector_tag, &selected_map),
                        status: HealthStatus::Unknown.as_str().to_string(),
                        cause: root_cause.to_string(),
                        detail: "tachyon-core is not running".to_string(),
                        manual_pinned: is_section_manual_pinned(
                            sec,
                            input.settings,
                            &selector_tag,
                            &selected_map,
                            &raw_outbounds,
                        ),
                        ..Default::default()
                    }
                })
                .collect();
            return ServiceHealthEvaluation {
                summary: ServiceHealthSummary {
                    mode: input.mode.as_str().to_string(),
                    overall_status: HealthStatus::Unhealthy.as_str().to_string(),
                    root_cause: root_cause.to_string(),
                    updated_at: input.now,
                    wan_healthy: input.wan_healthy,
                    dns_healthy: input.dns_healthy,
                    firewall_ok: input.firewall_ok,
                    anomalies_count,
                    flight_failures_count,
                    suppressed_warnings: 0,
                    assist_actions_taken: self.assist_actions_taken,
                    last_assist_action: self.last_assist_action.clone(),
                    last_assist_ts: self.last_assist_ts,
                    sections,
                },
                recommendations: Vec::new(),
            };
        }

        // Update prev_outbound_counters after computing deltas below so each
        // referenced tag advances monotonically at most once per tick.
        let mut next_counters = HashMap::with_capacity(raw_outbounds.len());
        for (tag, st) in &raw_outbounds {
            next_counters.insert(tag.clone(), (st.dial_ok, st.dial_fail));
        }

        let mut suppressed_warnings = 0u32;
        let mut section_results = Vec::with_capacity(proxy_sections.len());
        let mut recommendations = Vec::new();
        let mut worst_rank = 0u8;
        let mut overall_status = HealthStatus::Unknown;
        let mut root_cause = if input.health_val.is_none() {
            "insufficient_telemetry".to_string()
        } else {
            "cold_start".to_string()
        };

        for sec in &proxy_sections {
            let selector_tag = format!("sel-{}", sec.id);
            let leaf = resolve_section_leaf(sec, &selector_tag, &selected_map);
            let manual_pinned = is_section_manual_pinned(
                sec,
                input.settings,
                &selector_tag,
                &selected_map,
                &raw_outbounds,
            );
            let label = section_display_label(sec);

            let leaf_stats = if !leaf.is_empty() {
                raw_outbounds
                    .get(&leaf)
                    .or_else(|| raw_outbounds.get(&selector_tag))
            } else {
                raw_outbounds.get(&selector_tag)
            };

            let (ok_cum, fail_cum, ewma_ms, err_class, err_detail, wg_up, wg_age_secs) =
                if let Some(st) = leaf_stats {
                    (
                        st.dial_ok,
                        st.dial_fail,
                        st.ewma_ms,
                        st.err_class.clone(),
                        st.err_detail.clone(),
                        st.wg_up,
                        st.wg_age_secs,
                    )
                } else {
                    (0, 0, 0, String::new(), String::new(), None, None)
                };

            let stats_key = if !leaf.is_empty() && raw_outbounds.contains_key(&leaf) {
                leaf.as_str()
            } else {
                selector_tag.as_str()
            };
            let (prev_ok, prev_fail, has_prev) = match self.prev_outbound_counters.get(stats_key) {
                Some(&(po, pf)) => (po, pf, true),
                None => (0, 0, false),
            };
            let ok_delta = if has_prev {
                ok_cum.saturating_sub(prev_ok)
            } else {
                ok_cum
            };
            let fail_delta = if has_prev {
                fail_cum.saturating_sub(prev_fail)
            } else {
                fail_cum
            };

            let matched_flight_fails = sum_flight_failures_for_section(
                &new_flight_by_outbound,
                &sec.id,
                &selector_tag,
                &leaf,
            );

            // Root-cause isolation precedence:
            // 1. WAN down -> suppress false proxy blames.
            // 2. Local firewall drift -> blame firewall_drift (don't blame upstream proxy).
            // 3. DNS unhealthy with dns_fail / no working dials -> blame dns_upstream_error.
            if !input.wan_healthy {
                suppressed_warnings = suppressed_warnings.saturating_add(1);
                let mem = self.section_memory.entry(sec.id.clone()).or_default();
                mem.consecutive_unhealthy = 0;
                let st_val = HealthStatus::SuppressedWanDown;
                if st_val.severity_rank() > worst_rank {
                    worst_rank = st_val.severity_rank();
                    overall_status = st_val;
                    root_cause = "wan_down".to_string();
                }
                section_results.push(SectionServiceHealth {
                    section_id: sec.id.clone(),
                    section_label: label,
                    selector_tag,
                    selected_leaf: leaf,
                    status: st_val.as_str().to_string(),
                    cause: "wan_down".to_string(),
                    detail: "WAN offline; per-section failures suppressed".to_string(),
                    dial_ok_delta: ok_delta,
                    dial_fail_delta: fail_delta,
                    flight_failures: matched_flight_fails,
                    ewma_ms,
                    last_err_class: err_class,
                    manual_pinned,
                    consecutive_unhealthy: mem.consecutive_unhealthy,
                    consecutive_healthy: mem.consecutive_healthy,
                });
                continue;
            }

            if !input.firewall_ok {
                let mem = self.section_memory.entry(sec.id.clone()).or_default();
                mem.consecutive_unhealthy = mem.consecutive_unhealthy.saturating_add(1);
                mem.consecutive_healthy = 0;
                mem.status = HealthStatus::Unhealthy;
                if HealthStatus::Unhealthy.severity_rank() > worst_rank {
                    worst_rank = HealthStatus::Unhealthy.severity_rank();
                    overall_status = HealthStatus::Unhealthy;
                    root_cause = "firewall_drift".to_string();
                }
                section_results.push(SectionServiceHealth {
                    section_id: sec.id.clone(),
                    section_label: label,
                    selector_tag,
                    selected_leaf: leaf,
                    status: HealthStatus::Unhealthy.as_str().to_string(),
                    cause: "firewall_drift".to_string(),
                    detail: "Required nftables table is missing".to_string(),
                    dial_ok_delta: ok_delta,
                    dial_fail_delta: fail_delta,
                    flight_failures: matched_flight_fails,
                    ewma_ms,
                    last_err_class: err_class,
                    manual_pinned,
                    consecutive_unhealthy: mem.consecutive_unhealthy,
                    consecutive_healthy: mem.consecutive_healthy,
                });
                continue;
            }

            let dns_root = !input.dns_healthy
                && (err_class == "dns_fail"
                    || dns_err_delta > 0
                    || ok_delta == 0
                    || (fail_delta > 0 && ok_cum == 0));
            if dns_root {
                let mem = self.section_memory.entry(sec.id.clone()).or_default();
                mem.consecutive_unhealthy = 0;
                mem.consecutive_healthy = 0;
                mem.status = HealthStatus::Degraded;
                if HealthStatus::Degraded.severity_rank() > worst_rank {
                    worst_rank = HealthStatus::Degraded.severity_rank();
                    overall_status = HealthStatus::Degraded;
                    root_cause = "dns_upstream_error".to_string();
                }
                section_results.push(SectionServiceHealth {
                    section_id: sec.id.clone(),
                    section_label: label,
                    selector_tag,
                    selected_leaf: leaf,
                    status: HealthStatus::Degraded.as_str().to_string(),
                    cause: "dns_upstream_error".to_string(),
                    detail: "Local/core DNS resolution failed; node failover suppressed"
                        .to_string(),
                    dial_ok_delta: ok_delta,
                    dial_fail_delta: fail_delta,
                    flight_failures: matched_flight_fails,
                    ewma_ms,
                    last_err_class: err_class,
                    manual_pinned,
                    consecutive_unhealthy: mem.consecutive_unhealthy,
                    consecutive_healthy: mem.consecutive_healthy,
                });
                continue;
            }

            let direct_child_tag = selected_map.get(&selector_tag).map(String::as_str);
            let bal_tag = direct_child_tag
                .filter(|t| failover_map.contains_key(*t))
                .map(str::to_string)
                .or_else(|| {
                    let auto_tag = format!("bal-{}-auto-failover", sec.id);
                    failover_map.contains_key(&auto_tag).then_some(auto_tag)
                });
            let failover_info = bal_tag.as_deref().and_then(|t| failover_map.get(t));

            let wg_unhealthy = wg_up == Some(false) || wg_age_secs.is_some_and(|age| age > 180);
            let blocked_by_outbound = err_detail
                .trim()
                .eq_ignore_ascii_case("blocked by outbound");

            let (signal, mut cause, mut detail) = if input.health_val.is_none()
                || leaf_stats.is_none()
            {
                (
                    TickSignal::InsufficientTelemetry,
                    "insufficient_telemetry".to_string(),
                    if input.health_val.is_none() {
                        "Core /tachyon/health telemetry unavailable".to_string()
                    } else {
                        format!("No outbound telemetry found for '{selector_tag}'")
                    },
                )
            } else if blocked_by_outbound {
                (
                    TickSignal::Healthy,
                    "ok".to_string(),
                    "No outbound dial error on policy rule".to_string(),
                )
            } else if wg_up == Some(false)
                || (fail_delta >= 2 && ok_delta == 0)
                || (fail_delta >= 3 && fail_delta > ok_delta)
                || matched_flight_fails >= 3
            {
                let c = if wg_up == Some(false) {
                    "wireguard_stale_handshake"
                } else if matched_flight_fails >= 3 && fail_delta == 0 {
                    "flight_failures"
                } else {
                    "active_leaf_unreachable"
                };
                let d = if !err_class.is_empty() {
                    format!(
                        "Active leaf '{leaf}' failed ({err_class}: +{fail_delta} dial, +{matched_flight_fails} flight)"
                    )
                } else {
                    format!(
                        "Active leaf '{leaf}' failed (+{fail_delta} dial, +{matched_flight_fails} flight)"
                    )
                };
                (TickSignal::Unhealthy, c.to_string(), d)
            } else if wg_unhealthy || fail_delta >= 1 || matched_flight_fails >= 1 {
                let c = if wg_unhealthy {
                    "wireguard_stale_handshake"
                } else if matched_flight_fails >= 1 && fail_delta == 0 {
                    "flight_failures"
                } else {
                    "active_leaf_unreachable"
                };
                let d = format!(
                    "Partial degradation on '{leaf}' (ewma={ewma_ms}ms, +{fail_delta} dial fail, +{matched_flight_fails} flight fail)"
                );
                (TickSignal::Degraded, c.to_string(), d)
            } else if failover_info.is_some_and(|fo| {
                (fo.mode.is_empty() || fo.mode == "priority")
                    && fo.on_backup
                    && !fo.primary_healthy
                    && fo.current == leaf
            }) {
                let pri = failover_info.map(|f| f.primary.as_str()).unwrap_or("");
                (
                    TickSignal::OnBackupDegraded,
                    "active_failover_on_backup".to_string(),
                    format!("Primary '{pri}' failed active probe; serving via backup '{leaf}'"),
                )
            } else if failover_info
                .is_some_and(|fo| !fo.on_backup && !fo.primary_healthy && fo.primary_failures >= 2)
            {
                (
                    TickSignal::Unhealthy,
                    "active_probe_failed".to_string(),
                    format!("Active failover group probe failed on '{leaf}'"),
                )
            } else if ewma_ms > 2500 {
                // Section 7 safety: latency-only degradation is reported diagnostically
                // and MUST NEVER escalate to Unhealthy or trigger Priority auto-switching.
                (
                    TickSignal::LatencyDegraded,
                    "high_latency".to_string(),
                    format!("High latency on '{leaf}' (ewma={ewma_ms}ms; no dial failures)"),
                )
            } else if ok_cum == 0 && fail_cum == 0 && matched_flight_fails == 0 && wg_up.is_none() {
                (
                    TickSignal::ColdStart,
                    "cold_start".to_string(),
                    "Awaiting first connection or handshake samples".to_string(),
                )
            } else if ok_delta >= 1 || (wg_up == Some(true) && !wg_unhealthy) {
                (
                    TickSignal::Healthy,
                    "ok".to_string(),
                    format!("Active leaf '{leaf}' healthy (ewma={ewma_ms}ms)"),
                )
            } else {
                (
                    TickSignal::Idle,
                    "idle".to_string(),
                    format!("No new traffic on '{leaf}' since last tick"),
                )
            };

            let hard_failure = matches!(signal, TickSignal::Unhealthy | TickSignal::Degraded);
            let mem = self.section_memory.entry(sec.id.clone()).or_default();
            match signal {
                TickSignal::ColdStart | TickSignal::InsufficientTelemetry => {
                    mem.status = HealthStatus::Unknown;
                    mem.consecutive_healthy = 0;
                    mem.consecutive_unhealthy = 0;
                }
                TickSignal::Healthy => {
                    mem.consecutive_healthy = mem.consecutive_healthy.saturating_add(1);
                    mem.consecutive_unhealthy = 0;
                    mem.status = match mem.status {
                        HealthStatus::Unknown => HealthStatus::Healthy,
                        HealthStatus::Degraded | HealthStatus::Unhealthy => {
                            if mem.consecutive_healthy >= 2 {
                                HealthStatus::Healthy
                            } else {
                                cause = "recovering".to_string();
                                detail = format!("Recovering leaf '{leaf}' (1/2 healthy ticks)");
                                HealthStatus::Degraded
                            }
                        }
                        HealthStatus::Healthy | HealthStatus::SuppressedWanDown => {
                            HealthStatus::Healthy
                        }
                    };
                }
                TickSignal::LatencyDegraded | TickSignal::OnBackupDegraded => {
                    mem.consecutive_healthy = 0;
                    mem.consecutive_unhealthy = 0;
                    mem.status = HealthStatus::Degraded;
                }
                TickSignal::Degraded => {
                    mem.consecutive_healthy = 0;
                    mem.consecutive_unhealthy = mem.consecutive_unhealthy.saturating_add(1);
                    mem.status = if mem.consecutive_unhealthy >= 3 {
                        HealthStatus::Unhealthy
                    } else {
                        HealthStatus::Degraded
                    };
                }
                TickSignal::Unhealthy => {
                    mem.consecutive_healthy = 0;
                    mem.consecutive_unhealthy = mem.consecutive_unhealthy.saturating_add(1);
                    // Anti-flap hysteresis: require >= 2 unhealthy ticks before Unhealthy.
                    mem.status = if mem.consecutive_unhealthy >= 2 {
                        HealthStatus::Unhealthy
                    } else {
                        HealthStatus::Degraded
                    };
                }
                TickSignal::Idle => {
                    if mem.status == HealthStatus::Unknown && ok_cum > 0 && fail_cum == 0 {
                        mem.status = HealthStatus::Healthy;
                        cause = "ok".to_string();
                    } else if mem.status == HealthStatus::Degraded
                        || mem.status == HealthStatus::Unhealthy
                    {
                        cause = "unrecovered_idle".to_string();
                        detail = format!("Leaf '{leaf}' awaiting healthy activity after fault");
                    }
                }
            }

            if mem.status.severity_rank() > worst_rank {
                worst_rank = mem.status.severity_rank();
                overall_status = mem.status;
                if mem.status != HealthStatus::Healthy {
                    root_cause = cause.clone();
                } else {
                    root_cause = "ok".to_string();
                }
            }

            let has_viable_backup =
                section_has_viable_backup(sec, failover_info, &leaf, &raw_outbounds);
            let sel_uses_core_balancer = direct_child_tag.is_some_and(|t| {
                t.starts_with("bal-") || t.starts_with("pri-") || t.starts_with("urltest-")
            });

            if input.mode == ServiceHealthMode::Assist
                && mem.status == HealthStatus::Unhealthy
                && hard_failure
                && !manual_pinned
                && has_viable_backup
                && input.settings.selector_auto_failover
                && sec.selector_auto_failover
                && !leaf.is_empty()
                && input.now.saturating_sub(mem.last_assist_ts) >= ASSIST_COOLDOWN_SECS
            {
                if sel_uses_core_balancer {
                    // Core's Priority balancer already manages switching; only reset stalled
                    // sockets on the failed leaf so we never create a second routing controller.
                    recommendations.push(AssistRecommendation::ResetStalledLeaf {
                        section_id: sec.id.clone(),
                        selector_tag: selector_tag.clone(),
                        failed_leaf: leaf.clone(),
                        cause: cause.clone(),
                    });
                } else {
                    recommendations.push(AssistRecommendation::RecoverSectionSelector {
                        section_id: sec.id.clone(),
                        selector_tag: selector_tag.clone(),
                        failed_leaf: leaf.clone(),
                        cause: cause.clone(),
                    });
                }
            }

            section_results.push(SectionServiceHealth {
                section_id: sec.id.clone(),
                section_label: label,
                selector_tag,
                selected_leaf: leaf,
                status: mem.status.as_str().to_string(),
                cause,
                detail,
                dial_ok_delta: ok_delta,
                dial_fail_delta: fail_delta,
                flight_failures: matched_flight_fails,
                ewma_ms,
                last_err_class: err_class,
                manual_pinned,
                consecutive_unhealthy: mem.consecutive_unhealthy,
                consecutive_healthy: mem.consecutive_healthy,
            });
        }

        // Preserve DNS/firewall failure visibility globally even if no proxy section exists yet.
        if input.wan_healthy
            && !input.dns_healthy
            && overall_status.severity_rank() < HealthStatus::Degraded.severity_rank()
        {
            overall_status = HealthStatus::Degraded;
            root_cause = "dns_upstream_error".to_string();
        } else if input.wan_healthy && !input.firewall_ok {
            overall_status = HealthStatus::Unhealthy;
            root_cause = "firewall_drift".to_string();
        }

        self.prev_outbound_counters = next_counters;
        let active_ids: HashSet<&str> = proxy_sections.iter().map(|s| s.id.as_str()).collect();
        self.section_memory
            .retain(|id, _| active_ids.contains(id.as_str()));

        ServiceHealthEvaluation {
            summary: ServiceHealthSummary {
                mode: input.mode.as_str().to_string(),
                overall_status: overall_status.as_str().to_string(),
                root_cause,
                updated_at: input.now,
                wan_healthy: input.wan_healthy,
                dns_healthy: input.dns_healthy,
                firewall_ok: input.firewall_ok,
                anomalies_count,
                flight_failures_count,
                suppressed_warnings,
                assist_actions_taken: self.assist_actions_taken,
                last_assist_action: self.last_assist_action.clone(),
                last_assist_ts: self.last_assist_ts,
                sections: section_results,
            },
            recommendations,
        }
    }

    fn collect_dns_err_delta(&mut self, health_val: Option<&Value>) -> u64 {
        let Some(hv) = health_val else {
            return 0;
        };
        let total: u64 = hv
            .pointer("/dns/servers")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .map(|s| s.get("errors_total").and_then(Value::as_u64).unwrap_or(0))
                    .sum()
            })
            .unwrap_or(0);
        let delta = self
            .prev_dns_err_total
            .map_or(0, |prev| total.saturating_sub(prev));
        self.prev_dns_err_total = Some(total);
        delta
    }

    fn collect_new_flight_failures(
        &mut self,
        flight_val: Option<&Value>,
    ) -> (usize, HashMap<String, u64>) {
        let mut by_outbound: HashMap<String, u64> = HashMap::new();
        let Some(fv) = flight_val else {
            return (0, by_outbound);
        };
        let entries = fv
            .get("entries")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let reported_count = fv.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
        let count = reported_count.max(entries.len());

        for entry in entries {
            let status = entry
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("error");
            if status.eq_ignore_ascii_case("ok") {
                continue;
            }
            let id = entry.get("id").and_then(Value::as_u64).unwrap_or(0);
            if id > 0 {
                if self.seen_flight_ids.contains(&id) {
                    continue;
                }
                self.seen_flight_ids.insert(id);
                self.seen_flight_order.push_back(id);
                while self.seen_flight_order.len() > MAX_SEEN_FLIGHT_IDS {
                    if let Some(old) = self.seen_flight_order.pop_front() {
                        self.seen_flight_ids.remove(&old);
                    }
                }
            }
            let tag = entry
                .get("outbound")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if !tag.is_empty() {
                *by_outbound.entry(tag.to_string()).or_insert(0) += 1;
            }
        }
        (count, by_outbound)
    }
}

fn parse_raw_outbounds(health_val: Option<&Value>) -> HashMap<String, RawOutboundStats> {
    let mut map = HashMap::new();
    let Some(arr) = health_val
        .and_then(|v| v.get("outbounds"))
        .and_then(Value::as_array)
    else {
        return map;
    };
    for o in arr {
        let tag = o
            .get("tag")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if tag.is_empty() {
            continue;
        }
        map.insert(
            tag,
            RawOutboundStats {
                dial_ok: o.get("dial_ok").and_then(Value::as_u64).unwrap_or(0),
                dial_fail: o.get("dial_fail").and_then(Value::as_u64).unwrap_or(0),
                ewma_ms: o
                    .get("ewma_handshake_ms")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
                err_class: o
                    .get("last_err_class")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                err_detail: o
                    .get("last_err_detail")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                wg_up: o.get("wg_up").and_then(Value::as_bool),
                wg_age_secs: o.get("wg_last_handshake_age_secs").and_then(Value::as_u64),
                selected: o
                    .get("selected")
                    .and_then(Value::as_str)
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty()),
            },
        );
    }
    map
}

fn parse_failover_groups(failover_val: Option<&Value>) -> HashMap<String, FailoverGroupInfo> {
    let mut map = HashMap::new();
    let Some(groups) = failover_val
        .and_then(|v| v.get("groups"))
        .and_then(Value::as_array)
    else {
        return map;
    };
    for g in groups {
        let tag = g
            .get("tag")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if tag.is_empty() {
            continue;
        }
        let members = g
            .get("members")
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
        map.insert(
            tag,
            FailoverGroupInfo {
                mode: g
                    .get("mode")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase(),
                primary: g
                    .get("primary")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string(),
                current: g
                    .get("current")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string(),
                on_backup: g.get("on_backup").and_then(Value::as_bool).unwrap_or(false),
                primary_healthy: g
                    .get("primary_healthy")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                primary_failures: g
                    .get("primary_failures")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
                members,
            },
        );
    }
    map
}

fn parse_anomalies(anomalies_val: Option<&Value>) -> (usize, usize) {
    let Some(av) = anomalies_val else {
        return (0, 0);
    };
    let hosts_len = av
        .get("hosts")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0);
    let count = av
        .get("count")
        .and_then(Value::as_u64)
        .map(|v| v as usize)
        .unwrap_or(hosts_len);
    (count.max(hosts_len), hosts_len)
}

fn is_section_fail_closed(sec: &ServiceHealthSectionSnap) -> bool {
    if !sec.enabled {
        return false;
    }
    let act = sec.action.trim().to_ascii_lowercase();
    if matches!(act.as_str(), "bypass" | "block" | "dns" | "hosts") {
        return false;
    }
    sec.fail_policy.trim().eq_ignore_ascii_case("block")
}

fn is_monitored_section(
    sec: &ServiceHealthSectionSnap,
    selected_map: &HashMap<String, String>,
) -> bool {
    if !sec.enabled {
        return false;
    }
    let conn = sec.connection_type.trim().to_ascii_lowercase();
    if matches!(
        conn.as_str(),
        "direct" | "block" | "hosts" | "dns" | "bypass"
    ) {
        return false;
    }
    let act = sec.action.trim().to_ascii_lowercase();
    if matches!(
        act.as_str(),
        "direct" | "block" | "hosts" | "dns" | "bypass"
    ) {
        return false;
    }
    sec.has_outbound_target
        || !sec.fallback_single_outbound.trim().is_empty()
        || selected_map.contains_key(&format!("sel-{}", sec.id))
}

fn section_display_label(sec: &ServiceHealthSectionSnap) -> String {
    let lbl = sec.label.trim();
    if lbl.is_empty() {
        sec.id.clone()
    } else {
        lbl.to_string()
    }
}

fn resolve_section_leaf(
    sec: &ServiceHealthSectionSnap,
    selector_tag: &str,
    selected_map: &HashMap<String, String>,
) -> String {
    let start = selected_map
        .get(selector_tag)
        .map(String::as_str)
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            let act = sec.active_selected_tag.trim();
            (!act.is_empty()).then_some(act)
        })
        .unwrap_or_else(|| sec.fallback_single_outbound.trim());

    if start.is_empty() {
        return String::new();
    }

    let mut cur = start.to_string();
    for _ in 0..8 {
        match selected_map.get(&cur) {
            Some(next) if next != &cur && !next.trim().is_empty() => {
                cur = next.clone();
            }
            _ => break,
        }
    }
    cur
}

fn is_group_tag(tag: &str) -> bool {
    tag.starts_with("bal-") || tag.starts_with("pri-") || tag.starts_with("urltest-")
}

fn is_section_manual_pinned(
    sec: &ServiceHealthSectionSnap,
    settings: &ServiceHealthSettingsSnap,
    selector_tag: &str,
    selected_map: &HashMap<String, String>,
    raw_outbounds: &HashMap<String, RawOutboundStats>,
) -> bool {
    if !settings.selector_auto_failover || !sec.selector_auto_failover {
        return true;
    }
    let sel_mode = sec.section_selection_mode.trim().to_ascii_lowercase();
    let active = sec.active_selected_tag.trim();
    let auto_bal = format!("bal-{}-auto-failover", sec.id);
    let has_balancer_member = raw_outbounds
        .keys()
        .any(|k| k == &auto_bal || k.starts_with(&format!("bal-{}-", sec.id)));
    if has_balancer_member || sel_mode == "priority_failover" {
        if !active.is_empty() && !is_group_tag(active) {
            return true;
        }
        // Detect runtime Clash API / Temp Override manual pins on `sel-*` when a balancer group exists.
        if has_balancer_member
            && let Some(live_sel) = selected_map.get(selector_tag)
            && !live_sel.trim().is_empty()
            && !is_group_tag(live_sel.trim())
        {
            return true;
        }
        return false;
    }
    // Without balancers, `selector_auto_failover` on both global settings and section
    // allows Assist mode to recover a manual selector from a failed leaf.
    false
}

fn section_has_viable_backup(
    sec: &ServiceHealthSectionSnap,
    failover_info: Option<&FailoverGroupInfo>,
    failed_leaf: &str,
    raw_outbounds: &HashMap<String, RawOutboundStats>,
) -> bool {
    if !sec.has_backup_candidates {
        return false;
    }
    if let Some(fo) = failover_info {
        if fo.members.len() <= 1 {
            return false;
        }
        // Only treat backup as viable if at least one alternative member is not already
        // failing with dial_ok == 0 and dial_fail >= 2, and is not `direct` when fail-closed.
        let fail_closed = is_section_fail_closed(sec);
        let alt_viable = fo.members.iter().any(|m| {
            if m == failed_leaf {
                return false;
            }
            if fail_closed && m.eq_ignore_ascii_case("direct") {
                return false;
            }
            match raw_outbounds.get(m) {
                Some(st) => !(st.dial_fail >= 2 && st.dial_ok == 0),
                None => true,
            }
        });
        return alt_viable;
    }
    true
}

fn sum_flight_failures_for_section(
    new_by_outbound: &HashMap<String, u64>,
    section_id: &str,
    selector_tag: &str,
    selected_leaf: &str,
) -> u64 {
    let mut total = 0u64;
    if let Some(&v) = new_by_outbound.get(selector_tag) {
        total = total.saturating_add(v);
    }
    if section_id != selector_tag
        && let Some(&v) = new_by_outbound.get(section_id)
    {
        total = total.saturating_add(v);
    }
    if !selected_leaf.is_empty()
        && selected_leaf != selector_tag
        && selected_leaf != section_id
        && let Some(&v) = new_by_outbound.get(selected_leaf)
    {
        total = total.saturating_add(v);
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_section(id: &str, mode: &str, active: &str) -> ServiceHealthSectionSnap {
        ServiceHealthSectionSnap {
            id: id.to_string(),
            label: format!("Section {id}"),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            fail_policy: String::new(),
            has_outbound_target: true,
            section_selection_mode: mode.to_string(),
            selector_auto_failover: true,
            active_selected_tag: active.to_string(),
            fallback_single_outbound: String::new(),
            has_backup_candidates: true,
        }
    }

    fn default_settings() -> ServiceHealthSettingsSnap {
        ServiceHealthSettingsSnap {
            tun_kill_switch: true,
            emergency_direct_bypass: true,
            selector_auto_failover: true,
        }
    }

    #[test]
    fn test_cold_start_and_insufficient_telemetry_stay_unknown() {
        let mut engine = ServiceHealthEngine::new();
        let settings = default_settings();
        let secs = vec![sample_section("main", "priority_failover", "")];
        let health = json!({
            "outbounds": [
                {"tag": "sel-main", "type": "Selector", "selected": "node-a", "dial_ok": 0, "dial_fail": 0},
                {"tag": "node-a", "type": "VLESS", "dial_ok": 0, "dial_fail": 0}
            ]
        });

        let ev = engine.evaluate(ServiceHealthInput {
            now: 1000,
            mode: ServiceHealthMode::Diagnostic,
            settings: &settings,
            sections: &secs,
            core_running: true,
            core_pid: Some(42),
            core_uptime_secs: 5,
            wan_healthy: true,
            dns_healthy: true,
            firewall_ok: true,
            health_val: Some(&health),
            anomalies_val: None,
            flight_val: None,
            failover_val: None,
        });

        assert_eq!(ev.summary.overall_status, "unknown");
        assert_eq!(ev.summary.sections.len(), 1);
        assert_eq!(ev.summary.sections[0].status, "unknown");
        assert_eq!(ev.summary.sections[0].cause, "cold_start");
        assert_eq!(ev.summary.sections[0].selected_leaf, "node-a");

        // When /tachyon/health is unavailable while core is running, return Unknown / insufficient_telemetry.
        let ev_missing = engine.evaluate(ServiceHealthInput {
            now: 1015,
            mode: ServiceHealthMode::Assist,
            settings: &settings,
            sections: &secs,
            core_running: true,
            core_pid: Some(42),
            core_uptime_secs: 20,
            wan_healthy: true,
            dns_healthy: true,
            firewall_ok: true,
            health_val: None,
            anomalies_val: None,
            flight_val: None,
            failover_val: None,
        });
        assert_eq!(ev_missing.summary.overall_status, "unknown");
        assert_eq!(ev_missing.summary.sections[0].status, "unknown");
        assert_eq!(
            ev_missing.summary.sections[0].cause,
            "insufficient_telemetry"
        );
        assert!(ev_missing.recommendations.is_empty());
    }

    #[test]
    fn test_sel_to_leaf_attribution_flight_matching_and_single_controller() {
        let mut engine = ServiceHealthEngine::new();
        let settings = default_settings();
        let secs = vec![sample_section("main", "priority_failover", "")];
        let health = json!({
            "outbounds": [
                {"tag": "sel-main", "type": "Selector", "selected": "bal-main", "dial_ok": 0, "dial_fail": 0},
                {"tag": "bal-main", "type": "URLTest", "selected": "node-bad", "dial_ok": 0, "dial_fail": 0},
                {"tag": "node-bad", "type": "VLESS", "dial_ok": 0, "dial_fail": 4, "last_err_class": "tls_handshake_fail"},
                {"tag": "node-ok", "type": "VLESS", "dial_ok": 5, "dial_fail": 0}
            ]
        });
        let failover = json!({
            "groups": [{
                "tag": "bal-main",
                "mode": "priority",
                "primary": "node-bad",
                "current": "node-bad",
                "on_backup": false,
                "primary_healthy": false,
                "members": ["node-bad", "node-ok"]
            }]
        });
        let flight = json!({
            "count": 2,
            "entries": [
                {"id": 101, "outbound": "sel-main", "status": "error"},
                {"id": 102, "outbound": "node-bad", "status": "error"}
            ]
        });

        let ev1 = engine.evaluate(ServiceHealthInput {
            now: 1010,
            mode: ServiceHealthMode::Diagnostic,
            settings: &settings,
            sections: &secs,
            core_running: true,
            core_pid: Some(42),
            core_uptime_secs: 20,
            wan_healthy: true,
            dns_healthy: true,
            firewall_ok: true,
            health_val: Some(&health),
            anomalies_val: None,
            flight_val: Some(&flight),
            failover_val: Some(&failover),
        });
        assert_eq!(ev1.summary.sections[0].selected_leaf, "node-bad");
        assert_eq!(ev1.summary.sections[0].status, "degraded");
        assert_eq!(ev1.summary.sections[0].flight_failures, 2);

        let health2 = json!({
            "outbounds": [
                {"tag": "sel-main", "type": "Selector", "selected": "bal-main", "dial_ok": 0, "dial_fail": 0},
                {"tag": "bal-main", "type": "URLTest", "selected": "node-bad", "dial_ok": 0, "dial_fail": 0},
                {"tag": "node-bad", "type": "VLESS", "dial_ok": 0, "dial_fail": 7, "last_err_class": "tls_handshake_fail"},
                {"tag": "node-ok", "type": "VLESS", "dial_ok": 5, "dial_fail": 0}
            ]
        });
        let ev2 = engine.evaluate(ServiceHealthInput {
            now: 1020,
            mode: ServiceHealthMode::Assist,
            settings: &settings,
            sections: &secs,
            core_running: true,
            core_pid: Some(42),
            core_uptime_secs: 30,
            wan_healthy: true,
            dns_healthy: true,
            firewall_ok: true,
            health_val: Some(&health2),
            anomalies_val: None,
            flight_val: Some(&flight),
            failover_val: Some(&failover),
        });
        assert_eq!(ev2.summary.sections[0].status, "unhealthy");
        assert_eq!(ev2.summary.sections[0].flight_failures, 0);
        // Since sel-main uses bal-main (Core Priority balancer), Assist only resets stalled sockets
        // on node-bad without emitting a conflicting selector override!
        assert_eq!(
            ev2.recommendations,
            vec![AssistRecommendation::ResetStalledLeaf {
                section_id: "main".to_string(),
                selector_tag: "sel-main".to_string(),
                failed_leaf: "node-bad".to_string(),
                cause: "active_leaf_unreachable".to_string(),
            }]
        );
    }

    #[test]
    fn test_high_latency_never_triggers_unhealthy_or_priority_auto_switch() {
        let mut engine = ServiceHealthEngine::new();
        let settings = default_settings();
        let secs = vec![sample_section("main", "priority_failover", "")];
        let slow_health = json!({
            "outbounds": [
                {"tag": "sel-main", "type": "Selector", "selected": "bal-main"},
                {"tag": "bal-main", "type": "URLTest", "selected": "node-slow"},
                {"tag": "node-slow", "type": "VLESS", "dial_ok": 10, "dial_fail": 0, "ewma_handshake_ms": 4200}
            ]
        });
        for ts in [1000, 1015, 1030, 1045] {
            let ev = engine.evaluate(ServiceHealthInput {
                now: ts,
                mode: ServiceHealthMode::Assist,
                settings: &settings,
                sections: &secs,
                core_running: true,
                core_pid: Some(42),
                core_uptime_secs: ts as u64,
                wan_healthy: true,
                dns_healthy: true,
                firewall_ok: true,
                health_val: Some(&slow_health),
                anomalies_val: None,
                flight_val: None,
                failover_val: None,
            });
            assert_eq!(ev.summary.sections[0].status, "degraded");
            assert_eq!(ev.summary.sections[0].cause, "high_latency");
            assert!(
                ev.recommendations.is_empty(),
                "latency alone must never trigger Assist failover in Priority-only mode"
            );
        }
    }

    #[test]
    fn test_wan_down_and_dns_down_suppression_no_false_node_swap() {
        let mut engine = ServiceHealthEngine::new();
        let settings = default_settings();
        let secs = vec![sample_section("main", "priority_failover", "")];
        let health = json!({
            "outbounds": [
                {"tag": "sel-main", "type": "Selector", "selected": "node-a"},
                {"tag": "node-a", "type": "VLESS", "dial_ok": 0, "dial_fail": 10, "last_err_class": "connect_timeout"}
            ]
        });

        let ev_wan = engine.evaluate(ServiceHealthInput {
            now: 2000,
            mode: ServiceHealthMode::Assist,
            settings: &settings,
            sections: &secs,
            core_running: true,
            core_pid: Some(11),
            core_uptime_secs: 60,
            wan_healthy: false,
            dns_healthy: false,
            firewall_ok: true,
            health_val: Some(&health),
            anomalies_val: None,
            flight_val: None,
            failover_val: None,
        });
        assert_eq!(ev_wan.summary.overall_status, "suppressed_wan_down");
        assert_eq!(ev_wan.summary.root_cause, "wan_down");
        assert_eq!(ev_wan.summary.suppressed_warnings, 1);
        assert!(ev_wan.recommendations.is_empty());

        let health_dns = json!({
            "outbounds": [
                {"tag": "sel-main", "type": "Selector", "selected": "node-a"},
                {"tag": "node-a", "type": "VLESS", "dial_ok": 0, "dial_fail": 5, "last_err_class": "dns_fail"}
            ]
        });
        let ev_dns = engine.evaluate(ServiceHealthInput {
            now: 2010,
            mode: ServiceHealthMode::Assist,
            settings: &settings,
            sections: &secs,
            core_running: true,
            core_pid: Some(11),
            core_uptime_secs: 70,
            wan_healthy: true,
            dns_healthy: false,
            firewall_ok: true,
            health_val: Some(&health_dns),
            anomalies_val: None,
            flight_val: None,
            failover_val: None,
        });
        assert_eq!(ev_dns.summary.root_cause, "dns_upstream_error");
        assert_eq!(ev_dns.summary.sections[0].cause, "dns_upstream_error");
        assert!(ev_dns.recommendations.is_empty());
    }

    #[test]
    fn test_manual_pinned_no_backup_and_all_endpoints_down_suppress_assist() {
        let mut engine = ServiceHealthEngine::new();
        let settings = default_settings();

        // Single server (no backup) + runtime manual pin + full endpoint outage.
        let mut single_sec = sample_section("single", "priority_failover", "");
        single_sec.fallback_single_outbound = "only-node".to_string();
        single_sec.has_backup_candidates = false;

        let mut pinned_sec = sample_section("pinned", "manual", "node-pin");
        pinned_sec.selector_auto_failover = false;

        let mut all_bad_sec = sample_section("multi", "priority_failover", "");
        all_bad_sec.id = "multi".to_string();

        let secs = vec![pinned_sec, single_sec, all_bad_sec];

        let health1 = json!({
            "outbounds": [
                {"tag": "sel-pinned", "type": "Selector", "selected": "node-pin"},
                {"tag": "node-pin", "dial_ok": 0, "dial_fail": 3},
                {"tag": "only-node", "dial_ok": 0, "dial_fail": 3},
                {"tag": "sel-multi", "type": "Selector", "selected": "bal-multi"},
                {"tag": "bal-multi", "type": "URLTest", "selected": "m1"},
                {"tag": "m1", "dial_ok": 0, "dial_fail": 3},
                {"tag": "m2", "dial_ok": 0, "dial_fail": 3}
            ]
        });
        let health2 = json!({
            "outbounds": [
                {"tag": "sel-pinned", "type": "Selector", "selected": "node-pin"},
                {"tag": "node-pin", "dial_ok": 0, "dial_fail": 6},
                {"tag": "only-node", "dial_ok": 0, "dial_fail": 6},
                {"tag": "sel-multi", "type": "Selector", "selected": "bal-multi"},
                {"tag": "bal-multi", "type": "URLTest", "selected": "m1"},
                {"tag": "m1", "dial_ok": 0, "dial_fail": 6},
                {"tag": "m2", "dial_ok": 0, "dial_fail": 6}
            ]
        });
        let failover = json!({
            "groups": [{
                "tag": "bal-multi",
                "mode": "priority",
                "primary": "m1",
                "current": "m1",
                "on_backup": false,
                "primary_healthy": false,
                "members": ["m1", "m2"]
            }]
        });

        for (ts, h) in [(3000, &health1), (3015, &health2)] {
            let ev = engine.evaluate(ServiceHealthInput {
                now: ts,
                mode: ServiceHealthMode::Assist,
                settings: &settings,
                sections: &secs,
                core_running: true,
                core_pid: Some(99),
                core_uptime_secs: ts as u64,
                wan_healthy: true,
                dns_healthy: true,
                firewall_ok: true,
                health_val: Some(h),
                anomalies_val: None,
                flight_val: None,
                failover_val: Some(&failover),
            });
            assert!(ev.summary.sections[0].manual_pinned);
            assert_eq!(ev.summary.sections[1].selected_leaf, "only-node");
            assert!(
                ev.recommendations.is_empty(),
                "manual-pinned, single-node (no backup), and all-down groups must emit zero switch recommendations"
            );
        }
    }

    #[test]
    fn test_manual_selector_auto_failover_without_balancer_recovers_on_outage() {
        let mut engine = ServiceHealthEngine::new();
        let settings = default_settings();
        let mut sec = sample_section("manual_fo", "manual", "node-fi");
        sec.selector_auto_failover = true;
        sec.has_backup_candidates = true;
        let secs = vec![sec];

        let health1 = json!({
            "outbounds": [
                {"tag": "sel-manual_fo", "type": "Selector", "selected": "node-fi"},
                {"tag": "node-fi", "dial_ok": 0, "dial_fail": 3},
                {"tag": "node-de", "dial_ok": 5, "dial_fail": 0}
            ]
        });
        let health2 = json!({
            "outbounds": [
                {"tag": "sel-manual_fo", "type": "Selector", "selected": "node-fi"},
                {"tag": "node-fi", "dial_ok": 0, "dial_fail": 6},
                {"tag": "node-de", "dial_ok": 8, "dial_fail": 0}
            ]
        });

        let ev1 = engine.evaluate(ServiceHealthInput {
            now: 4000,
            mode: ServiceHealthMode::Assist,
            settings: &settings,
            sections: &secs,
            core_running: true,
            core_pid: Some(99),
            core_uptime_secs: 4000,
            wan_healthy: true,
            dns_healthy: true,
            firewall_ok: true,
            health_val: Some(&health1),
            anomalies_val: None,
            flight_val: None,
            failover_val: None,
        });
        assert!(!ev1.summary.sections[0].manual_pinned);

        let ev2 = engine.evaluate(ServiceHealthInput {
            now: 4015,
            mode: ServiceHealthMode::Assist,
            settings: &settings,
            sections: &secs,
            core_running: true,
            core_pid: Some(99),
            core_uptime_secs: 4015,
            wan_healthy: true,
            dns_healthy: true,
            firewall_ok: true,
            health_val: Some(&health2),
            anomalies_val: None,
            flight_val: None,
            failover_val: None,
        });
        assert!(!ev2.summary.sections[0].manual_pinned);
        assert!(ev2.recommendations.iter().any(|r| matches!(
            r,
            AssistRecommendation::RecoverSectionSelector {
                section_id,
                selector_tag,
                failed_leaf,
                ..
            } if section_id == "manual_fo" && selector_tag == "sel-manual_fo" && failed_leaf == "node-fi"
        )));
    }

    #[test]
    fn test_hysteresis_recovery_requires_two_healthy_ticks() {
        let mut engine = ServiceHealthEngine::new();
        let settings = default_settings();
        let secs = vec![sample_section("main", "priority_failover", "")];
        let fail1 = json!({"outbounds": [{"tag": "sel-main", "selected": "n1"}, {"tag": "n1", "dial_ok": 0, "dial_fail": 3}]});
        let fail2 = json!({"outbounds": [{"tag": "sel-main", "selected": "n1"}, {"tag": "n1", "dial_ok": 0, "dial_fail": 6}]});
        let ok1 = json!({"outbounds": [{"tag": "sel-main", "selected": "n1"}, {"tag": "n1", "dial_ok": 2, "dial_fail": 6}]});
        let ok2 = json!({"outbounds": [{"tag": "sel-main", "selected": "n1"}, {"tag": "n1", "dial_ok": 5, "dial_fail": 6}]});

        for (ts, payload, expected) in [
            (10, &fail1, "degraded"),
            (20, &fail2, "unhealthy"),
            (30, &ok1, "degraded"),
            (40, &ok2, "healthy"),
        ] {
            let ev = engine.evaluate(ServiceHealthInput {
                now: ts,
                mode: ServiceHealthMode::Diagnostic,
                settings: &settings,
                sections: &secs,
                core_running: true,
                core_pid: Some(7),
                core_uptime_secs: ts as u64,
                wan_healthy: true,
                dns_healthy: true,
                firewall_ok: true,
                health_val: Some(payload),
                anomalies_val: None,
                flight_val: None,
                failover_val: None,
            });
            assert_eq!(ev.summary.sections[0].status, expected, "tick {ts}");
        }
    }

    #[test]
    fn test_single_service_failure_isolated_from_healthy_section() {
        let mut engine = ServiceHealthEngine::new();
        let settings = default_settings();
        let secs = vec![
            sample_section("svc_bad", "priority_failover", ""),
            sample_section("svc_ok", "priority_failover", ""),
        ];
        let health = json!({
            "outbounds": [
                {"tag": "sel-svc_bad", "selected": "n-bad"},
                {"tag": "n-bad", "dial_ok": 0, "dial_fail": 5},
                {"tag": "sel-svc_ok", "selected": "n-ok"},
                {"tag": "n-ok", "dial_ok": 12, "dial_fail": 0, "ewma_handshake_ms": 60}
            ]
        });
        let ev = engine.evaluate(ServiceHealthInput {
            now: 500,
            mode: ServiceHealthMode::Diagnostic,
            settings: &settings,
            sections: &secs,
            core_running: true,
            core_pid: Some(15),
            core_uptime_secs: 60,
            wan_healthy: true,
            dns_healthy: true,
            firewall_ok: true,
            health_val: Some(&health),
            anomalies_val: None,
            flight_val: None,
            failover_val: None,
        });
        assert_eq!(ev.summary.sections[0].status, "degraded");
        assert_eq!(ev.summary.sections[1].status, "healthy");
    }

    #[test]
    fn test_explicit_leaf_and_runtime_pin_and_removed_section_pruning() {
        let mut engine = ServiceHealthEngine::new();
        let settings = default_settings();
        let secs = vec![
            sample_section("pinned", "priority_failover", "leaf-pin"),
            sample_section("runtime_pin", "priority_failover", ""),
            sample_section("ephemeral", "priority_failover", ""),
        ];
        let fail_health = json!({
            "outbounds": [
                {"tag": "sel-pinned", "type": "Selector", "selected": "leaf-pin"},
                {"tag": "leaf-pin", "dial_ok": 0, "dial_fail": 4},
                {"tag": "sel-runtime_pin", "type": "Selector", "selected": "leaf-rt"},
                {"tag": "bal-runtime_pin-auto-failover", "type": "URLTest", "selected": "leaf-rt"},
                {"tag": "leaf-rt", "dial_ok": 0, "dial_fail": 4},
                {"tag": "sel-ephemeral", "type": "Selector", "selected": "leaf-e"},
                {"tag": "leaf-e", "dial_ok": 2, "dial_fail": 0}
            ]
        });
        for ts in [1000, 1015] {
            let ev = engine.evaluate(ServiceHealthInput {
                now: ts,
                mode: ServiceHealthMode::Assist,
                settings: &settings,
                sections: &secs,
                core_running: true,
                core_pid: Some(42),
                core_uptime_secs: ts as u64,
                wan_healthy: true,
                dns_healthy: true,
                firewall_ok: true,
                health_val: Some(&fail_health),
                anomalies_val: None,
                flight_val: None,
                failover_val: None,
            });
            assert!(ev.summary.sections[0].manual_pinned);
            assert!(ev.summary.sections[1].manual_pinned);
            assert!(ev.recommendations.is_empty());
        }
        assert!(engine.section_memory.contains_key("ephemeral"));

        let secs_reduced = vec![secs[0].clone()];
        let _ = engine.evaluate(ServiceHealthInput {
            now: 1030,
            mode: ServiceHealthMode::Assist,
            settings: &settings,
            sections: &secs_reduced,
            core_running: true,
            core_pid: Some(42),
            core_uptime_secs: 1030,
            wan_healthy: true,
            dns_healthy: true,
            firewall_ok: true,
            health_val: Some(&fail_health),
            anomalies_val: None,
            flight_val: None,
            failover_val: None,
        });
        assert!(!engine.section_memory.contains_key("ephemeral"));
    }

    #[test]
    fn test_off_observe_assist_separation_and_kill_switch_veto() {
        let mut engine = ServiceHealthEngine::new();
        let mut settings = default_settings();
        settings.tun_kill_switch = true;
        settings.emergency_direct_bypass = false;
        let secs = vec![sample_section("main", "priority_failover", "")];
        let fail_health = json!({
            "outbounds": [
                {"tag": "sel-main", "type": "Selector", "selected": "node-bad"},
                {"tag": "node-bad", "dial_ok": 0, "dial_fail": 4, "last_err_class": "timeout"},
                {"tag": "node-good", "dial_ok": 4, "dial_fail": 0}
            ]
        });

        // 1. Off mode disables evaluation and returns zero recommendations.
        let ev_off = engine.evaluate(ServiceHealthInput {
            now: 1000,
            mode: ServiceHealthMode::Off,
            settings: &settings,
            sections: &secs,
            core_running: true,
            core_pid: Some(42),
            core_uptime_secs: 20,
            wan_healthy: true,
            dns_healthy: true,
            firewall_ok: true,
            health_val: Some(&fail_health),
            anomalies_val: None,
            flight_val: None,
            failover_val: None,
        });
        assert_eq!(ev_off.summary.mode, "off");
        assert_eq!(ev_off.summary.root_cause, "disabled");
        assert!(ev_off.recommendations.is_empty());

        // 2. Core stopped under Kill Switch surfaces core_stopped_kill_switch and zero recommendations.
        let ev_ks = engine.evaluate(ServiceHealthInput {
            now: 1015,
            mode: ServiceHealthMode::Assist,
            settings: &settings,
            sections: &secs,
            core_running: false,
            core_pid: None,
            core_uptime_secs: 0,
            wan_healthy: true,
            dns_healthy: true,
            firewall_ok: true,
            health_val: None,
            anomalies_val: None,
            flight_val: None,
            failover_val: None,
        });
        assert_eq!(ev_ks.summary.root_cause, "core_stopped_kill_switch");
        assert_eq!(ev_ks.summary.sections[0].cause, "core_stopped_kill_switch");
        assert!(ev_ks.recommendations.is_empty());

        // 3. Diagnostic (Observe) mode evaluates Unhealthy status without emitting Assist actions.
        let fail_health_2 = json!({
            "outbounds": [
                {"tag": "sel-main", "type": "Selector", "selected": "node-bad"},
                {"tag": "node-bad", "dial_ok": 0, "dial_fail": 8, "last_err_class": "timeout"},
                {"tag": "node-good", "dial_ok": 4, "dial_fail": 0}
            ]
        });
        let _ = engine.evaluate(ServiceHealthInput {
            now: 1030,
            mode: ServiceHealthMode::Diagnostic,
            settings: &settings,
            sections: &secs,
            core_running: true,
            core_pid: Some(43),
            core_uptime_secs: 20,
            wan_healthy: true,
            dns_healthy: true,
            firewall_ok: true,
            health_val: Some(&fail_health),
            anomalies_val: None,
            flight_val: None,
            failover_val: None,
        });
        let ev_obs = engine.evaluate(ServiceHealthInput {
            now: 1045,
            mode: ServiceHealthMode::Diagnostic,
            settings: &settings,
            sections: &secs,
            core_running: true,
            core_pid: Some(43),
            core_uptime_secs: 35,
            wan_healthy: true,
            dns_healthy: true,
            firewall_ok: true,
            health_val: Some(&fail_health_2),
            anomalies_val: None,
            flight_val: None,
            failover_val: None,
        });
        assert_eq!(ev_obs.summary.mode, "diagnostic");
        assert_eq!(ev_obs.summary.sections[0].status, "unhealthy");
        assert!(
            ev_obs.recommendations.is_empty(),
            "Observe/Diagnostic mode must never emit Assist recommendations"
        );
    }
}
