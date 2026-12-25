use super::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventRecord {
    pub timestamp: i64,
    #[serde(default)]
    pub seq: u64,
    pub level: String,
    pub subsystem: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HoneypotHit {
    pub timestamp: i64,
    pub ip: String,
    pub path: String,
    pub reason: String,
    pub banned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobRecord {
    pub id: String,
    pub kind: String,
    pub status: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub progress_pct: u8,
    pub logs: Vec<String>,
    pub result: Value,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ThroughputSample {
    pub ts: i64,
    pub rx_bps: u64,
    pub tx_bps: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OutboundHealthEntry {
    pub tag: String,
    pub kind: String,
    pub dial_ok: u64,
    pub dial_fail: u64,
    pub ewma_handshake_ms: u64,
    pub last_err_class: String,
    pub last_err_detail: String,
    #[serde(default)]
    pub wg_up: Option<bool>,
    #[serde(default)]
    pub wg_last_handshake_age_secs: Option<u64>,
    #[serde(default)]
    pub selected: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct OutboundDialDelta {
    pub prev_ok: u64,
    pub prev_fail: u64,
    pub dial_ok_delta: u64,
    pub dial_fail_delta: u64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct GroupSelectionHistory {
    pub last_selected: String,
    pub switch_timestamps: Vec<i64>,
    pub recent_targets: Vec<String>,
    pub last_seen_ts: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BlackboxSummary {
    pub id: String,
    pub timestamp: i64,
    pub reason: String,
    pub file_size_bytes: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IncidentRecord {
    pub id: String,
    pub timestamp: i64,
    pub subsystem: String,
    pub root_cause: String,
    pub fix_id: String,
    pub before_ok: bool,
    pub after_ok: bool,
    pub rolled_back: bool,
    pub outcome: String,
    pub detail: String,
    #[serde(default)]
    pub trigger: String,
    #[serde(default)]
    pub before_findings: usize,
    #[serde(default)]
    pub after_findings: usize,
    #[serde(default)]
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct LiveTelemetry {
    pub core_running: bool,
    pub core_pid: Option<u32>,
    pub core_identity: Option<ProcessIdentity>,
    pub core_version: String,
    #[serde(default)]
    pub core_edition: String,
    pub core_uptime_secs: u64,
    pub core_rss_bytes: u64,
    pub total_up_bps: u64,
    pub total_down_bps: u64,
    pub total_up_bytes: u64,
    pub total_down_bytes: u64,
    pub active_connections: usize,
    pub nft_table_active: bool,
    pub dns_healthy: bool,
    pub wan_healthy: bool,
    pub lkg_observing: bool,
    pub lkg_remaining_secs: u64,
    #[serde(default)]
    pub active_revision_id: String,
    #[serde(default)]
    pub last_auto_rollback_reason: String,
    #[serde(default)]
    pub last_auto_rollback_ts: i64,
    pub lan_devices: Vec<LanDevice>,
    /// Node tag -> latest RTT latency in ms (bounded to `MAX_NODE_LATENCIES`).
    pub node_latencies_ms: HashMap<String, u32>,
    /// Fixed ring of last 60 throughput points `(timestamp_sec, up_bps, down_bps)`.
    pub throughput_history: Vec<(i64, u64, u64)>,
    /// Fixed ring of last 60 throughput points `{ ts, rx_bps, tx_bps }` for UI chart.
    pub throughput: Vec<ThroughputSample>,
    /// Bounded recent core log lines (max `MAX_RECENT_LOGS`).
    pub recent_logs: Vec<String>,
    /// Bounded redacted event journal (max `MAX_EVENTS_RING`).
    pub events: Vec<EventRecord>,
    /// Monotonically increasing sequence counter for emitted events.
    #[serde(skip)]
    pub next_event_seq: u64,
    /// Bounded background jobs (max `MAX_JOBS`).
    pub jobs: Vec<JobRecord>,
    /// Bounded honeypot hits (max `MAX_HONEYPOT_HITS`).
    pub honeypot_hits: Vec<HoneypotHit>,
    /// Bounded IP -> `(strike_count, ban_until_unix_sec)` (max `MAX_HONEYPOT_STRIKES`).
    #[serde(skip)]
    pub honeypot_ip_strikes: HashMap<String, (u32, i64)>,
    pub core_pressure_level: String,
    pub core_fd_open: u64,
    pub core_fd_limit: u64,
    pub core_reload_count: u64,
    pub core_pool_purges: u64,
    pub core_inbound_cap_drops: u64,
    pub fakeip_v4_used: u64,
    pub fakeip_v4_cap: u64,
    pub fakeip_evictions: u64,
    pub udp_nat_active: u64,
    pub udp_nat_evictions: u64,
    pub dns_cache_entries: u64,
    pub dns_cache_hits: u64,
    pub dns_cache_misses: u64,
    pub dns_upstream_errors: u64,
    pub desired_config_digest: String,
    pub applied_config_digest: String,
    pub config_drift: bool,
    #[serde(default)]
    pub safe_minimal_active: bool,
    pub core_binary_ok: bool,
    pub core_binary_error: String,
    pub wan_probe_ms: u64,
    pub dns_probe_ms: u64,
    pub wan_fail_streak: u32,
    pub dns_fail_streak: u32,
    pub core_fail_streak: u32,
    pub watchdog_state: String,
    pub watchdog_last_action: String,
    pub watchdog_last_action_ts: i64,
    pub watchdog_restarts_10m: u32,
    pub outbound_health: Vec<OutboundHealthEntry>,
    /// Always-on bounded per-outbound recent dial deltas (independent of `service_health_mode`).
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub outbound_deltas: HashMap<String, OutboundDialDelta>,
    /// Bounded rolling 10-minute `selected` transition tracker per outbound group.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub group_selection_history: HashMap<String, GroupSelectionHistory>,
    /// Last core identity observed by outbound delta/flap tracking to detect counter resets.
    #[serde(skip)]
    pub last_outbound_poll_core_pid: Option<u32>,
    #[serde(skip)]
    pub last_outbound_poll_uptime_secs: u64,
    pub anomalies_count: usize,
    pub recent_flight_failures: usize,
    pub blackboxes: Vec<BlackboxSummary>,
    pub incidents: Vec<IncidentRecord>,
    #[serde(default)]
    pub last_store_recovery_warning: Option<String>,
    #[serde(default)]
    pub emergency_bypass_active: bool,
    #[serde(default)]
    pub emergency_bypass_since: i64,
    #[serde(default)]
    pub emergency_bypass_reason: String,
    #[serde(default)]
    pub core_unresponsive_streak: u32,
    #[serde(default)]
    pub self_heal_last_tick: i64,
    #[serde(default)]
    pub self_heal_flash_writes_1h: u32,
    #[serde(default)]
    pub self_heal_actions_10m: u32,
    #[cfg(feature = "monitoring-full")]
    #[serde(default)]
    pub service_health: crate::service_health::ServiceHealthSummary,
    #[cfg(feature = "monitoring-full")]
    #[serde(default)]
    pub adaptive_probe_stats: crate::adaptive_probes::AdaptiveProbeStats,
}

impl LiveTelemetry {
    pub fn push_event(&mut self, level: &str, subsystem: &str, message: &str) {
        if self.events.len() >= MAX_EVENTS_RING {
            self.events.remove(0);
        }
        self.next_event_seq = self.next_event_seq.saturating_add(1);
        self.events.push(EventRecord {
            timestamp: unix_now_secs(),
            seq: self.next_event_seq,
            level: level.to_string(),
            subsystem: subsystem.to_string(),
            message: crypto_gen::redact_string(message),
        });
    }

    pub fn push_log(&mut self, line: &str) {
        if self.recent_logs.len() >= MAX_RECENT_LOGS {
            self.recent_logs.remove(0);
        }
        self.recent_logs.push(crypto_gen::redact_string(line));
    }

    pub fn start_job(&mut self, kind: &str, initial_msg: &str) -> String {
        if self.jobs.len() >= MAX_JOBS {
            self.jobs.remove(0);
        }
        let now = unix_now_secs();
        let id = format!("job-{now}-{}", crypto_gen::generate_hex(3));
        self.jobs.push(JobRecord {
            id: id.clone(),
            kind: kind.to_string(),
            status: "running".to_string(),
            created_at: now,
            updated_at: now,
            progress_pct: 10,
            logs: vec![initial_msg.to_string()],
            result: json!({}),
        });
        id
    }

    pub fn complete_job(&mut self, id: &str, ok: bool, msg: &str, result: Value) {
        let now = unix_now_secs();
        if let Some(j) = self.jobs.iter_mut().find(|j| j.id == id) {
            j.status = if ok {
                "completed".to_string()
            } else {
                "failed".to_string()
            };
            j.updated_at = now;
            j.progress_pct = 100;
            j.logs.push(msg.to_string());
            j.result = result;
        }
    }

    pub fn record_honeypot_hit(&mut self, ip: &str, path: &str, reason: &str) {
        let now = unix_now_secs();
        let is_loopback = ip == "127.0.0.1" || ip == "::1" || ip == "localhost" || ip == "unknown";

        // Evict expired strikes first and enforce hard capacity cap (`MAX_HONEYPOT_STRIKES`).
        if self.honeypot_ip_strikes.len() >= MAX_HONEYPOT_STRIKES {
            self.honeypot_ip_strikes
                .retain(|_, (_, until)| *until > now);
            if self.honeypot_ip_strikes.len() >= MAX_HONEYPOT_STRIKES
                && let Some(oldest_ip) = self
                    .honeypot_ip_strikes
                    .iter()
                    .min_by_key(|(_, (_, until))| *until)
                    .map(|(k, _)| k.clone())
            {
                self.honeypot_ip_strikes.remove(&oldest_ip);
            }
        }

        let entry = self
            .honeypot_ip_strikes
            .entry(ip.to_string())
            .or_insert((0, 0));
        entry.0 = entry.0.saturating_add(1);
        let banned = if !is_loopback && entry.0 >= 5 {
            entry.1 = now + 900;
            true
        } else {
            entry.1 > now
        };

        if self.honeypot_hits.len() >= MAX_HONEYPOT_HITS {
            self.honeypot_hits.remove(0);
        }
        self.honeypot_hits.push(HoneypotHit {
            timestamp: now,
            ip: ip.to_string(),
            path: path.to_string(),
            reason: reason.to_string(),
            banned,
        });
    }

    /// Update always-on per-outbound dial counter deltas and per-group `selected`
    /// transition history from a `/tachyon/health` snapshot.
    pub fn record_outbound_poll_at(
        &mut self,
        entries: &[OutboundHealthEntry],
        has_health_snapshot: bool,
        core_alive: bool,
        core_pid: Option<u32>,
        core_uptime_secs: u64,
        now: i64,
    ) {
        let pid_changed = match (self.last_outbound_poll_core_pid, core_pid) {
            (Some(prev), Some(curr)) => prev != curr,
            (Some(_), None) => true,
            _ => false,
        };
        let uptime_regressed = core_uptime_secs < self.last_outbound_poll_uptime_secs;
        if !core_alive || pid_changed || uptime_regressed {
            self.outbound_deltas.clear();
            self.group_selection_history.clear();
        }
        self.last_outbound_poll_core_pid = if core_alive { core_pid } else { None };
        self.last_outbound_poll_uptime_secs = if core_alive { core_uptime_secs } else { 0 };

        if !core_alive || !has_health_snapshot {
            return;
        }

        let active_tags: HashSet<&str> = entries
            .iter()
            .map(|e| e.tag.trim())
            .filter(|t| !t.is_empty())
            .collect();
        self.outbound_deltas
            .retain(|tag, _| active_tags.contains(tag.as_str()));

        for o in entries {
            let tag = o.tag.trim();
            if tag.is_empty() {
                continue;
            }
            if let Some(delta) = self.outbound_deltas.get_mut(tag) {
                if delta.updated_at > 0
                    && now.saturating_sub(delta.updated_at) > OUTBOUND_DELTA_TTL_SECS
                {
                    delta.dial_ok_delta = 0;
                    delta.dial_fail_delta = 0;
                }
                if o.dial_ok < delta.prev_ok || o.dial_fail < delta.prev_fail {
                    // Counter reset (e.g. core restart without PID change): re-seed baseline cleanly.
                    delta.prev_ok = o.dial_ok;
                    delta.prev_fail = o.dial_fail;
                    delta.dial_ok_delta = 0;
                    delta.dial_fail_delta = 0;
                    delta.updated_at = now;
                    continue;
                }
                let inc_ok = o.dial_ok - delta.prev_ok;
                let inc_fail = o.dial_fail - delta.prev_fail;
                delta.prev_ok = o.dial_ok;
                delta.prev_fail = o.dial_fail;
                if inc_ok > 0 || inc_fail > 0 {
                    if inc_fail > 0 {
                        if delta.dial_fail_delta == 0 {
                            // Start a fresh failure burst window so earlier healthy dials do not mask a sudden outage.
                            delta.dial_ok_delta = inc_ok;
                            delta.dial_fail_delta = inc_fail;
                        } else {
                            delta.dial_ok_delta = delta.dial_ok_delta.saturating_add(inc_ok);
                            delta.dial_fail_delta = delta.dial_fail_delta.saturating_add(inc_fail);
                        }
                    } else {
                        delta.dial_ok_delta = delta.dial_ok_delta.saturating_add(inc_ok);
                        if delta.dial_fail_delta == 0 || delta.dial_ok_delta > delta.dial_fail_delta
                        {
                            delta.dial_ok_delta = inc_ok;
                            delta.dial_fail_delta = 0;
                        }
                    }
                    delta.updated_at = now;
                }
            } else {
                if self.outbound_deltas.len() >= MAX_OUTBOUND_DELTA_ENTRIES
                    && let Some(evict_key) = self
                        .outbound_deltas
                        .iter()
                        .min_by_key(|(_, d)| d.updated_at)
                        .map(|(k, _)| k.clone())
                {
                    self.outbound_deltas.remove(&evict_key);
                }
                self.outbound_deltas.insert(
                    tag.to_string(),
                    OutboundDialDelta {
                        prev_ok: o.dial_ok,
                        prev_fail: o.dial_fail,
                        dial_ok_delta: 0,
                        dial_fail_delta: 0,
                        updated_at: now,
                    },
                );
            }
        }

        let active_groups: HashSet<&str> = entries
            .iter()
            .filter_map(|e| {
                let tag = e.tag.trim();
                let sel = e.selected.as_deref().map(str::trim).unwrap_or("");
                (!tag.is_empty() && !sel.is_empty()).then_some(tag)
            })
            .collect();
        self.group_selection_history
            .retain(|group, _| active_groups.contains(group.as_str()));

        for o in entries {
            let group = o.tag.trim();
            let sel = o.selected.as_deref().map(str::trim).unwrap_or("");
            if group.is_empty() || sel.is_empty() {
                continue;
            }
            if let Some(hist) = self.group_selection_history.get_mut(group) {
                hist.switch_timestamps.retain(|&ts| {
                    ts <= now.saturating_add(60) && now.saturating_sub(ts) <= GROUP_FLAP_WINDOW_SECS
                });
                if hist.last_selected.is_empty() {
                    hist.last_selected = sel.to_string();
                    hist.last_seen_ts = now;
                } else if hist.last_selected != sel {
                    if hist.recent_targets.is_empty() {
                        hist.recent_targets.push(hist.last_selected.clone());
                    }
                    if hist.recent_targets.len() >= MAX_GROUP_FLAP_RECENT_TARGETS {
                        let excess = hist.recent_targets.len() + 1 - MAX_GROUP_FLAP_RECENT_TARGETS;
                        hist.recent_targets.drain(..excess);
                    }
                    hist.recent_targets.push(sel.to_string());
                    if hist.switch_timestamps.len() >= MAX_GROUP_FLAP_EVENTS_PER_GROUP {
                        let excess =
                            hist.switch_timestamps.len() + 1 - MAX_GROUP_FLAP_EVENTS_PER_GROUP;
                        hist.switch_timestamps.drain(..excess);
                    }
                    hist.switch_timestamps.push(now);
                    hist.last_selected = sel.to_string();
                    hist.last_seen_ts = now;
                } else {
                    hist.last_seen_ts = now;
                }
            } else {
                if self.group_selection_history.len() >= MAX_GROUP_FLAP_GROUPS
                    && let Some(evict_key) = self
                        .group_selection_history
                        .iter()
                        .min_by_key(|(_, h)| (h.switch_timestamps.len(), h.last_seen_ts))
                        .map(|(k, _)| k.clone())
                {
                    self.group_selection_history.remove(&evict_key);
                }
                self.group_selection_history.insert(
                    group.to_string(),
                    GroupSelectionHistory {
                        last_selected: sel.to_string(),
                        switch_timestamps: Vec::new(),
                        recent_targets: Vec::new(),
                        last_seen_ts: now,
                    },
                );
            }
        }
    }
}
