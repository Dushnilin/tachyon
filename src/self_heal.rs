//! Deterministic L0–L6 self-healing planner with exponential backoff,
//! NAND flash write budgeting, WAN-down suppression, and Fail-Closed veto.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const MAX_AUTO_ACTIONS_10M: usize = 8;
pub const MAX_FLASH_WRITES_1H: usize = 2;
pub const MAX_ACTIONS_PER_TICK: usize = 2;
pub const BACKOFF_LADDER_SECS: &[i64] = &[30, 90, 300, 900];
pub const EMERGENCY_BYPASS_RETRY_SECS: i64 = 600;
pub const BACKOFF_HEALTHY_RESET_SECS: i64 = 900;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelfHealMode {
    Observe,
    SafeAuto,
    FullAuto,
}

impl SelfHealMode {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "observe" | "off" | "diagnostic" => Self::Observe,
            "full_auto" | "full" | "aggressive" => Self::FullAuto,
            _ => Self::SafeAuto,
        }
    }

    #[allow(dead_code)]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Observe => "observe",
            Self::SafeAuto => "safe_auto",
            Self::FullAuto => "full_auto",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ActionBackoff {
    pub consecutive_failures: u32,
    pub next_allowed_ts: i64,
    pub last_ok_ts: i64,
    pub last_attempt_ts: i64,
}

#[derive(Debug, Clone, Default)]
pub struct SelfHealBudget {
    pub actions_10m: Vec<i64>,
    pub flash_writes_1h: Vec<i64>,
    pub backoffs: HashMap<String, ActionBackoff>,
}

impl SelfHealBudget {
    pub fn prune(&mut self, now: i64) {
        self.actions_10m.retain(|&ts| now.saturating_sub(ts) < 600);
        self.flash_writes_1h
            .retain(|&ts| now.saturating_sub(ts) < 3600);
        self.backoffs
            .retain(|_, b| now.saturating_sub(b.last_attempt_ts.max(b.last_ok_ts)) <= 7200);
    }

    pub fn can_run(&mut self, key: &str, now: i64, writes_flash: bool) -> bool {
        self.prune(now);
        if self.actions_10m.len() >= MAX_AUTO_ACTIONS_10M {
            return false;
        }
        if writes_flash && self.flash_writes_1h.len() >= MAX_FLASH_WRITES_1H {
            return false;
        }
        if let Some(b) = self.backoffs.get(key)
            && now < b.next_allowed_ts
        {
            return false;
        }
        true
    }

    pub fn record_attempt(&mut self, key: &str, now: i64, writes_flash: bool) {
        self.prune(now);
        self.actions_10m.push(now);
        if writes_flash {
            self.flash_writes_1h.push(now);
        }
        let entry = self.backoffs.entry(key.to_string()).or_default();
        entry.last_attempt_ts = now;
        // Optimistic floor cooldown prevents duplicate dispatch before outcome is recorded.
        if entry.next_allowed_ts < now + BACKOFF_LADDER_SECS[0] {
            entry.next_allowed_ts = now + BACKOFF_LADDER_SECS[0];
        }
    }

    pub fn record_outcome(&mut self, key: &str, now: i64, ok: bool) {
        let entry = self.backoffs.entry(key.to_string()).or_default();
        entry.last_attempt_ts = now;
        if ok {
            entry.consecutive_failures = 0;
            entry.last_ok_ts = now;
            entry.next_allowed_ts = now + BACKOFF_LADDER_SECS[0];
        } else {
            entry.consecutive_failures = entry.consecutive_failures.saturating_add(1);
            let idx = (entry.consecutive_failures.saturating_sub(1) as usize)
                .min(BACKOFF_LADDER_SECS.len() - 1);
            entry.next_allowed_ts = now + BACKOFF_LADDER_SECS[idx];
        }
    }

    pub fn reset_stale_healthy(&mut self, now: i64) {
        self.backoffs.retain(|_, b| {
            !(b.consecutive_failures > 0
                && b.last_ok_ts > b.last_attempt_ts
                && now.saturating_sub(b.last_ok_ts) >= BACKOFF_HEALTHY_RESET_SECS)
        });
    }

    pub fn reset_all_backoffs(&mut self) {
        self.backoffs.clear();
        self.actions_10m.clear();
    }

    pub fn active_backoffs_json(&self, now: i64) -> Vec<Value> {
        let mut items: Vec<Value> = self
            .backoffs
            .iter()
            .filter(|(_, b)| b.next_allowed_ts > now)
            .map(|(k, b)| {
                json!({
                    "action": k,
                    "consecutive_failures": b.consecutive_failures,
                    "retry_in_secs": b.next_allowed_ts.saturating_sub(now),
                    "last_attempt_ts": b.last_attempt_ts,
                })
            })
            .collect();
        items.sort_by(|a, b| {
            a.get("action")
                .and_then(Value::as_str)
                .cmp(&b.get("action").and_then(Value::as_str))
        });
        items
    }
}

#[derive(Debug, Clone, Default)]
pub struct SelfHealObservation {
    pub now: i64,
    pub mode: Option<SelfHealMode>,
    pub watchdog_enabled: bool,
    pub manual_stop: bool,
    pub is_entware: bool,
    pub proxy_mode: String,
    pub wan_healthy: bool,
    pub wan_just_recovered: bool,
    pub core_alive: bool,
    pub core_health_reachable: bool,
    pub core_unresponsive_streak: u32,
    pub duplicate_core_count: usize,
    pub clock_skew: bool,
    pub tmpfs_free_pct: Option<u8>,
    pub dnsmasq_cascade_broken: bool,
    pub resolv_conf_invalid: bool,
    pub fw4_offload_guard_missing: bool,
    pub ip_symlink_clobbered: bool,
    pub odhcpd_ipv6_missing: bool,
    pub fakeip6_drift: bool,
    pub fd_pct: u8,
    pub core_memory_pressure_critical: bool,
    pub stale_wg_tags: Vec<String>,
    pub empty_sub_count: usize,
    pub warp_zero_healthy_sources: Vec<String>,
    pub stream_down: bool,
    pub dns_bootstrap_broken: bool,
    pub dns_upstream_error_burst: bool,
    pub proxy_health_failed: bool,
    pub lkg_rollback_exhausted: bool,
    pub emergency_direct_bypass_setting: bool,
    pub has_fail_closed_section: bool,
    pub emergency_bypass_active: bool,
    pub emergency_bypass_since: i64,
    pub reconnect_count_1h: u32,
    pub anomaly_reconnect_threshold: u32,
    pub anomaly_detection_enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelfHealAction {
    Fix {
        fix_id: String,
        level: &'static str,
        reason: String,
    },
    EnterEmergencyBypass {
        reason: String,
    },
    ProbeExitEmergencyBypass,
    RecordAnomalyAlert {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelfHealDecision {
    pub action: SelfHealAction,
    pub writes_flash: bool,
}

fn push_fix_if_allowed(
    out: &mut Vec<SelfHealDecision>,
    budget: &mut SelfHealBudget,
    now: i64,
    fix_id: impl Into<String>,
    level: &'static str,
    reason: impl Into<String>,
    writes_flash: bool,
) -> bool {
    if out.len() >= MAX_ACTIONS_PER_TICK {
        return false;
    }
    let fid = fix_id.into();
    let key = format!("sh:{fid}");
    if !budget.can_run(&key, now, writes_flash) {
        return false;
    }
    budget.record_attempt(&key, now, writes_flash);
    out.push(SelfHealDecision {
        action: SelfHealAction::Fix {
            fix_id: fid,
            level,
            reason: reason.into(),
        },
        writes_flash,
    });
    true
}

pub fn plan_self_heal_actions(
    obs: &SelfHealObservation,
    budget: &mut SelfHealBudget,
) -> Vec<SelfHealDecision> {
    let mut out = Vec::new();
    if !obs.watchdog_enabled || obs.manual_stop {
        return out;
    }
    budget.prune(obs.now);
    budget.reset_stale_healthy(obs.now);

    if obs.anomaly_detection_enabled
        && obs.anomaly_reconnect_threshold > 0
        && obs.reconnect_count_1h >= obs.anomaly_reconnect_threshold
    {
        let key = "sh:anomaly_reconnects";
        if budget
            .backoffs
            .get(key)
            .is_none_or(|b| obs.now >= b.next_allowed_ts)
        {
            let entry = budget.backoffs.entry(key.to_string()).or_default();
            entry.last_attempt_ts = obs.now;
            entry.next_allowed_ts = obs.now + 600;
            out.push(SelfHealDecision {
                action: SelfHealAction::RecordAnomalyAlert {
                    reason: format!(
                        "Высокая частота переподключений ядра: {} за 1 ч (порог {})",
                        obs.reconnect_count_1h, obs.anomaly_reconnect_threshold
                    ),
                },
                writes_flash: false,
            });
        }
    }

    let mode = obs.mode.unwrap_or(SelfHealMode::SafeAuto);
    if mode == SelfHealMode::Observe {
        return out;
    }

    // L6 exit probe when already in Emergency Direct Bypass
    if obs.emergency_bypass_active {
        if obs.wan_healthy
            && obs.now.saturating_sub(obs.emergency_bypass_since) >= EMERGENCY_BYPASS_RETRY_SECS
        {
            out.push(SelfHealDecision {
                action: SelfHealAction::ProbeExitEmergencyBypass,
                writes_flash: false,
            });
        }
        return out;
    }

    // L0: RAM tmpfs pressure cleanup works even while WAN is offline.
    if obs.tmpfs_free_pct.is_some_and(|pct| pct < 10) {
        push_fix_if_allowed(
            &mut out,
            budget,
            obs.now,
            "cleanup_tmpfs_artifacts",
            "L0",
            "Мало свободного места в RAM tmpfs (< 10%)",
            false,
        );
    }

    // WAN-down suppression: never trigger core/DNS/network escalations when WAN is unreachable.
    if !obs.wan_healthy {
        return out;
    }

    // L6: Emergency Direct Bypass (strictly vetoed when any active section is Fail-Closed).
    if obs.lkg_rollback_exhausted
        && obs.emergency_direct_bypass_setting
        && !obs.has_fail_closed_section
        && !obs.emergency_bypass_active
    {
        out.push(SelfHealDecision {
            action: SelfHealAction::EnterEmergencyBypass {
                reason: "Все попытки восстановления L3–L5 исчерпаны; активирован аварийный прямой доступ".to_string(),
            },
            writes_flash: false,
        });
        return out;
    }

    // L1: System clock precedes TLS/core/DNS checks.
    if obs.clock_skew {
        push_fix_if_allowed(
            &mut out,
            budget,
            obs.now,
            "fix_system_time",
            "L1",
            "Системное время роутера сбито — запуск синхронизации NTP",
            false,
        );
    }

    let is_socks_only = obs.proxy_mode.eq_ignore_ascii_case("socks");

    // L1: OpenWrt OS-level invariants
    if !obs.is_entware {
        if obs.ip_symlink_clobbered {
            push_fix_if_allowed(
                &mut out,
                budget,
                obs.now,
                "fix_ip_symlink",
                "L1",
                "BusyBox перезаписал симлинк /sbin/ip",
                true,
            );
        }
        if !is_socks_only && obs.fw4_offload_guard_missing {
            push_fix_if_allowed(
                &mut out,
                budget,
                obs.now,
                "sync_flow_offload_guard",
                "L1",
                "Отсутствует защита Flow Offloading (10-tachyon-offload.nft)",
                false,
            );
        }
        if obs.dnsmasq_cascade_broken {
            push_fix_if_allowed(
                &mut out,
                budget,
                obs.now,
                "fix_dnsmasq",
                "L1",
                "Нарушен каскад dnsmasq -> 127.0.0.42#53",
                false,
            );
        }
        if obs.resolv_conf_invalid {
            push_fix_if_allowed(
                &mut out,
                budget,
                obs.now,
                "fix_resolv_symlink",
                "L1",
                "Повреждён системный /etc/resolv.conf",
                false,
            );
        }
        if !is_socks_only && obs.odhcpd_ipv6_missing {
            push_fix_if_allowed(
                &mut out,
                budget,
                obs.now,
                "fix_odhcpd_ipv6_dns",
                "L1",
                "Не настроен IPv6 DNS в odhcpd для LAN",
                true,
            );
        }
    }

    // L3: Stalled PID (alive but health API unreachable) or duplicate core processes.
    if (obs.core_alive && !obs.core_health_reachable && obs.core_unresponsive_streak >= 3)
        || obs.duplicate_core_count > 1
    {
        let reason = if obs.duplicate_core_count > 1 {
            format!(
                "Обнаружены дублирующиеся процессы tachyon-core ({})",
                obs.duplicate_core_count
            )
        } else {
            format!(
                "Процесс tachyon-core не отвечает на /tachyon/health ({} тика подряд)",
                obs.core_unresponsive_streak
            )
        };
        push_fix_if_allowed(
            &mut out,
            budget,
            obs.now,
            "restart_core",
            "L3",
            reason,
            false,
        );
    }

    // L2: FakeIPv6 config drift after dynamic WAN6 change
    if obs.core_alive && obs.fakeip6_drift {
        push_fix_if_allowed(
            &mut out,
            budget,
            obs.now,
            "hot_reload_core",
            "L2",
            "Рассинхронизация FakeIPv6 с активным состоянием IPv6",
            false,
        );
    }

    // L1: Critical memory pressure inside tachyon-core
    if obs.core_alive && obs.core_memory_pressure_critical {
        push_fix_if_allowed(
            &mut out,
            budget,
            obs.now,
            "trim_core_memory",
            "L1",
            "Критическое давление памяти внутри tachyon-core",
            false,
        );
    }

    // L1: FD exhaustion
    if obs.core_alive && obs.fd_pct >= 85 {
        push_fix_if_allowed(
            &mut out,
            budget,
            obs.now,
            "flush_conntrack",
            "L1",
            format!(
                "Критическое заполнение файловых дескрипторов ({}%)",
                obs.fd_pct
            ),
            false,
        );
    }

    // L1: Stale WireGuard/AWG handshakes (max 2 per tick)
    if obs.core_alive {
        for tag in obs.stale_wg_tags.iter().take(2) {
            push_fix_if_allowed(
                &mut out,
                budget,
                obs.now,
                format!("reset_outbound_pool:{tag}"),
                "L1",
                format!("Устаревший handshake WireGuard/AWG на узле '{tag}'"),
                false,
            );
        }
    }

    // L1: Companion streamer down
    if obs.stream_down {
        push_fix_if_allowed(
            &mut out,
            budget,
            obs.now,
            "restart_stream_service",
            "L1",
            "Служба tachyon-stream не отвечает на пробу /echo",
            false,
        );
    }

    // L1: Fast retry empty subscriptions after WAN recovery
    if obs.wan_just_recovered && obs.empty_sub_count > 0 {
        push_fix_if_allowed(
            &mut out,
            budget,
            obs.now,
            "update_subscriptions",
            "L1",
            format!(
                "WAN восстановлен: повтор загрузки {} пустых подписок",
                obs.empty_sub_count
            ),
            true,
        );
    }

    // L1: WARP Auto pool with zero healthy slots
    if let Some(src_id) = obs.warp_zero_healthy_sources.first() {
        push_fix_if_allowed(
            &mut out,
            budget,
            obs.now,
            format!("repair_warp_auto:{src_id}"),
            "L1",
            format!("Пул WARP Auto '{src_id}' без здоровых слотов"),
            false,
        );
    }

    // L3: Proxy E2E health failure (from ai_proxy_health_* settings)
    if obs.core_alive && obs.proxy_health_failed {
        let scheduled = push_fix_if_allowed(
            &mut out,
            budget,
            obs.now,
            "reset_outbound_pool",
            "L1",
            "Сбой проверки прокси: сброс пула активного узла",
            false,
        );
        if !scheduled {
            let reset_fails = budget
                .backoffs
                .get("sh:reset_outbound_pool")
                .map_or(0, |b| b.consecutive_failures);
            if reset_fails >= 2 {
                push_fix_if_allowed(
                    &mut out,
                    budget,
                    obs.now,
                    "restart_core",
                    "L3",
                    "Устойчивый сбой проверки прокси: перезапуск ядра",
                    false,
                );
            }
        }
    }

    // L4 (FullAuto only): bounded bootstrap DNS repair; never silently overwrite user DNS with DoH.
    if mode == SelfHealMode::FullAuto && obs.dns_bootstrap_broken {
        push_fix_if_allowed(
            &mut out,
            budget,
            obs.now,
            "fix_bootstrap_dns",
            "L4",
            "Bootstrap DNS недоступен или попал в петлю FakeIP: автоподбор",
            true,
        );
    } else if obs.core_alive && obs.dns_upstream_error_burst && !obs.dns_bootstrap_broken {
        push_fix_if_allowed(
            &mut out,
            budget,
            obs.now,
            "flush_core_dns",
            "L1",
            "Устойчивые ошибки DNS-апстримов: сброс кэша DNS без изменения настроек",
            false,
        );
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn healthy_obs(now: i64) -> SelfHealObservation {
        SelfHealObservation {
            now,
            mode: Some(SelfHealMode::SafeAuto),
            watchdog_enabled: true,
            manual_stop: false,
            is_entware: false,
            proxy_mode: "tproxy".into(),
            wan_healthy: true,
            core_alive: true,
            core_health_reachable: true,
            tmpfs_free_pct: Some(70),
            emergency_direct_bypass_setting: true,
            ..Default::default()
        }
    }

    #[test]
    fn observe_mode_emits_no_mutating_actions() {
        let mut budget = SelfHealBudget::default();
        let mut obs = healthy_obs(1000);
        obs.mode = Some(SelfHealMode::Observe);
        obs.dnsmasq_cascade_broken = true;
        obs.core_unresponsive_streak = 5;
        obs.core_health_reachable = false;
        obs.anomaly_detection_enabled = true;
        obs.anomaly_reconnect_threshold = 3;
        obs.reconnect_count_1h = 5;
        let decisions = plan_self_heal_actions(&obs, &mut budget);
        assert_eq!(decisions.len(), 1);
        assert!(matches!(
            decisions[0].action,
            SelfHealAction::RecordAnomalyAlert { .. }
        ));
    }

    #[test]
    fn wan_down_suppresses_network_fixes_but_allows_l0_tmpfs_cleanup() {
        let mut budget = SelfHealBudget::default();
        let mut obs = healthy_obs(1000);
        obs.wan_healthy = false;
        obs.tmpfs_free_pct = Some(5);
        obs.dnsmasq_cascade_broken = true;
        obs.stale_wg_tags = vec!["wg1".into()];
        let decisions = plan_self_heal_actions(&obs, &mut budget);
        assert_eq!(decisions.len(), 1);
        assert!(matches!(
            &decisions[0].action,
            SelfHealAction::Fix { fix_id, level, .. }
            if fix_id == "cleanup_tmpfs_artifacts" && *level == "L0"
        ));
    }

    #[test]
    fn stalled_core_pid_triggers_l3_restart_after_three_ticks() {
        let mut budget = SelfHealBudget::default();
        let mut obs = healthy_obs(1000);
        obs.core_health_reachable = false;
        obs.core_unresponsive_streak = 2;
        assert!(plan_self_heal_actions(&obs, &mut budget).is_empty());

        obs.core_unresponsive_streak = 3;
        let decisions = plan_self_heal_actions(&obs, &mut budget);
        assert!(decisions.iter().any(|d| matches!(
            &d.action,
            SelfHealAction::Fix { fix_id, level, .. }
            if fix_id == "restart_core" && *level == "L3"
        )));
    }

    #[test]
    fn openwrt_l1_dnsmasq_and_fw4_guard_heal_automatically() {
        let mut budget = SelfHealBudget::default();
        let mut obs = healthy_obs(1000);
        obs.dnsmasq_cascade_broken = true;
        obs.fw4_offload_guard_missing = true;
        let decisions = plan_self_heal_actions(&obs, &mut budget);
        assert_eq!(decisions.len(), 2);
        assert!(decisions.iter().any(|d| matches!(
            &d.action,
            SelfHealAction::Fix { fix_id, .. } if fix_id == "sync_flow_offload_guard"
        )));
        assert!(decisions.iter().any(|d| matches!(
            &d.action,
            SelfHealAction::Fix { fix_id, .. } if fix_id == "fix_dnsmasq"
        )));
    }

    #[test]
    fn backoff_escalates_and_flash_budget_caps_config_writes() {
        let mut budget = SelfHealBudget::default();
        assert!(budget.can_run("sh:fix_bootstrap_dns", 100, true));
        budget.record_attempt("sh:fix_bootstrap_dns", 100, true);
        budget.record_outcome("sh:fix_bootstrap_dns", 100, false);
        assert!(!budget.can_run("sh:fix_bootstrap_dns", 120, true));
        assert!(budget.can_run("sh:fix_bootstrap_dns", 131, true));
        budget.record_attempt("sh:fix_bootstrap_dns", 131, true);
        budget.record_outcome("sh:fix_bootstrap_dns", 131, false);
        // Second flash write hit MAX_FLASH_WRITES_1H (2)
        assert!(!budget.can_run("sh:switch_to_doh", 200, true));
        // Non-flash runtime action still allowed
        assert!(budget.can_run("sh:flush_core_dns", 200, false));
    }

    #[test]
    fn full_auto_allows_bootstrap_dns_but_safe_auto_does_not() {
        let mut b1 = SelfHealBudget::default();
        let mut obs = healthy_obs(1000);
        obs.dns_bootstrap_broken = true;
        obs.mode = Some(SelfHealMode::SafeAuto);
        assert!(plan_self_heal_actions(&obs, &mut b1).is_empty());

        let mut b2 = SelfHealBudget::default();
        obs.mode = Some(SelfHealMode::FullAuto);
        let decisions = plan_self_heal_actions(&obs, &mut b2);
        assert!(decisions.iter().any(|d| matches!(
            &d.action,
            SelfHealAction::Fix { fix_id, level, .. }
            if fix_id == "fix_bootstrap_dns" && *level == "L4"
        )));
    }

    #[test]
    fn emergency_bypass_respects_fail_closed_veto_and_probes_exit() {
        let mut budget = SelfHealBudget::default();
        let mut obs = healthy_obs(1000);
        obs.lkg_rollback_exhausted = true;
        obs.emergency_direct_bypass_setting = true;
        obs.has_fail_closed_section = true;
        assert!(plan_self_heal_actions(&obs, &mut budget).is_empty());

        obs.has_fail_closed_section = false;
        let enter = plan_self_heal_actions(&obs, &mut budget);
        assert!(matches!(
            enter[0].action,
            SelfHealAction::EnterEmergencyBypass { .. }
        ));

        obs.emergency_bypass_active = true;
        obs.emergency_bypass_since = 1000;
        obs.now = 1500;
        assert!(plan_self_heal_actions(&obs, &mut budget).is_empty());
        obs.now = 1605;
        let exit = plan_self_heal_actions(&obs, &mut budget);
        assert!(matches!(
            exit[0].action,
            SelfHealAction::ProbeExitEmergencyBypass
        ));
    }

    #[test]
    fn full_auto_upstream_dns_errors_never_plan_switch_to_doh() {
        let mut budget = SelfHealBudget::default();
        let mut obs = healthy_obs(1000);
        obs.mode = Some(SelfHealMode::FullAuto);
        obs.dns_bootstrap_broken = false;
        obs.dns_upstream_error_burst = true;
        let decisions = plan_self_heal_actions(&obs, &mut budget);
        assert!(!decisions.iter().any(|d| matches!(
            &d.action,
            SelfHealAction::Fix { fix_id, .. } if fix_id == "switch_to_doh"
        )));
        assert_eq!(decisions.len(), 1);
        assert!(!decisions[0].writes_flash);
        assert!(matches!(
            &decisions[0].action,
            SelfHealAction::Fix { fix_id, level, .. }
            if fix_id == "flush_core_dns" && *level == "L1"
        ));
    }

    #[test]
    fn full_auto_bootstrap_dns_broken_respects_flash_write_budget() {
        let mut budget = SelfHealBudget::default();
        let mut obs = healthy_obs(1000);
        obs.mode = Some(SelfHealMode::FullAuto);
        obs.dns_bootstrap_broken = true;

        let d1 = plan_self_heal_actions(&obs, &mut budget);
        assert!(matches!(
            d1.first().map(|d| &d.action),
            Some(SelfHealAction::Fix { fix_id, level, .. })
            if fix_id == "fix_bootstrap_dns" && *level == "L4"
        ));
        assert!(d1[0].writes_flash);
        budget.record_outcome("sh:fix_bootstrap_dns", 1000, false);

        obs.now = 1031;
        let d2 = plan_self_heal_actions(&obs, &mut budget);
        assert!(matches!(
            d2.first().map(|d| &d.action),
            Some(SelfHealAction::Fix { fix_id, .. }) if fix_id == "fix_bootstrap_dns"
        ));
        budget.record_outcome("sh:fix_bootstrap_dns", 1031, false);

        // After 2 flash writes in 1h (MAX_FLASH_WRITES_1H), even past backoff it must stop.
        obs.now = 1200;
        assert!(plan_self_heal_actions(&obs, &mut budget).is_empty());
        assert!(budget.can_run("sh:flush_core_dns", 1200, false));
    }

    #[test]
    fn record_outcome_false_escalates_full_backoff_ladder_and_true_resets() {
        let mut budget = SelfHealBudget::default();
        let key = "sh:flush_core_dns";
        let mut now = 1000i64;
        for (idx, &expected_wait) in BACKOFF_LADDER_SECS.iter().enumerate() {
            budget.record_attempt(key, now, false);
            budget.record_outcome(key, now, false);
            let b = budget.backoffs.get(key).expect("backoff entry exists");
            assert_eq!(b.consecutive_failures, (idx + 1) as u32);
            assert_eq!(b.next_allowed_ts, now + expected_wait);
            assert!(!budget.can_run(key, now + expected_wait - 1, false));
            assert!(budget.can_run(key, now + expected_wait, false));
            now += expected_wait;
        }
        // Further failure stays capped at 900s.
        budget.record_attempt(key, now, false);
        budget.record_outcome(key, now, false);
        let capped = budget.backoffs.get(key).expect("backoff entry exists");
        assert_eq!(capped.consecutive_failures, 5);
        assert_eq!(capped.next_allowed_ts, now + 900);

        // Only true outcome resets failure count and returns to base cooldown.
        budget.record_outcome(key, now + 900, true);
        let reset = budget.backoffs.get(key).expect("backoff entry exists");
        assert_eq!(reset.consecutive_failures, 0);
        assert_eq!(reset.next_allowed_ts, now + 900 + BACKOFF_LADDER_SECS[0]);
    }

    #[test]
    fn prune_uses_strict_600s_window() {
        let mut budget = SelfHealBudget::default();
        budget.actions_10m.push(1000);
        budget.flash_writes_1h.push(1000);

        budget.prune(1599);
        assert_eq!(budget.actions_10m.len(), 1);
        budget.prune(1600);
        assert!(
            budget.actions_10m.is_empty(),
            "action exactly 600s old must be pruned (< 600 window)"
        );

        budget.prune(4599);
        assert_eq!(budget.flash_writes_1h.len(), 1);
        budget.prune(4600);
        assert!(
            budget.flash_writes_1h.is_empty(),
            "flash write exactly 3600s old must be pruned (< 3600 window)"
        );
    }

    #[test]
    fn proxy_health_cooldown_does_not_immediately_escalate_to_restart_core() {
        let mut budget = SelfHealBudget::default();
        let mut obs = healthy_obs(1000);
        obs.proxy_health_failed = true;

        // First failure dispatches reset_outbound_pool (L1)
        let d1 = plan_self_heal_actions(&obs, &mut budget);
        assert_eq!(d1.len(), 1);
        assert!(matches!(
            &d1[0].action,
            SelfHealAction::Fix { fix_id, level, .. }
            if fix_id == "reset_outbound_pool" && *level == "L1"
        ));
        budget.record_outcome("sh:reset_outbound_pool", 1000, false);

        // Next tick while reset_outbound_pool is in backoff (1 failure < 2) must NOT escalate to restart_core
        obs.now = 1020;
        let d2 = plan_self_heal_actions(&obs, &mut budget);
        assert!(
            d2.is_empty(),
            "must not escalate to restart_core on first reset_outbound_pool cooldown: {d2:?}"
        );

        // After 2 failed reset_outbound_pool attempts, escalation to restart_core (L3) is allowed
        budget.record_outcome("sh:reset_outbound_pool", 1035, false);
        obs.now = 1040;
        let d3 = plan_self_heal_actions(&obs, &mut budget);
        assert!(matches!(
            d3.first().map(|d| &d.action),
            Some(SelfHealAction::Fix { fix_id, level, .. })
            if fix_id == "restart_core" && *level == "L3"
        ));
    }

    #[test]
    fn critical_core_memory_pressure_triggers_trim_core_memory() {
        let mut budget = SelfHealBudget::default();
        let mut obs = healthy_obs(1000);
        obs.core_memory_pressure_critical = true;
        let decisions = plan_self_heal_actions(&obs, &mut budget);
        assert!(decisions.iter().any(|d| matches!(
            &d.action,
            SelfHealAction::Fix { fix_id, level, .. }
            if fix_id == "trim_core_memory" && *level == "L1"
        )));
    }
}
