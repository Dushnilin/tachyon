//! Bounded Adaptive Probe Scheduler & Layer-Separated Restore Gating (Full-only).
//!
//! Preserves Native Priority 5s critical failover checks inside `tachyon-core` intact
//! and never throttles Watchdog Core liveness, Kill Switch, firewall drift, or config drift.
//!
//! Separates the 5 operational layers cleanly:
//! - (a) Critical failover availability (`critical_failover`): Core Priority 5s + 15s Watchdog liveness/fw/KS (unthrottled).
//! - (b) Priority restore confirmation (`priority_restore`): 15s pure E2E `/proxies/{primary}/delay`
//!   checks (NO raw TCP fallback), requiring 2 consecutive passes + 45s cooldown while `on_backup`.
//! - (c) Diagnostic & WAN/DNS availability (`wan_dns_availability` bounded `[30, 60]s`,
//!   `diagnostic_deep` `[30, 60, 120, 300]s`): snaps immediately to `15s` on any fault,
//!   passive error, `firewall_drift`, or silent failover `selected` change.
//! - (d) Standby outbound checks (`standby_probes`): `[30, 60, 120, 300]s`, capped at 4/tick with
//!   30s per-target cooldown, suppressed when WAN is down, skips manual-pinned leaves.
//! - (e) App-level service health checks (`app_service_checks`): tracks `ServiceHealthMode`.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const BACKOFF_LADDER_SECS: [i64; 4] = [30, 60, 120, 300];
pub const WAN_DNS_BACKOFF_LADDER_SECS: [i64; 2] = [30, 60];
pub const FAULT_INTERVAL_SECS: i64 = 15;
pub const MAX_PROBES_PER_TICK: usize = 4;
pub const TARGET_COOLDOWN_SECS: i64 = 30;
pub const PRIORITY_RESTORE_COOLDOWN_SECS: i64 = 45;
pub const PRIORITY_RESTORE_CONFIRM_TICKS: u32 = 2;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct AdaptiveProbeLayers {
    pub critical_failover_interval_secs: i64,
    pub priority_restore_interval_secs: i64,
    pub wan_dns_interval_secs: i64,
    pub diagnostic_interval_secs: i64,
    pub standby_interval_secs: i64,
    pub app_service_mode: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AdaptiveProbeStats {
    pub enabled: bool,
    pub current_interval_secs: i64,
    pub backoff_step: usize,
    pub probes_executed: u64,
    pub probes_skipped: u64,
    pub wan_suppressed_probes: u64,
    pub fault_snaps: u64,
    pub priority_restores: u64,
    pub last_probe_ts: i64,
    pub last_plan_reason: String,
    #[serde(default)]
    pub layers: AdaptiveProbeLayers,
}

impl Default for AdaptiveProbeStats {
    fn default() -> Self {
        Self {
            enabled: false,
            current_interval_secs: FAULT_INTERVAL_SECS,
            backoff_step: 0,
            probes_executed: 0,
            probes_skipped: 0,
            wan_suppressed_probes: 0,
            fault_snaps: 0,
            priority_restores: 0,
            last_probe_ts: 0,
            last_plan_reason: "disabled".to_string(),
            layers: AdaptiveProbeLayers {
                critical_failover_interval_secs: 5,
                priority_restore_interval_secs: 0,
                wan_dns_interval_secs: FAULT_INTERVAL_SECS,
                diagnostic_interval_secs: FAULT_INTERVAL_SECS,
                standby_interval_secs: FAULT_INTERVAL_SECS,
                app_service_mode: "off".to_string(),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeTickPlan {
    pub run_wan_dns_probes: bool,
    pub run_deep_core_polls: bool,
    pub run_priority_restore_probes: bool,
    pub run_outbound_probes: bool,
    pub current_interval_secs: i64,
    pub wan_dns_interval_secs: i64,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeCandidate {
    pub tag: String,
    pub priority: u8,
    pub restore_group: Option<String>,
    pub quarantine_rem_s: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeTarget {
    pub tag: String,
    pub restore_group: Option<String>,
    pub quarantine_rem_s: u64,
}

#[derive(Debug, Default)]
pub struct AdaptiveProbeScheduler {
    pub current_interval_secs: i64,
    pub wan_dns_interval_secs: i64,
    pub backoff_step: usize,
    pub wan_dns_backoff_step: usize,
    pub probes_executed: u64,
    pub probes_skipped: u64,
    pub wan_suppressed_probes: u64,
    pub fault_snaps: u64,
    pub priority_restores: u64,
    pub last_probe_ts: i64,
    pub last_wan_dns_probe_ts: i64,
    pub last_plan_reason: String,
    pub any_on_backup: bool,
    consecutive_healthy_windows: u32,
    consecutive_wan_dns_healthy: u32,
    last_core_pid: Option<u32>,
    prev_dial_fail_total: Option<u64>,
    prev_dns_err_total: Option<u64>,
    last_selected_by_group: HashMap<String, String>,
    last_target_probe_ts: HashMap<String, i64>,
    last_priority_restore_ts: HashMap<String, i64>,
    restore_confirm_streaks: HashMap<String, u32>,
}

impl AdaptiveProbeScheduler {
    pub fn new() -> Self {
        Self {
            current_interval_secs: BACKOFF_LADDER_SECS[0],
            wan_dns_interval_secs: WAN_DNS_BACKOFF_LADDER_SECS[0],
            last_plan_reason: "idle".to_string(),
            ..Default::default()
        }
    }

    pub fn stats(
        &self,
        enabled: bool,
        wan_healthy: bool,
        app_service_mode: &str,
    ) -> AdaptiveProbeStats {
        if !enabled {
            let mut st = AdaptiveProbeStats::default();
            st.layers.app_service_mode = app_service_mode.to_string();
            return st;
        }
        AdaptiveProbeStats {
            enabled: true,
            current_interval_secs: self.current_interval_secs,
            backoff_step: self.backoff_step,
            probes_executed: self.probes_executed,
            probes_skipped: self.probes_skipped,
            wan_suppressed_probes: self.wan_suppressed_probes,
            fault_snaps: self.fault_snaps,
            priority_restores: self.priority_restores,
            last_probe_ts: self.last_probe_ts,
            last_plan_reason: self.last_plan_reason.clone(),
            layers: AdaptiveProbeLayers {
                critical_failover_interval_secs: 5,
                priority_restore_interval_secs: if self.any_on_backup && wan_healthy {
                    FAULT_INTERVAL_SECS
                } else {
                    0
                },
                wan_dns_interval_secs: self.wan_dns_interval_secs,
                diagnostic_interval_secs: self.current_interval_secs,
                standby_interval_secs: if wan_healthy {
                    self.current_interval_secs
                } else {
                    0
                },
                app_service_mode: app_service_mode.to_string(),
            },
        }
    }

    pub fn detect_passive_fault(
        &mut self,
        core_pid: Option<u32>,
        health_val: Option<&Value>,
        config_drift: bool,
        firewall_drift: bool,
    ) -> bool {
        if core_pid != self.last_core_pid {
            self.last_core_pid = core_pid;
            self.prev_dial_fail_total = None;
            self.prev_dns_err_total = None;
            self.last_selected_by_group.clear();
            self.restore_confirm_streaks.clear();
        }
        let mut fault = config_drift || firewall_drift || self.any_on_backup;
        let Some(hv) = health_val else {
            return fault;
        };

        if let Some(pressure) = hv.pointer("/memory/pressure_level").and_then(Value::as_str)
            && !pressure.is_empty()
            && !pressure.eq_ignore_ascii_case("normal")
        {
            fault = true;
        }

        let dns_err_total: u64 = hv
            .pointer("/dns/servers")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .map(|s| s.get("errors_total").and_then(Value::as_u64).unwrap_or(0))
                    .sum()
            })
            .unwrap_or(0);
        if let Some(prev_dns) = self.prev_dns_err_total
            && dns_err_total > prev_dns
        {
            fault = true;
        }
        self.prev_dns_err_total = Some(dns_err_total);

        let mut dial_fail_total = 0u64;
        let mut current_selected: HashMap<String, String> = HashMap::new();
        if let Some(outbounds) = hv.get("outbounds").and_then(Value::as_array) {
            for o in outbounds {
                dial_fail_total = dial_fail_total
                    .saturating_add(o.get("dial_fail").and_then(Value::as_u64).unwrap_or(0));
                if o.get("wg_up").and_then(Value::as_bool) == Some(false)
                    || o.get("wg_last_handshake_age_secs")
                        .and_then(Value::as_u64)
                        .is_some_and(|age| age > 180)
                {
                    fault = true;
                }
                if let Some(tag) = o.get("tag").and_then(Value::as_str).map(str::trim)
                    && let Some(sel) = o.get("selected").and_then(Value::as_str).map(str::trim)
                    && !tag.is_empty()
                    && !sel.is_empty()
                {
                    if let Some(prev_sel) = self.last_selected_by_group.get(tag)
                        && prev_sel != sel
                    {
                        // Silent failover change in Core URLTest/Selector detected immediately!
                        fault = true;
                    }
                    current_selected.insert(tag.to_string(), sel.to_string());
                }
            }
        }
        self.last_selected_by_group = current_selected;
        if let Some(prev_fail) = self.prev_dial_fail_total
            && dial_fail_total >= prev_fail.saturating_add(2)
        {
            fault = true;
        }
        self.prev_dial_fail_total = Some(dial_fail_total);

        fault
    }

    pub fn update_failover_backup_state(&mut self, failover_val: Option<&Value>) {
        let Some(fv) = failover_val else {
            return;
        };
        let on_backup = fv
            .get("groups")
            .and_then(Value::as_array)
            .is_some_and(|groups| {
                groups.iter().any(|g| {
                    let mode = g.get("mode").and_then(Value::as_str).unwrap_or("");
                    let is_prio = mode.is_empty() || mode.eq_ignore_ascii_case("priority");
                    is_prio && g.get("on_backup").and_then(Value::as_bool).unwrap_or(false)
                })
            });
        self.any_on_backup = on_backup;
        if !on_backup {
            self.restore_confirm_streaks.clear();
        }
    }

    pub fn plan_tick(
        &mut self,
        now: i64,
        enabled: bool,
        passive_fault: bool,
        prev_wan_healthy: bool,
        prev_dns_healthy: bool,
        core_alive: bool,
    ) -> ProbeTickPlan {
        if !enabled {
            self.last_plan_reason = "disabled".to_string();
            return ProbeTickPlan {
                run_wan_dns_probes: true,
                run_deep_core_polls: core_alive,
                run_priority_restore_probes: false,
                run_outbound_probes: false,
                current_interval_secs: FAULT_INTERVAL_SECS,
                wan_dns_interval_secs: FAULT_INTERVAL_SECS,
                reason: "disabled".to_string(),
            };
        }

        let in_fault = passive_fault
            || !prev_wan_healthy
            || !prev_dns_healthy
            || !core_alive
            || self.any_on_backup;
        if in_fault {
            let was_backed_off = self.current_interval_secs > FAULT_INTERVAL_SECS
                || self.backoff_step > 0
                || self.wan_dns_interval_secs > FAULT_INTERVAL_SECS;
            self.backoff_step = 0;
            self.wan_dns_backoff_step = 0;
            self.consecutive_healthy_windows = 0;
            self.consecutive_wan_dns_healthy = 0;
            self.current_interval_secs = FAULT_INTERVAL_SECS;
            self.wan_dns_interval_secs = FAULT_INTERVAL_SECS;
            if was_backed_off || passive_fault {
                self.fault_snaps = self.fault_snaps.saturating_add(1);
            }
            self.last_plan_reason = if self.any_on_backup && !passive_fault {
                "backup_restore_monitor".to_string()
            } else {
                "fault_snap".to_string()
            };
            return ProbeTickPlan {
                run_wan_dns_probes: true,
                run_deep_core_polls: core_alive,
                run_priority_restore_probes: core_alive
                    && prev_wan_healthy
                    && prev_dns_healthy
                    && self.any_on_backup,
                run_outbound_probes: core_alive && prev_wan_healthy,
                current_interval_secs: self.current_interval_secs,
                wan_dns_interval_secs: self.wan_dns_interval_secs,
                reason: self.last_plan_reason.clone(),
            };
        }

        if self.current_interval_secs < BACKOFF_LADDER_SECS[0] {
            self.current_interval_secs = BACKOFF_LADDER_SECS[0];
        }
        if self.wan_dns_interval_secs < WAN_DNS_BACKOFF_LADDER_SECS[0] {
            self.wan_dns_interval_secs = WAN_DNS_BACKOFF_LADDER_SECS[0];
        }

        let run_wan_dns = self.last_wan_dns_probe_ts == 0
            || now.saturating_sub(self.last_wan_dns_probe_ts) >= self.wan_dns_interval_secs;
        let run_deep = self.last_probe_ts == 0
            || now.saturating_sub(self.last_probe_ts) >= self.current_interval_secs;

        let reason = if self.last_probe_ts == 0 {
            "initial_probe"
        } else if run_deep {
            "scheduled_probe"
        } else if run_wan_dns {
            "wan_dns_availability_probe"
        } else {
            self.probes_skipped = self.probes_skipped.saturating_add(1);
            "healthy_backoff_skip"
        };
        self.last_plan_reason = reason.to_string();

        ProbeTickPlan {
            run_wan_dns_probes: run_wan_dns,
            run_deep_core_polls: core_alive && run_deep,
            run_priority_restore_probes: false,
            run_outbound_probes: core_alive && run_deep,
            current_interval_secs: self.current_interval_secs,
            wan_dns_interval_secs: self.wan_dns_interval_secs,
            reason: self.last_plan_reason.clone(),
        }
    }

    pub fn record_probe_outcome(
        &mut self,
        now: i64,
        wan_ok: bool,
        dns_ok: bool,
        passive_fault: bool,
        ran_wan_dns: bool,
        ran_deep: bool,
    ) {
        if ran_wan_dns {
            self.last_wan_dns_probe_ts = now;
            self.probes_executed = self.probes_executed.saturating_add(1);
            if wan_ok && dns_ok && !passive_fault && !self.any_on_backup {
                self.consecutive_wan_dns_healthy =
                    self.consecutive_wan_dns_healthy.saturating_add(1);
                let idx = (self.consecutive_wan_dns_healthy as usize)
                    .saturating_sub(1)
                    .min(WAN_DNS_BACKOFF_LADDER_SECS.len() - 1);
                self.wan_dns_backoff_step = idx;
                self.wan_dns_interval_secs = WAN_DNS_BACKOFF_LADDER_SECS[idx];
            } else {
                let was_higher = self.wan_dns_interval_secs > FAULT_INTERVAL_SECS;
                self.consecutive_wan_dns_healthy = 0;
                self.wan_dns_backoff_step = 0;
                self.wan_dns_interval_secs = FAULT_INTERVAL_SECS;
                if was_higher && (!wan_ok || !dns_ok || passive_fault) {
                    self.fault_snaps = self.fault_snaps.saturating_add(1);
                }
            }
        }

        if ran_deep {
            self.last_probe_ts = now;
            if wan_ok && dns_ok && !passive_fault && !self.any_on_backup {
                self.consecutive_healthy_windows =
                    self.consecutive_healthy_windows.saturating_add(1);
                let idx = (self.consecutive_healthy_windows as usize)
                    .saturating_sub(1)
                    .min(BACKOFF_LADDER_SECS.len() - 1);
                self.backoff_step = idx;
                self.current_interval_secs = BACKOFF_LADDER_SECS[idx];
            } else {
                let was_higher =
                    self.current_interval_secs > FAULT_INTERVAL_SECS || self.backoff_step > 0;
                self.consecutive_healthy_windows = 0;
                self.backoff_step = 0;
                self.current_interval_secs = FAULT_INTERVAL_SECS;
                if was_higher && (!wan_ok || !dns_ok || passive_fault) {
                    self.fault_snaps = self.fault_snaps.saturating_add(1);
                }
            }
        } else if !wan_ok || !dns_ok || passive_fault {
            let was_higher =
                self.current_interval_secs > FAULT_INTERVAL_SECS || self.backoff_step > 0;
            self.consecutive_healthy_windows = 0;
            self.backoff_step = 0;
            self.current_interval_secs = FAULT_INTERVAL_SECS;
            if was_higher {
                self.fault_snaps = self.fault_snaps.saturating_add(1);
            }
        }
    }

    pub fn select_bounded_targets(
        &mut self,
        now: i64,
        wan_healthy: bool,
        candidates: &[ProbeCandidate],
    ) -> Vec<ProbeTarget> {
        if !wan_healthy {
            if !candidates.is_empty() {
                self.wan_suppressed_probes = self
                    .wan_suppressed_probes
                    .saturating_add(candidates.len() as u64);
            }
            return Vec::new();
        }

        // Prune stale cooldown entries to bound memory on routers.
        self.last_target_probe_ts
            .retain(|_, ts| now.saturating_sub(*ts) < TARGET_COOLDOWN_SECS * 10);

        let mut ordered: Vec<&ProbeCandidate> = candidates
            .iter()
            .filter(|c| !c.tag.trim().is_empty())
            .collect();
        ordered.sort_by_key(|c| (c.priority, c.tag.as_str()));

        let mut seen: HashSet<String> = HashSet::new();
        let mut selected = Vec::new();
        for cand in ordered {
            if !seen.insert(cand.tag.clone()) {
                continue;
            }
            // Priority restore probes (priority == 0) obey a tight 15s cadence, while
            // standby/degraded diagnostic probes obey the 30s per-target cooldown.
            let cooldown = if cand.restore_group.is_some() {
                FAULT_INTERVAL_SECS
            } else {
                TARGET_COOLDOWN_SECS
            };
            if let Some(&last_ts) = self.last_target_probe_ts.get(&cand.tag)
                && now.saturating_sub(last_ts) < cooldown
            {
                continue;
            }
            self.last_target_probe_ts.insert(cand.tag.clone(), now);
            selected.push(ProbeTarget {
                tag: cand.tag.clone(),
                restore_group: cand.restore_group.clone(),
                quarantine_rem_s: cand.quarantine_rem_s,
            });
            if selected.len() >= MAX_PROBES_PER_TICK {
                break;
            }
        }
        selected
    }

    /// Require `PRIORITY_RESTORE_CONFIRM_TICKS` (2) consecutive passing E2E delay probes
    /// (with `quarantine_rem_s == 0`) plus `PRIORITY_RESTORE_COOLDOWN_SECS` (45s) before restoring.
    pub fn record_restore_probe_and_confirm(
        &mut self,
        now: i64,
        group_tag: &str,
        e2e_rtt_ms: u32,
        quarantine_rem_s: u64,
    ) -> bool {
        if group_tag.trim().is_empty() || quarantine_rem_s > 0 || e2e_rtt_ms == 0 {
            self.restore_confirm_streaks.remove(group_tag);
            return false;
        }
        let streak = self
            .restore_confirm_streaks
            .entry(group_tag.to_string())
            .or_insert(0);
        *streak = streak.saturating_add(1);
        if *streak < PRIORITY_RESTORE_CONFIRM_TICKS {
            return false;
        }
        if self.allow_priority_restore(now, group_tag) {
            self.restore_confirm_streaks.remove(group_tag);
            true
        } else {
            false
        }
    }

    pub fn allow_priority_restore(&mut self, now: i64, group_tag: &str) -> bool {
        if group_tag.trim().is_empty() {
            return false;
        }
        self.last_priority_restore_ts
            .retain(|_, ts| now.saturating_sub(*ts) < PRIORITY_RESTORE_COOLDOWN_SECS * 10);
        if let Some(&last_ts) = self.last_priority_restore_ts.get(group_tag)
            && now.saturating_sub(last_ts) < PRIORITY_RESTORE_COOLDOWN_SECS
        {
            return false;
        }
        self.last_priority_restore_ts
            .insert(group_tag.to_string(), now);
        self.priority_restores = self.priority_restores.saturating_add(1);
        true
    }
}

pub fn collect_probe_candidates(
    failover_val: Option<&Value>,
    service_health: &crate::service_health::ServiceHealthSummary,
    include_standby_diagnostic: bool,
) -> Vec<ProbeCandidate> {
    let mut out = Vec::new();
    let mut manual_leafs: HashSet<&str> = HashSet::new();
    for sec in &service_health.sections {
        if sec.manual_pinned && !sec.selected_leaf.trim().is_empty() {
            manual_leafs.insert(sec.selected_leaf.as_str());
        }
    }

    if let Some(groups) = failover_val
        .and_then(|v| v.get("groups"))
        .and_then(Value::as_array)
    {
        for g in groups {
            let on_backup = g.get("on_backup").and_then(Value::as_bool).unwrap_or(false);
            let group_tag = g.get("tag").and_then(Value::as_str).unwrap_or("").trim();
            let primary = g
                .get("primary")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let quarantine_rem_s = g
                .get("primary_quarantine_rem_s")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let mode = g.get("mode").and_then(Value::as_str).unwrap_or("");
            let is_priority = mode.is_empty() || mode.eq_ignore_ascii_case("priority");
            if on_backup
                && is_priority
                && !group_tag.is_empty()
                && !primary.is_empty()
                && !manual_leafs.contains(primary)
            {
                out.push(ProbeCandidate {
                    tag: primary.to_string(),
                    priority: 0,
                    restore_group: Some(group_tag.to_string()),
                    quarantine_rem_s,
                });
            }
        }
    }

    if include_standby_diagnostic {
        for sec in &service_health.sections {
            if !sec.manual_pinned
                && (sec.status == "degraded" || sec.status == "unhealthy")
                && !sec.selected_leaf.trim().is_empty()
            {
                out.push(ProbeCandidate {
                    tag: sec.selected_leaf.clone(),
                    priority: 1,
                    restore_group: None,
                    quarantine_rem_s: 0,
                });
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service_health::{SectionServiceHealth, ServiceHealthSummary};
    use serde_json::json;

    #[test]
    fn test_separated_backoff_ladders_wan_60s_and_diagnostic_300s() {
        let mut sched = AdaptiveProbeScheduler::new();

        // Initial tick runs both WAN/DNS availability and deep diagnostic checks.
        let p0 = sched.plan_tick(1000, true, false, true, true, true);
        assert!(p0.run_wan_dns_probes);
        assert!(p0.run_deep_core_polls);
        assert_eq!(p0.reason, "initial_probe");
        sched.record_probe_outcome(
            1000,
            true,
            true,
            false,
            p0.run_wan_dns_probes,
            p0.run_deep_core_polls,
        );
        assert_eq!(sched.wan_dns_interval_secs, 30);
        assert_eq!(sched.current_interval_secs, 30);

        // 15s later -> both skipped (< 30s)
        let p_skip = sched.plan_tick(1015, true, false, true, true, true);
        assert!(!p_skip.run_wan_dns_probes);
        assert!(!p_skip.run_deep_core_polls);
        assert_eq!(p_skip.reason, "healthy_backoff_skip");
        assert_eq!(sched.probes_skipped, 1);

        // At +30s -> both run; WAN/DNS caps at 60s, diagnostic moves to 60s.
        let p1 = sched.plan_tick(1030, true, false, true, true, true);
        assert!(p1.run_wan_dns_probes);
        assert!(p1.run_deep_core_polls);
        sched.record_probe_outcome(
            1030,
            true,
            true,
            false,
            p1.run_wan_dns_probes,
            p1.run_deep_core_polls,
        );
        assert_eq!(sched.wan_dns_interval_secs, 60);
        assert_eq!(sched.current_interval_secs, 60);

        // At +60s later (1090) -> both run; WAN/DNS stays capped at 60s, diagnostic moves to 120s.
        let p2 = sched.plan_tick(1090, true, false, true, true, true);
        assert!(p2.run_wan_dns_probes);
        assert!(p2.run_deep_core_polls);
        sched.record_probe_outcome(
            1090,
            true,
            true,
            false,
            p2.run_wan_dns_probes,
            p2.run_deep_core_polls,
        );
        assert_eq!(sched.wan_dns_interval_secs, 60);
        assert_eq!(sched.current_interval_secs, 120);

        // At 1150 (+60s): WAN/DNS availability runs while deep diagnostic stays backed off!
        let p_mid = sched.plan_tick(1150, true, false, true, true, true);
        assert!(p_mid.run_wan_dns_probes);
        assert!(!p_mid.run_deep_core_polls);
        assert_eq!(p_mid.reason, "wan_dns_availability_probe");
        sched.record_probe_outcome(
            1150,
            true,
            true,
            false,
            p_mid.run_wan_dns_probes,
            p_mid.run_deep_core_polls,
        );

        // At 1210 (+120s since 1090) -> deep diagnostic runs and steps to 300s (max).
        let p3 = sched.plan_tick(1210, true, false, true, true, true);
        assert!(p3.run_wan_dns_probes);
        assert!(p3.run_deep_core_polls);
        sched.record_probe_outcome(
            1210,
            true,
            true,
            false,
            p3.run_wan_dns_probes,
            p3.run_deep_core_polls,
        );
        assert_eq!(sched.wan_dns_interval_secs, 60);
        assert_eq!(sched.current_interval_secs, 300);

        // 150s later (1360) -> deep diagnostic still skipped (< 300s), WAN/DNS runs at bounded 60s ceiling!
        let p4 = sched.plan_tick(1360, true, false, true, true, true);
        assert!(!p4.run_deep_core_polls);
        assert!(p4.run_wan_dns_probes);
    }

    #[test]
    fn test_passive_fault_and_silent_failover_snap_immediately_to_15s() {
        let mut sched = AdaptiveProbeScheduler::new();
        sched.record_probe_outcome(1000, true, true, false, true, true);
        sched.record_probe_outcome(1030, true, true, false, true, true);
        sched.record_probe_outcome(1090, true, true, false, true, true);
        sched.record_probe_outcome(1210, true, true, false, true, true);
        assert_eq!(sched.current_interval_secs, 300);

        // Baseline: selected = node-1, dial_fail = 0
        assert!(!sched.detect_passive_fault(
            Some(42),
            Some(&json!({
                "outbounds": [
                    {"tag": "bal-main", "selected": "node-1", "dial_fail": 0},
                    {"tag": "node-1", "dial_fail": 0}
                ]
            })),
            false,
            false
        ));

        // Silent failover while idle (0 dial_fail, selected flips node-1 -> node-2) snaps immediately!
        assert!(sched.detect_passive_fault(
            Some(42),
            Some(&json!({
                "outbounds": [
                    {"tag": "bal-main", "selected": "node-2", "dial_fail": 0},
                    {"tag": "node-1", "dial_fail": 0}
                ]
            })),
            false,
            false
        ));

        let plan = sched.plan_tick(1225, true, true, true, true, true);
        assert!(plan.run_wan_dns_probes);
        assert!(plan.run_deep_core_polls);
        assert_eq!(plan.current_interval_secs, 15);
        assert_eq!(plan.reason, "fault_snap");
        assert!(sched.fault_snaps >= 1);
    }

    #[test]
    fn test_wan_down_suppresses_outbound_probes_and_caps_at_4_with_cooldown() {
        let mut sched = AdaptiveProbeScheduler::new();
        let cands: Vec<ProbeCandidate> = (1..=6)
            .map(|i| ProbeCandidate {
                tag: format!("node-{i}"),
                priority: 1,
                restore_group: None,
                quarantine_rem_s: 0,
            })
            .collect();

        let sup = sched.select_bounded_targets(2000, false, &cands);
        assert!(sup.is_empty());
        assert_eq!(sched.wan_suppressed_probes, 6);

        let sel1 = sched.select_bounded_targets(2010, true, &cands);
        assert_eq!(sel1.len(), MAX_PROBES_PER_TICK);
        assert_eq!(sel1[0].tag, "node-1");

        let sel2 = sched.select_bounded_targets(2020, true, &cands);
        assert_eq!(sel2.len(), 2);
        assert_eq!(sel2[0].tag, "node-5");
        assert_eq!(sel2[1].tag, "node-6");
    }

    #[test]
    fn test_priority_restore_requires_two_e2e_passes_quarantine_zero_and_cooldown() {
        let mut sched = AdaptiveProbeScheduler::new();

        // Off mode always preserves upstream cadence & disabled stats.
        let off_plan = sched.plan_tick(500, false, false, true, true, true);
        assert!(off_plan.run_wan_dns_probes);
        assert!(!off_plan.run_outbound_probes);
        assert_eq!(off_plan.reason, "disabled");
        assert!(!sched.stats(false, true, "off").enabled);

        // Quarantined or failed E2E probe must not confirm restore.
        assert!(!sched.record_restore_probe_and_confirm(100, "pri-main", 40, 10));
        assert!(!sched.record_restore_probe_and_confirm(115, "pri-main", 0, 0));

        // Requires 2 consecutive passing E2E probes.
        assert!(!sched.record_restore_probe_and_confirm(130, "pri-main", 42, 0));
        assert!(sched.record_restore_probe_and_confirm(145, "pri-main", 38, 0));
        assert_eq!(sched.priority_restores, 1);

        // Within 45s cooldown after restore -> blocked even with 2 passes.
        assert!(!sched.record_restore_probe_and_confirm(160, "pri-main", 35, 0));
        assert!(!sched.record_restore_probe_and_confirm(175, "pri-main", 35, 0));
        // After 45s cooldown -> allowed on next confirmed check.
        assert!(sched.record_restore_probe_and_confirm(195, "pri-main", 35, 0));
        assert_eq!(sched.priority_restores, 2);

        let failover_val = json!({
            "groups": [
                {"tag": "pri-main", "mode": "priority", "on_backup": true, "primary": "p1", "primary_quarantine_rem_s": 0},
                {"tag": "pri-pin", "mode": "priority", "on_backup": true, "primary": "pinned-leaf", "primary_quarantine_rem_s": 0}
            ]
        });
        let summary = ServiceHealthSummary {
            sections: vec![SectionServiceHealth {
                section_id: "s-pin".to_string(),
                selected_leaf: "pinned-leaf".to_string(),
                manual_pinned: true,
                status: "degraded".to_string(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let collected = collect_probe_candidates(Some(&failover_val), &summary, true);
        assert_eq!(collected.len(), 1);
        assert_eq!(collected[0].tag, "p1");
        assert_eq!(collected[0].restore_group.as_deref(), Some("pri-main"));
    }
}
