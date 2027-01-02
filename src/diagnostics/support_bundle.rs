use super::doctor::*;
use super::*;

#[cfg(not(feature = "server-inbounds"))]
pub(super) fn build_effective_inbounds_summary(_store: &RouterStoreData) -> Vec<Value> {
    Vec::new()
}

#[cfg(feature = "server-inbounds")]
pub(super) fn build_effective_inbounds_summary(store: &RouterStoreData) -> Vec<Value> {
    let mut out = Vec::new();
    for srv in store.servers.iter().filter(|s| s.enabled) {
        let mut effective_listeners = Vec::new();
        if srv.protocol == "json_inbound" && !srv.inbound_json.trim().is_empty() {
            if let Ok(parsed) = serde_json::from_str::<Value>(&srv.inbound_json) {
                let items: Vec<&Value> = match &parsed {
                    Value::Array(arr) => arr.iter().collect(),
                    Value::Object(_) => vec![&parsed],
                    _ => Vec::new(),
                };
                for item in items {
                    let Some(obj) = item.as_object() else {
                        continue;
                    };
                    let has_tls = obj
                        .get("tls")
                        .and_then(|t| t.get("enabled"))
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    effective_listeners.push(json!({
                        "tag": obj.get("tag").and_then(Value::as_str).unwrap_or(""),
                        "type": obj.get("type").and_then(Value::as_str).unwrap_or("json_inbound"),
                        "listen": obj.get("listen").and_then(Value::as_str).unwrap_or(""),
                        "listen_port": obj.get("listen_port").and_then(Value::as_u64).unwrap_or(0),
                        "has_tls": has_tls,
                    }));
                }
            }
        } else {
            effective_listeners.push(json!({
                "tag": format!("srv-{}", srv.id),
                "type": srv.protocol,
                "listen": srv.listen,
                "listen_port": srv.listen_port,
                "has_tls": !srv.security.is_empty() && srv.security != "none",
            }));
        }
        let tags: Vec<String> = effective_listeners
            .iter()
            .filter_map(|v| v.get("tag").and_then(Value::as_str))
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        let effective_public_port = if srv.public_port > 0 {
            srv.public_port
        } else {
            srv.listen_port
        };
        out.push(json!({
            "id": srv.id,
            "label": srv.label,
            "protocol": srv.protocol,
            "listen_port": srv.listen_port,
            "public_port": srv.public_port,
            "effective_public_port": effective_public_port,
            "open_firewall_port": srv.open_firewall_port,
            "behind_reverse_proxy": srv.behind_reverse_proxy,
            "effective_tags": tags,
            "effective_listeners": effective_listeners,
            "isolate_lan_for_users": srv.isolate_lan_for_users,
            "routing_mode": srv.routing_mode,
            "routing_section": srv.routing_section,
            "clients_managed": srv.clients_managed,
            "clients_count": srv.clients.len(),
        }));
    }
    out
}

#[inline(never)]
pub(super) async fn assemble_support_bundle(state: &Arc<AppState>, doctor: DoctorReport) -> Value {
    let (mut raw_store, effective_inbounds) = {
        let d = state.data.read().await;
        (
            crate::store::to_json_value_via_compact(&*d).unwrap_or_else(|_| json!({})),
            build_effective_inbounds_summary(&d),
        )
    };
    if let Some(sources) = raw_store
        .get_mut("outbound_sources")
        .and_then(Value::as_array_mut)
    {
        for src in sources {
            if let Some(obj) = src.as_object_mut()
                && let Some(nodes) = obj.remove("cached_nodes")
                && let Some(arr) = nodes.as_array()
            {
                obj.insert("cached_nodes_count".to_string(), json!(arr.len()));
            }
        }
    }
    let redacted_store = crypto_gen::redact_json_value(&raw_store);
    let sys = sys_info::collect_host_info();
    #[cfg(feature = "warp-auto")]
    let warp_auto_status = Box::pin(crate::warp_auto::get_public_status(state, None)).await;
    #[cfg(not(feature = "warp-auto"))]
    let warp_auto_status = Value::Null;
    let live = state.live.read().await;

    let mut bundle = json!({
        "bundle_version": crate::store::TACHYON_VERSION,
        "generated_at": unix_now_secs(),
        "system": sys,
        "doctor": doctor,
        "effective_inbounds": effective_inbounds,
        "telemetry": {
            "core_running": live.core_running,
            "core_pid": live.core_pid,
            "core_version": live.core_version,
            "core_uptime_secs": live.core_uptime_secs,
            "core_rss_bytes": live.core_rss_bytes,
            "active_connections": live.active_connections,
            "nft_table_active": live.nft_table_active,
            "events": live.events,
            "recent_logs": live.recent_logs,
        },
        "config_redacted": redacted_store,
    });
    if !warp_auto_status.is_null()
        && let Some(obj) = bundle.as_object_mut()
    {
        obj.insert("warp_auto".to_string(), warp_auto_status);
    }
    crypto_gen::redact_json_value(&bundle)
}

/// Assemble a Support Bundle querying live `tachyon-core` state via `CoreManager`.
#[inline(never)]
#[cfg_attr(not(feature = "mcp"), allow(dead_code))]
pub async fn build_support_bundle_with_core(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
) -> Value {
    let doctor = Box::pin(run_local_doctor_with_core(state, core)).await;
    Box::pin(assemble_support_bundle(state, doctor)).await
}

/// Assemble a complete YAML bug report with all private credentials, subscriptions, keys,
/// tokens, UUIDs, MACs, and private endpoints masked with `***`.
pub async fn build_bugreport_yaml(state: &Arc<AppState>, core: &Arc<CoreManager>) -> String {
    let doctor = Box::pin(run_local_doctor_with_core(state, core)).await;
    let (
        mut raw_store,
        effective_inbounds,
        active_cfg_path,
        routing_profile_mode,
        active_routing_profile,
    ) = {
        let d = state.data.read().await;
        (
            crate::store::to_json_value_via_compact(&*d).unwrap_or_else(|_| json!({})),
            build_effective_inbounds_summary(&d),
            CoreManager::effective_core_config_path_for(state, &d.settings),
            d.settings.routing_profile_mode.clone(),
            d.settings.active_routing_profile.clone(),
        )
    };
    if let Some(sources) = raw_store
        .get_mut("outbound_sources")
        .and_then(Value::as_array_mut)
    {
        for src in sources {
            if let Some(obj) = src.as_object_mut()
                && let Some(nodes) = obj.remove("cached_nodes")
                && let Some(arr) = nodes.as_array()
            {
                let mut by_protocol: std::collections::BTreeMap<String, usize> =
                    std::collections::BTreeMap::new();
                for n in arr {
                    let proto = n
                        .get("protocol")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("unknown");
                    *by_protocol.entry(proto.to_string()).or_insert(0) += 1;
                }
                obj.insert("cached_nodes_count".to_string(), json!(arr.len()));
                obj.insert("cached_nodes_by_protocol".to_string(), json!(by_protocol));
            }
        }
    }

    let data_plane = std::fs::read_to_string(&active_cfg_path)
        .ok()
        .and_then(|raw| crate::yaml_codec::parse_json_or_yaml(&raw))
        .map(|parsed| {
            let dp = crate::yaml_codec::extract_data_plane_sections(&parsed);
            if dp.is_empty() {
                parsed
            } else {
                Value::Object(dp)
            }
        })
        .unwrap_or(Value::Null);

    let sys = sys_info::collect_host_info();
    #[cfg(feature = "warp-auto")]
    let warp_auto_status = Box::pin(crate::warp_auto::get_public_status(state, None)).await;
    #[cfg(not(feature = "warp-auto"))]
    let warp_auto_status = Value::Null;

    let (
        core_running,
        core_pid,
        core_version,
        core_uptime_secs,
        core_rss_bytes,
        active_connections,
        nft_table_active,
        safe_minimal_active,
        events,
        recent_logs,
    ) = {
        let live = state.live.read().await;
        (
            live.core_running,
            live.core_pid,
            live.core_version.clone(),
            live.core_uptime_secs,
            live.core_rss_bytes,
            live.active_connections,
            live.nft_table_active,
            live.safe_minimal_active,
            live.events.clone(),
            live.recent_logs.clone(),
        )
    };

    const BUGREPORT_LOG_TAIL_BYTES: u64 = 64 * 1024;
    let core_log_path = crate::ubus_bridge::core_log_file_path(state);
    let core_log_tail = crate::ubus_bridge::read_log_tail(&core_log_path, BUGREPORT_LOG_TAIL_BYTES);
    let daemon_log_path = crate::ubus_bridge::panel_log_file_path();
    let daemon_log_tail =
        crate::ubus_bridge::read_log_tail(&daemon_log_path, BUGREPORT_LOG_TAIL_BYTES);
    let syslog_lines = crate::ubus_bridge::read_syslog_tachyon_lines().await;

    let mut report = json!({
        "meta": {
            "schema": "tachyon-bugreport/v1",
            "generated_at": unix_now_secs(),
            "tachyon_version": crate::store::TACHYON_VERSION,
            "edition": if cfg!(feature = "full") { "full" } else { "light" },
            "platform": match crate::platform::detect_platform() {
                crate::platform::PlatformKind::OpenWrt => "OpenWrt",
                crate::platform::PlatformKind::KeeneticEntware => "KeeneticEntware",
                crate::platform::PlatformKind::MerlinEntware => "MerlinEntware",
                crate::platform::PlatformKind::PadavanEntware => "PadavanEntware",
                crate::platform::PlatformKind::GenericEntware => "GenericEntware",
            },
            "firewall_backend": match crate::platform::firewall_kind() {
                crate::platform::FirewallKind::Nftables => "Nftables",
                crate::platform::FirewallKind::Iptables => "Iptables",
            },
            "core_version": core_version,
        },
        "system": sys,
        "doctor": doctor,
        "telemetry": {
            "core_running": core_running,
            "core_pid": core_pid,
            "core_version": core_version,
            "core_uptime_secs": core_uptime_secs,
            "core_rss_bytes": core_rss_bytes,
            "active_connections": active_connections,
            "nft_table_active": nft_table_active,
            "safe_minimal_active": safe_minimal_active,
            "routing_profile": {
                "mode": routing_profile_mode,
                "active": active_routing_profile,
            },
            "events": events,
        },
        "effective_inbounds": effective_inbounds,
        "config": {
            "active_tachyon_yaml_path": active_cfg_path.display().to_string(),
            "control_plane": raw_store,
            "data_plane": data_plane,
        },
        "logs": {
            "tachyon_daemon_path": daemon_log_path.display().to_string(),
            "tachyon_daemon": daemon_log_tail,
            "syslog_tachyon": syslog_lines,
            "tachyon_core_path": core_log_path.display().to_string(),
            "tachyon_core": core_log_tail,
            "recent_core_output": recent_logs,
        },
    });
    if !warp_auto_status.is_null()
        && let Some(obj) = report.as_object_mut()
    {
        obj.insert("warp_auto".to_string(), warp_auto_status);
    }

    scrub_bugreport_private_fields(&mut report);
    let masked = crypto_gen::redact_json_value_stars(&report);
    drop(report);
    let yaml_body = crate::yaml_codec::to_yaml_string(&masked);
    drop(masked);
    const HEADER: &str = "# Tachyon Bug Report (YAML) - private data masked with ***\n";
    let mut out = String::with_capacity(HEADER.len() + yaml_body.len());
    out.push_str(HEADER);
    out.push_str(&yaml_body);
    out
}

fn is_sensitive_source_id(raw: &str) -> bool {
    let t = raw.trim().to_ascii_lowercase();
    t.starts_with("http") || (t.len() >= 24 && t.contains('_'))
}

fn scrub_bootstrap_dsl_rule(raw: &str) -> String {
    if !raw.contains("dns-bootstrap") {
        return raw.to_string();
    }
    let Some((lhs, rhs)) = raw.split_once("->") else {
        return raw.to_string();
    };
    let mut parts = Vec::new();
    for seg in lhs.split_whitespace() {
        if let Some((k, vals)) = seg.split_once(':')
            && matches!(k, "domain" | "domain_suffix" | "domain_keyword")
        {
            let masked_vals: Vec<&str> = vals
                .split(',')
                .map(|v| {
                    let vt = v.trim();
                    if vt.is_empty() || vt == "***" {
                        vt
                    } else {
                        "***"
                    }
                })
                .collect();
            parts.push(format!("{k}:{}", masked_vals.join(",")));
        } else {
            parts.push(seg.to_string());
        }
    }
    format!("{} -> {}", parts.join(" "), rhs.trim())
}

pub(crate) fn scrub_bugreport_private_fields(report: &mut Value) {
    if let Some(rules) = report
        .pointer_mut("/config/data_plane/dns/rules")
        .and_then(Value::as_array_mut)
    {
        for rule in rules.iter_mut() {
            match rule {
                Value::String(s) if s.contains("dns-bootstrap") => {
                    *s = scrub_bootstrap_dsl_rule(s);
                }
                Value::Object(obj) => {
                    let targets_bootstrap = obj
                        .get("server")
                        .or_else(|| obj.get("outbound"))
                        .and_then(Value::as_str)
                        == Some("dns-bootstrap");
                    if !targets_bootstrap {
                        continue;
                    }
                    for key in ["domain", "domain_suffix", "domain_keyword"] {
                        if let Some(val) = obj.get_mut(key) {
                            match val {
                                Value::Array(arr) => {
                                    for item in arr.iter_mut() {
                                        if item.as_str().is_some_and(|s| !s.is_empty()) {
                                            *item = json!("***");
                                        }
                                    }
                                }
                                Value::String(s) if !s.is_empty() => *s = "***".to_string(),
                                _ => {}
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    if let Some(sources) = report
        .pointer_mut("/config/control_plane/outbound_sources")
        .and_then(Value::as_array_mut)
    {
        let mut sensitive_ids = std::collections::HashSet::new();
        for src in sources.iter() {
            if let Some(id) = src.get("id").and_then(Value::as_str)
                && is_sensitive_source_id(id)
            {
                sensitive_ids.insert(id.to_string());
            }
        }
        for src in sources.iter_mut() {
            if let Some(obj) = src.as_object_mut() {
                if let Some(id) = obj.get("id").and_then(Value::as_str)
                    && sensitive_ids.contains(id)
                {
                    obj.insert("id".to_string(), json!("***"));
                }
                if let Some(arr) = obj
                    .get_mut("merged_subscription_ids")
                    .and_then(Value::as_array_mut)
                {
                    for item in arr.iter_mut() {
                        if let Some(s) = item.as_str()
                            && sensitive_ids.contains(s)
                        {
                            *item = json!("***");
                        }
                    }
                }
            }
        }
    }
}

pub async fn build_nodes_status_report(state: &Arc<AppState>, core: &Arc<CoreManager>) -> Value {
    let (store_snapshot, events, recent_logs, core_running) = {
        let d = state.data.read().await;
        let live = state.live.read().await;
        (
            d.clone(),
            live.events.clone(),
            live.recent_logs.clone(),
            live.core_running,
        )
    };
    let all_built = crate::config_gen::build_all_source_outbounds(&store_snapshot);
    let proxies_map = core
        .clash_request("GET", "/proxies", None)
        .await
        .ok()
        .and_then(|v| v.get("proxies").cloned())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    let flight_entries = core
        .clash_request("GET", "/tachyon/flight", None)
        .await
        .ok()
        .and_then(|v| {
            v.get("records")
                .or_else(|| v.get("failures"))
                .or_else(|| v.get("items"))
                .and_then(Value::as_array)
                .cloned()
        })
        .unwrap_or_default();

    let mut items = Vec::new();
    for src in store_snapshot.outbound_sources.iter().filter(|s| s.enabled) {
        let mut nodes_out = Vec::new();
        for (tag, _, visible) in all_built.get(&src.id).map(Vec::as_slice).unwrap_or(&[]) {
            let tag = tag.clone();
            if !*visible {
                continue;
            }
            let proxy_entry = proxies_map.get(&tag);
            let alive_opt = proxy_entry
                .and_then(|p| p.get("alive"))
                .and_then(Value::as_bool);
            let last_delay = proxy_entry
                .and_then(|p| p.get("history"))
                .and_then(Value::as_array)
                .and_then(|arr| arr.last())
                .and_then(|h| h.get("delay"))
                .and_then(Value::as_u64);
            let status = match alive_opt {
                Some(true) => "alive",
                Some(false) => "dead",
                None => "unknown",
            };

            let tag_lc = tag.to_ascii_lowercase();
            let src_lc = src.id.to_ascii_lowercase();
            let mut last_error: Option<String> = None;
            let mut last_error_ts: Option<u64> = None;
            for rec in flight_entries.iter().rev() {
                let rec_tag = rec
                    .get("outbound")
                    .or_else(|| rec.get("tag"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if rec_tag == tag
                    || (!src_lc.is_empty() && rec_tag.to_ascii_lowercase().contains(&src_lc))
                {
                    last_error = rec
                        .get("error")
                        .or_else(|| rec.get("reason"))
                        .or_else(|| rec.get("message"))
                        .and_then(Value::as_str)
                        .map(crypto_gen::redact_string);
                    last_error_ts = rec
                        .get("ts")
                        .or_else(|| rec.get("timestamp"))
                        .and_then(Value::as_u64);
                    if last_error.is_some() {
                        break;
                    }
                }
            }
            if last_error.is_none() {
                for ev in events.iter().rev() {
                    if (ev.level == "error" || ev.level == "warn")
                        && (ev.message.to_ascii_lowercase().contains(&tag_lc)
                            || ev.message.to_ascii_lowercase().contains(&src_lc))
                    {
                        last_error = Some(crypto_gen::redact_string(&ev.message));
                        last_error_ts = u64::try_from(ev.timestamp.max(0)).ok();
                        break;
                    }
                }
            }
            if last_error.is_none() {
                for line in recent_logs.iter().rev() {
                    let ll = line.to_ascii_lowercase();
                    if (ll.contains("error")
                        || ll.contains("fail")
                        || ll.contains("expired")
                        || ll.contains("tls"))
                        && (ll.contains(&tag_lc) || ll.contains(&src_lc))
                    {
                        last_error = Some(crypto_gen::redact_string(line));
                        break;
                    }
                }
            }

            nodes_out.push(json!({
                "tag": tag,
                "status": status,
                "delay_ms": last_delay,
                "last_error": last_error,
                "last_error_ts": last_error_ts,
            }));
        }
        items.push(json!({
            "source_id": src.id,
            "name": src.name,
            "source_type": src.source_type,
            "last_updated_unix": src.last_updated_unix,
            "nodes": nodes_out,
        }));
    }

    json!({
        "core_running": core_running,
        "generated_at": unix_now_secs(),
        "sources": items,
    })
}

pub(crate) async fn run_dns_selftest_against(
    addr: std::net::SocketAddr,
    seconds: u64,
    domain: &str,
    interval: Duration,
) -> Value {
    let target_domain = if domain.trim().is_empty() {
        "example.com"
    } else {
        domain.trim()
    };
    let steps = seconds.clamp(1, 120);
    let mut total = 0u64;
    let mut ok = 0u64;
    let mut errors = 0u64;
    let mut nxdomain = 0u64;
    let mut timeouts = 0u64;
    let mut latencies_ms: Vec<u64> = Vec::with_capacity(steps as usize);

    for i in 0..steps {
        total += 1;
        let t0 = std::time::Instant::now();
        let res = tokio::net::UdpSocket::bind("127.0.0.1:0").await;
        match res {
            Ok(sock) => {
                if let Some(pkt) = build_dns_query_packet(target_domain, 1) {
                    let send_ok =
                        tokio::time::timeout(Duration::from_millis(900), sock.send_to(&pkt, addr))
                            .await
                            .ok()
                            .and_then(|r| r.ok())
                            .is_some();
                    if send_ok {
                        let mut buf = [0u8; 512];
                        match tokio::time::timeout(
                            Duration::from_millis(900),
                            sock.recv_from(&mut buf),
                        )
                        .await
                        {
                            Ok(Ok((n, _))) if n >= 12 => {
                                let rcode = buf[3] & 0x0f;
                                let ms = t0.elapsed().as_millis() as u64;
                                latencies_ms.push(ms.max(1));
                                if rcode == 0 {
                                    ok += 1;
                                } else if rcode == 3 {
                                    nxdomain += 1;
                                    errors += 1;
                                } else {
                                    errors += 1;
                                }
                            }
                            Ok(_) => errors += 1,
                            Err(_) => {
                                timeouts += 1;
                                errors += 1;
                            }
                        }
                    } else {
                        errors += 1;
                    }
                } else {
                    errors += 1;
                }
            }
            Err(_) => errors += 1,
        }
        if i + 1 < steps && !interval.is_zero() {
            tokio::time::sleep(interval).await;
        }
    }

    let min_ms = latencies_ms.iter().copied().min();
    let max_ms = latencies_ms.iter().copied().max();
    let avg_ms = if latencies_ms.is_empty() {
        None
    } else {
        Some(latencies_ms.iter().sum::<u64>() / (latencies_ms.len() as u64))
    };

    json!({
        "resolver": addr.to_string(),
        "domain": target_domain,
        "seconds": steps,
        "total": total,
        "ok": ok,
        "errors": errors,
        "nxdomain": nxdomain,
        "timeouts": timeouts,
        "min_ms": min_ms,
        "avg_ms": avg_ms,
        "max_ms": max_ms,
    })
}

pub async fn run_dns_selftest(state: &Arc<AppState>, seconds: u64, domain: &str) -> Value {
    let (addr, pid_start) = {
        let d = state.data.read().await;
        let live = state.live.read().await;
        (local_dns_probe_addr(&d.settings), live.core_pid)
    };
    let mut result = run_dns_selftest_against(addr, seconds, domain, Duration::from_secs(1)).await;
    let (pid_end, https_dns_proxy_running) = {
        let live = state.live.read().await;
        let hdp = sys_info::find_running_process_by_name("https-dns-proxy").is_some();
        (live.core_pid, hdp)
    };
    let core_restarts = u64::from(pid_start != pid_end);
    if let Some(obj) = result.as_object_mut() {
        obj.insert("core_pid_start".into(), json!(pid_start));
        obj.insert("core_pid_end".into(), json!(pid_end));
        obj.insert("core_restarts".into(), json!(core_restarts));
        obj.insert(
            "https_dns_proxy_running".into(),
            json!(https_dns_proxy_running),
        );
    }
    result
}

pub async fn build_diag_report(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    redacted: bool,
) -> Value {
    let (raw_store, config_plan, platform_info) = {
        let d = state.data.read().await;
        (
            crate::store::to_json_value_via_compact(&*d).unwrap_or_else(|_| json!({})),
            crate::transaction::analyze_config_plan(&d),
            crate::ubus_bridge::build_platform_info_json(&d),
        )
    };
    let doctor = run_local_doctor_with_core(state, core).await;
    let nodes_status = build_nodes_status_report(state, core).await;
    let (
        core_running,
        core_pid,
        core_version,
        core_uptime_secs,
        core_rss_bytes,
        events,
        recent_logs,
    ) = {
        let live = state.live.read().await;
        (
            live.core_running,
            live.core_pid,
            live.core_version.clone(),
            live.core_uptime_secs,
            live.core_rss_bytes,
            live.events.clone(),
            live.recent_logs.clone(),
        )
    };

    let report = json!({
        "generated_at": unix_now_secs(),
        "redacted": redacted,
        "versions": {
            "tachyon": crate::store::TACHYON_VERSION,
            "tachyon_core": core_version,
        },
        "platform": platform_info,
        "config_plan": config_plan,
        "doctor": doctor,
        "nodes_status": nodes_status,
        "telemetry": {
            "core_running": core_running,
            "core_pid": core_pid,
            "core_uptime_secs": core_uptime_secs,
            "core_rss_bytes": core_rss_bytes,
            "events": events,
            "recent_logs": recent_logs,
        },
        "config": if redacted {
            crypto_gen::redact_json_value(&raw_store)
        } else {
            raw_store
        },
    });
    if redacted {
        crypto_gen::redact_json_value(&report)
    } else {
        report
    }
}

pub(super) fn skip_dns_name(buf: &[u8], mut pos: usize) -> Option<usize> {
    for _ in 0..128 {
        let &len = buf.get(pos)?;
        if len == 0 {
            return Some(pos + 1);
        }
        if (len & 0xC0) == 0xC0 {
            buf.get(pos + 1)?;
            return Some(pos + 2);
        }
        if (len & 0xC0) != 0 {
            return None;
        }
        pos = pos.checked_add(1 + (len as usize))?;
        if pos > buf.len() {
            return None;
        }
    }
    None
}

pub(super) fn ipv4_in_cidr(ip: std::net::Ipv4Addr, cidr: &str) -> bool {
    let trimmed = cidr.trim();
    if let Some((ip_part, prefix_part)) = trimmed.split_once('/')
        && let (Ok(net), Ok(prefix)) = (
            ip_part.trim().parse::<std::net::Ipv4Addr>(),
            prefix_part.trim().parse::<u32>(),
        )
        && prefix <= 32
    {
        let mask = if prefix == 0 {
            0u32
        } else {
            u32::MAX << (32 - prefix)
        };
        return (u32::from(ip) & mask) == (u32::from(net) & mask);
    }
    let o = ip.octets();
    o[0] == 198 && (o[1] == 18 || o[1] == 19)
}

pub(super) fn ipv6_in_cidr(ip: std::net::Ipv6Addr, cidr: &str) -> bool {
    if let Some((net, prefix)) = crate::store::parse_ipv6_cidr(cidr) {
        let mask = if prefix == 0 {
            0u128
        } else {
            u128::MAX << (128 - u32::from(prefix))
        };
        return (u128::from(ip) & mask) == (net & mask);
    }
    false
}

pub(crate) fn parse_dns_fakeip_response(
    buf: &[u8],
    expected_v4_cidr: &str,
    expected_v6_cidr: &str,
) -> (bool, String, u8) {
    if buf.len() < 12 {
        return (false, String::new(), 255);
    }
    let rcode = buf[3] & 0x0f;
    let qdcount = u16::from_be_bytes([buf[4], buf[5]]) as usize;
    let ancount = u16::from_be_bytes([buf[6], buf[7]]) as usize;
    if ancount == 0 {
        return (false, String::new(), rcode);
    }

    let mut pos = 12usize;
    for _ in 0..qdcount.min(32) {
        let Some(next) = skip_dns_name(buf, pos) else {
            return (false, String::new(), rcode);
        };
        let Some(after_q) = next.checked_add(4) else {
            return (false, String::new(), rcode);
        };
        if after_q > buf.len() {
            return (false, String::new(), rcode);
        }
        pos = after_q;
    }

    for _ in 0..ancount.min(32) {
        let Some(after_name) = skip_dns_name(buf, pos) else {
            return (false, String::new(), rcode);
        };
        let Some(hdr_end) = after_name.checked_add(10) else {
            return (false, String::new(), rcode);
        };
        let Some(hdr) = buf.get(after_name..hdr_end) else {
            return (false, String::new(), rcode);
        };
        let rtype = u16::from_be_bytes([hdr[0], hdr[1]]);
        let rdlength = u16::from_be_bytes([hdr[8], hdr[9]]) as usize;
        let Some(rdata_end) = hdr_end.checked_add(rdlength) else {
            return (false, String::new(), rcode);
        };
        let Some(rdata) = buf.get(hdr_end..rdata_end) else {
            return (false, String::new(), rcode);
        };
        if rtype == 1 && rdata.len() == 4 {
            let ip = std::net::Ipv4Addr::new(rdata[0], rdata[1], rdata[2], rdata[3]);
            return (ipv4_in_cidr(ip, expected_v4_cidr), ip.to_string(), rcode);
        }
        if rtype == 28 && rdata.len() == 16 {
            let mut octets = [0u8; 16];
            octets.copy_from_slice(rdata);
            let ip = std::net::Ipv6Addr::from(octets);
            return (ipv6_in_cidr(ip, expected_v6_cidr), ip.to_string(), rcode);
        }
        pos = rdata_end;
    }

    (false, String::new(), rcode)
}

#[cfg(test)]
pub(crate) fn parse_dns_a_response(buf: &[u8]) -> (bool, String) {
    let (ok, ip, _) =
        parse_dns_fakeip_response(buf, "198.18.0.0/15", crate::store::DEFAULT_FAKEIP_V6);
    (ok, ip)
}

pub(crate) fn build_dns_query_packet(domain: &str, qtype: u16) -> Option<Vec<u8>> {
    let clean = domain.trim().trim_end_matches('.');
    if clean.is_empty() || clean.len() > 253 {
        return None;
    }
    let mut pkt = Vec::with_capacity(clean.len() + 18);
    pkt.extend_from_slice(&[
        0x54, 0x43, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ]);
    for label in clean.split('.') {
        let bytes = label.as_bytes();
        if bytes.is_empty() || bytes.len() > 63 {
            return None;
        }
        pkt.push(bytes.len() as u8);
        pkt.extend_from_slice(bytes);
    }
    pkt.push(0x00);
    pkt.extend_from_slice(&qtype.to_be_bytes());
    pkt.extend_from_slice(&[0x00, 0x01]);
    Some(pkt)
}

pub(crate) fn local_dns_probe_addr_for(
    platform: crate::platform::PlatformKind,
    settings: &crate::store::GlobalSettings,
) -> std::net::SocketAddr {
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
        std::net::SocketAddr::from(([127, 0, 0, 1], port))
    } else {
        std::net::SocketAddr::from(([127, 0, 0, 42], 53))
    }
}

pub(crate) fn local_dns_probe_addr(
    settings: &crate::store::GlobalSettings,
) -> std::net::SocketAddr {
    local_dns_probe_addr_for(crate::platform::detect_platform(), settings)
}

pub(crate) const FAKEIP_PROBE_DOMAIN: &str = "probe.example.com";

pub(super) async fn send_dns_probe(addr: std::net::SocketAddr, qtype_low: u8) -> Option<Vec<u8>> {
    let sock = tokio::net::UdpSocket::bind("127.0.0.1:0").await.ok()?;
    let query = build_dns_query_packet(FAKEIP_PROBE_DOMAIN, u16::from(qtype_low))?;
    tokio::time::timeout(Duration::from_millis(800), sock.send_to(&query, addr))
        .await
        .ok()?
        .ok()?;
    let mut resp = [0u8; 512];
    let (n, _) = tokio::time::timeout(Duration::from_millis(800), sock.recv_from(&mut resp))
        .await
        .ok()?
        .ok()?;
    Some(resp[..n].to_vec())
}

/// Probe the local FakeIP DNS listener (`127.0.0.42:53` on OpenWrt or `127.0.0.1:<port>` on Entware)
/// with A and AAAA queries against configured FakeIP ranges.
/// Returns `(v4_ok, v4_ip, v6_ok, v6_ip, aaaa_suppressed_noerror)`.
pub async fn probe_local_fakeip_dns_at(
    dns_addr: std::net::SocketAddr,
    expected_v4_cidr: &str,
    expected_v6_cidr: &str,
    ipv6_active: bool,
) -> (bool, String, bool, String, bool) {
    let v4_cidr = if expected_v4_cidr.trim().is_empty() {
        "198.18.0.0/15"
    } else {
        expected_v4_cidr.trim()
    };
    let v6_cidr = if expected_v6_cidr.trim().is_empty() {
        crate::store::DEFAULT_FAKEIP_V6
    } else {
        expected_v6_cidr.trim()
    };

    let (v4_ok, v4_ip) = if let Some(resp) = send_dns_probe(dns_addr, 0x01).await {
        let (ok, ip, _) = parse_dns_fakeip_response(&resp, v4_cidr, v6_cidr);
        (ok, ip)
    } else {
        (false, String::new())
    };

    let (v6_ok, v6_ip, aaaa_suppressed) = if let Some(resp) = send_dns_probe(dns_addr, 0x1c).await {
        let (ok, ip, rcode) = parse_dns_fakeip_response(&resp, v4_cidr, v6_cidr);
        let suppressed = !ipv6_active && rcode == 0 && ip.is_empty();
        (ipv6_active && ok, ip, suppressed)
    } else {
        (false, String::new(), false)
    };

    (v4_ok, v4_ip, v6_ok, v6_ip, aaaa_suppressed)
}

pub(super) fn resolve_check_proxy_inbound_url(cfg_path: &str) -> Option<String> {
    let raw = std::fs::read_to_string(cfg_path).ok()?;
    let val: Value = parse_core_config_doc(&raw)?;
    let inbounds = val
        .get("inbounds")
        .or_else(|| val.get("listeners"))?
        .as_array()?;

    let format_ep = |inb: &Value, default_port: u16| -> Option<String> {
        let tag = crate::yaml_codec::extract_inbound_tag(inb);
        if tag == "direct-bypass-in" {
            return None;
        }
        let ib_type = inb
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(ib_type.as_str(), "mixed" | "http" | "socks")
            && tag != "service-mixed-in"
            && tag != "mixed-in"
        {
            return None;
        }
        let port = crate::yaml_codec::extract_inbound_port(inb).unwrap_or(default_port);
        if port == 0 {
            return None;
        }
        let mut host = inb
            .get("listen")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if let Some((h_part, p_part)) = host.rsplit_once(':')
            && p_part.parse::<u16>().is_ok()
            && (!h_part.contains(':') || h_part.starts_with('['))
        {
            host = h_part;
        }
        if host.starts_with('[') && host.ends_with(']') && host.len() >= 2 {
            host = &host[1..host.len() - 1];
        }
        let connect_host = if host.is_empty() || host == "0.0.0.0" || host == "::" {
            "127.0.0.1"
        } else {
            host
        };
        let scheme = if ib_type == "socks" {
            "socks5h"
        } else {
            "http"
        };
        let bracketed = if connect_host.contains(':') {
            format!("[{connect_host}]")
        } else {
            connect_host.to_string()
        };
        Some(format!("{scheme}://{bracketed}:{port}"))
    };

    for inb in inbounds {
        let tag = crate::yaml_codec::extract_inbound_tag(inb);
        if (tag == "service-mixed-in" || tag == "mixed-in")
            && let Some(url) = format_ep(inb, 4534)
        {
            return Some(url);
        }
    }
    for pass_local in [true, false] {
        for inb in inbounds {
            let tag = crate::yaml_codec::extract_inbound_tag(inb);
            let has_auth = inb
                .get("users")
                .and_then(Value::as_array)
                .is_some_and(|u| !u.is_empty());
            if has_auth || tag.starts_with("server-") {
                continue;
            }
            if pass_local {
                let listen = inb
                    .get("listen")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                let host_only = listen
                    .rsplit_once(':')
                    .filter(|(h, p)| {
                        p.parse::<u16>().is_ok() && (!h.contains(':') || h.starts_with('['))
                    })
                    .map(|(h, _)| h)
                    .unwrap_or(listen);
                if !matches!(
                    host_only,
                    "" | "127.0.0.1" | "::1" | "[::1]" | "0.0.0.0" | "::" | "[::]"
                ) {
                    continue;
                }
            }
            if let Some(url) = format_ep(inb, 0) {
                return Some(url);
            }
        }
    }
    None
}

pub(crate) fn mask_proxy_probe_ip(raw_output: &str) -> Option<String> {
    let mut ipv4_lines = Vec::new();
    let mut ipv6_lines = Vec::new();
    for raw_line in raw_output.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Ok(ip) = line.parse::<std::net::IpAddr>() {
            match ip {
                std::net::IpAddr::V4(v4) => {
                    ipv4_lines.push(format!("X.X.X.{}", v4.octets()[3]));
                }
                std::net::IpAddr::V6(v6) => {
                    let segs = v6.segments();
                    let masked = format!(
                        "{:x}:{:x}:{:x}:{:x}:xxxx:xxxx:xxxx:xxxx",
                        segs[0], segs[1], segs[2], segs[3]
                    );
                    ipv6_lines.push(masked);
                }
            }
        }
    }
    if !ipv4_lines.is_empty() {
        return Some(ipv4_lines.join("\n"));
    }
    if !ipv6_lines.is_empty() {
        return Some(ipv6_lines.join("\n"));
    }
    None
}

pub(crate) fn is_retryable_proxy_probe_error(raw_output: &str) -> bool {
    let lower = raw_output.to_ascii_lowercase();
    lower.contains("rate limit")
        || lower.contains("too many requests")
        || lower.contains("429")
        || lower.contains("timeout")
        || lower.contains("temporarily unavailable")
}

pub(super) fn first_existing_runtime_core_config_path(configured: &str) -> String {
    for cand in crate::core_mgr::CoreManager::candidate_runtime_core_config_paths(configured) {
        if cand.is_file() {
            return cand.to_string_lossy().into_owned();
        }
    }
    if configured.trim().is_empty() {
        "/etc/tachyon/tachyon.yaml".to_string()
    } else {
        configured.trim().to_string()
    }
}

/// Probe outbound proxy connectivity via `curl` through the active local mixed inbound (`check_proxy`).
pub async fn run_proxy_check_cli(d: &RouterStoreData, core_running: bool) -> (i32, String) {
    let cfg_path = std::env::var("TACHYON_CORE_CONFIG_PATH")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| first_existing_runtime_core_config_path(&d.settings.core_config_path));
    let mut out_lines = vec![format!("Checking {cfg_path} configuration...")];
    let Some(proxy_url) = resolve_check_proxy_inbound_url(&cfg_path) else {
        out_lines.push("Local mixed proxy inbound not found".to_string());
        out_lines.push(format!(
            "Error: No local mixed inbound (service-mixed-in / mixed-in) configured in {cfg_path}"
        ));
        return (1, format!("{}\n", out_lines.join("\n")));
    };
    out_lines.push("Checking proxy connection...".to_string());
    if !core_running {
        out_lines.push("tachyon-core is not running".to_string());
        out_lines.push(format!(
            "Error: tachyon-core is not running (expected local mixed proxy at {proxy_url})"
        ));
        return (1, format!("{}\n", out_lines.join("\n")));
    }

    let probe_urls = [
        "https://ifconfig.me/ip",
        "https://api.ipify.org",
        "https://icanhazip.com",
    ];
    let curl_bin = resolve_curl_bin().await;
    let mut last_error = String::new();
    for probe_url in probe_urls {
        let mut cmd = Command::new(&curl_bin);
        cmd.kill_on_drop(true).args([
            "-fsSL",
            "--connect-timeout",
            "5",
            "--max-time",
            "10",
            "--proxy",
            &proxy_url,
            probe_url,
        ]);
        match tokio::time::timeout(Duration::from_secs(12), cmd.output()).await {
            Ok(Ok(res)) => {
                let stdout_str = String::from_utf8_lossy(&res.stdout);
                let stderr_str = String::from_utf8_lossy(&res.stderr);
                let combined = if stderr_str.trim().is_empty() {
                    stdout_str.to_string()
                } else if stdout_str.trim().is_empty() {
                    stderr_str.to_string()
                } else {
                    format!("{stdout_str} | {stderr_str}")
                };
                let trimmed = combined.trim();
                if !res.status.success() {
                    last_error = if trimmed.is_empty() {
                        let code = res
                            .status
                            .code()
                            .map_or_else(|| "signal".to_string(), |c| c.to_string());
                        format!("curl exited with status {code} for {probe_url}")
                    } else {
                        trimmed.replace(['\r', '\n'], " | ")
                    };
                    continue;
                }
                if is_retryable_proxy_probe_error(&combined) {
                    let snippet: String = trimmed.chars().take(120).collect();
                    last_error = format!("Retryable error response from {probe_url}: {snippet}");
                    continue;
                }
                if let Some(masked) = mask_proxy_probe_ip(&stdout_str) {
                    out_lines.push(format!("{masked} - should match proxy IP"));
                    return (0, format!("{}\n", out_lines.join("\n")));
                }
                let snippet: String = trimmed.chars().take(200).collect();
                last_error = if snippet.is_empty() {
                    format!("Empty response from {probe_url}")
                } else {
                    format!("Invalid IP response from {probe_url}: {snippet}")
                };
            }
            Ok(Err(e)) => {
                last_error = format!("Failed to execute curl for {probe_url}: {e}");
            }
            Err(_) => {
                last_error = format!("Timed out probing {probe_url}");
            }
        }
    }
    out_lines.push(format!(
        "Failed to get valid IP address after {} attempts",
        probe_urls.len()
    ));
    out_lines.push(format!(
        "Error: {}",
        if last_error.is_empty() {
            "Empty response"
        } else {
            &last_error
        }
    ));
    (1, format!("{}\n", out_lines.join("\n")))
}

pub(super) fn read_service_mixed_in_port() -> u16 {
    let path = first_existing_runtime_core_config_path("");
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| parse_core_config_doc(&raw))
        .and_then(|v| {
            v.get("inbounds")
                .or_else(|| v.get("listeners"))
                .and_then(Value::as_array)
                .cloned()
        })
        .and_then(|arr| {
            arr.into_iter().find_map(|ib| {
                if crate::yaml_codec::extract_inbound_tag(&ib) == "service-mixed-in" {
                    crate::yaml_codec::extract_inbound_port(&ib)
                } else {
                    None
                }
            })
        })
        .unwrap_or(4534)
}

pub(super) fn read_fakeip_probe_proxy_port_from_str(raw: &str) -> u16 {
    let Some(v) = parse_core_config_doc(raw) else {
        return 4534;
    };
    let Some(arr) = v
        .get("inbounds")
        .or_else(|| v.get("listeners"))
        .and_then(Value::as_array)
    else {
        return 4534;
    };
    let port_for_tag = |tag: &str| {
        arr.iter().find_map(|ib| {
            let ib_tag = ib
                .get("tag")
                .or_else(|| ib.get("id"))
                .and_then(Value::as_str);
            if ib_tag == Some(tag) {
                ib.get("listen_port")
                    .or_else(|| ib.get("port"))
                    .and_then(Value::as_u64)
                    .and_then(|p| u16::try_from(p).ok())
                    .filter(|&p| p > 0)
                    .or_else(|| {
                        ib.get("listen")
                            .and_then(Value::as_str)
                            .and_then(|s| s.rsplit_once(':'))
                            .and_then(|(_, ps)| ps.parse::<u16>().ok())
                            .filter(|&p| p > 0)
                    })
            } else {
                None
            }
        })
    };
    if let Some(p) = port_for_tag("diag-proxy-in") {
        return p;
    }
    if let Some(p) = port_for_tag("tg-bot-in") {
        let tg_routed_to_proxy = v
            .get("route")
            .or_else(|| v.get("routing"))
            .and_then(|r| r.get("rules"))
            .and_then(Value::as_array)
            .is_some_and(|rules| {
                rules.iter().any(|rule| {
                    if let Some(dsl) = rule.as_str() {
                        let Some((lhs, rhs)) = dsl.split_once("->") else {
                            return false;
                        };
                        let inbound_matches = lhs.split('&').any(|cond| {
                            cond.trim()
                                .strip_prefix("listener:")
                                .or_else(|| cond.trim().strip_prefix("inbound:"))
                                .is_some_and(|list| {
                                    list.split(',').any(|t| t.trim() == "tg-bot-in")
                                })
                        });
                        let o = rhs.trim();
                        return inbound_matches
                            && !o.is_empty()
                            && o != "direct"
                            && o != "block"
                            && o != "reject"
                            && o != "hijack-dns"
                            && !o.starts_with("desync-");
                    }
                    let inbound_root = rule.get("inbound").or_else(|| rule.get("listener"));
                    let inbound_matches = inbound_root
                        .and_then(Value::as_array)
                        .is_some_and(|ibs| ibs.iter().any(|x| x.as_str() == Some("tg-bot-in")))
                        || inbound_root.and_then(Value::as_str) == Some("tg-bot-in");
                    let target_out = rule
                        .get("outbound")
                        .or_else(|| rule.get("to"))
                        .and_then(Value::as_str);
                    inbound_matches
                        && target_out.is_some_and(|o| {
                            o != "direct" && o != "block" && !o.starts_with("desync-")
                        })
                })
            });
        if tg_routed_to_proxy {
            return p;
        }
    }
    port_for_tag("service-mixed-in").unwrap_or(4534)
}

pub(super) fn read_fakeip_probe_proxy_port(cfg_path: &str) -> u16 {
    let path = first_existing_runtime_core_config_path(cfg_path);
    std::fs::read_to_string(path)
        .map(|raw| read_fakeip_probe_proxy_port_from_str(&raw))
        .unwrap_or(4534)
}

pub(super) fn extract_trace_ip(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        line.trim()
            .strip_prefix("ip=")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    })
}

/// Cached path to a curl binary with working HTTP(S) proxy support.
pub(super) static CAPABLE_CURL_BIN: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Classify whether the probe `curl -x ...` output came from a binary with
/// working proxy support (accepting genuine connection/TLS/timeout failures and
/// rejecting `CURLE_NOT_BUILT_IN` / usage errors / crashes).
pub(crate) fn curl_proxy_probe_output_ok(exit_code: Option<i32>, stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("not built") || lower.contains("proxy support is disabled") {
        return false;
    }
    matches!(exit_code, Some(0 | 7 | 22 | 28 | 52 | 56))
}

pub(super) async fn curl_supports_proxy(bin: &str) -> bool {
    if (bin.contains('/') || bin.contains('\\')) && !std::path::Path::new(bin).is_file() {
        return false;
    }
    let probe = Command::new(bin)
        .args([
            "-fsS",
            "-x",
            "http://127.0.0.1:1",
            "--connect-timeout",
            "1",
            "--max-time",
            "2",
            "http://127.0.0.1:1/",
        ])
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    match tokio::time::timeout(Duration::from_secs(4), probe).await {
        Ok(Ok(out)) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            curl_proxy_probe_output_ok(out.status.code(), &stderr)
        }
        _ => false,
    }
}

/// Resolve the first available `curl` binary with working proxy support.
/// Prefers `TACHYON_CURL_BIN`, then Entware's `/opt/bin/curl`, then standard paths.
pub(crate) async fn resolve_curl_bin() -> String {
    if let Some(cached) = CAPABLE_CURL_BIN.get() {
        return cached.clone();
    }
    let mut candidates: Vec<String> = Vec::new();
    let mut push_unique = |cand: &str| {
        let t = cand.trim();
        if !t.is_empty() && !candidates.iter().any(|c| c == t) {
            candidates.push(t.to_string());
        }
    };
    if let Ok(env_bin) = std::env::var("TACHYON_CURL_BIN") {
        push_unique(&env_bin);
    }
    for fixed in [
        "/opt/bin/curl",
        "curl",
        "/usr/local/bin/curl",
        "/opt/sbin/curl",
        "/usr/sbin/curl",
        "/usr/bin/curl",
        "/bin/curl",
        "/sbin/curl",
    ] {
        push_unique(fixed);
    }
    let mut resolved: Option<String> = None;
    for cand in &candidates {
        if curl_supports_proxy(cand).await {
            resolved = Some(cand.clone());
            break;
        }
    }
    let chosen = resolved.unwrap_or_else(|| "curl".to_string());
    let _ = CAPABLE_CURL_BIN.set(chosen.clone());
    chosen
}

pub(super) async fn run_curl_trace_ip(mut cmd: Command) -> Option<String> {
    cmd.kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(9), cmd.output())
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let body = String::from_utf8_lossy(&out.stdout);
    extract_trace_ip(&body)
}

pub(crate) struct FakeIpProbePayloadInput<'a> {
    pub d: &'a RouterStoreData,
    pub ipv6_state: crate::store::EffectiveIpv6State,
    pub via_proxy: bool,
    pub v4_ok: bool,
    pub v4_ip: &'a str,
    pub v6_ok: bool,
    pub v6_ip: &'a str,
    pub aaaa_suppressed: bool,
}

pub(crate) fn format_fakeip_probe_payload(input: FakeIpProbePayloadInput<'_>) -> Value {
    let FakeIpProbePayloadInput {
        d,
        ipv6_state,
        via_proxy,
        v4_ok,
        v4_ip,
        v6_ok,
        v6_ip,
        aaaa_suppressed,
    } = input;
    let fakeip4 = if d.settings.fakeip_inet4_range.trim().is_empty() {
        "198.18.0.0/15"
    } else {
        d.settings.fakeip_inet4_range.trim()
    };
    let fakeip6 = if d.settings.fakeip_inet6_range.trim().is_empty() {
        crate::store::DEFAULT_FAKEIP_V6
    } else {
        d.settings.fakeip_inet6_range.trim()
    };
    let ipv4_only = if v4_ip.contains(':') { "" } else { v4_ip };
    let selective_tproxy = crate::net_stack::selective_tproxy_active(d);
    if via_proxy {
        json!({
            "fakeip": d.settings.fakeip_enabled && v4_ok,
            "fakeip_enabled": d.settings.fakeip_enabled,
            "selective_tproxy": selective_tproxy,
            "fakeip_inet4_range": fakeip4,
            "fakeip_inet6_range": fakeip6,
            "fakeip_v4": v4_ok,
            "fakeip_v6": v6_ok,
            "aaaa_suppressed": aaaa_suppressed,
            "ipv6_effective_state": ipv6_state.as_str(),
            "IP": v4_ip,
            "IPv4": ipv4_only,
            "IPv6": v6_ip
        })
    } else {
        json!({
            "fakeip": false,
            "fakeip_enabled": d.settings.fakeip_enabled,
            "selective_tproxy": selective_tproxy,
            "fakeip_inet4_range": fakeip4,
            "fakeip_inet6_range": fakeip6,
            "ipv6_effective_state": ipv6_state.as_str(),
            "IP": v4_ip,
            "IPv4": ipv4_only,
            "IPv6": v6_ip
        })
    }
}

/// Resolve effective directory for `.trs`/`.srs` rule lists without wearing NAND flash in `lite_mode`.
pub fn effective_rulesets_dir(settings: &crate::store::GlobalSettings) -> std::path::PathBuf {
    let raw = settings.rulesets_dir.trim();
    if settings.lite_mode && (raw.is_empty() || raw.starts_with("/etc/tachyon")) {
        return crate::store::runtime_state_dir().join("rulesets");
    }
    if raw.is_empty() {
        std::path::PathBuf::from("/etc/tachyon/rulesets")
    } else {
        std::path::PathBuf::from(raw)
    }
}

/// Periodic background tick for scheduled `.trs`/`.srs` rule-list updates.
/// Checks `list_update_enabled` and `update_interval`, downloading into `effective_rulesets_dir`.
pub async fn tick_list_updates_if_due(core: &Arc<CoreManager>) -> bool {
    crate::updater::run_list_updates_if_due(core).await
}

/// Keep only settings and section flags used by FakeIP Probe and selective-TProxy detection.
pub(super) fn build_fakeip_probe_store_snapshot(store: &RouterStoreData) -> RouterStoreData {
    let settings = crate::store::GlobalSettings {
        core_config_path: store.settings.core_config_path.clone(),
        entware_dns_mode: store.settings.entware_dns_mode.clone(),
        entware_dns_port: store.settings.entware_dns_port,
        fakeip_enabled: store.settings.fakeip_enabled,
        fakeip_inet4_range: store.settings.fakeip_inet4_range.clone(),
        fakeip_inet6_range: store.settings.fakeip_inet6_range.clone(),
        ipv6_mode: store.settings.ipv6_mode.clone(),
        ipv6_leak_guard: store.settings.ipv6_leak_guard,
        enable_ipv6: store.settings.enable_ipv6,
        selective_tproxy: crate::net_stack::selective_tproxy_active(store),
        smart_detect: store.settings.smart_detect,
        smart_detect_mode: store.settings.smart_detect_mode.clone(),
        proxy_mode: store.settings.proxy_mode.clone(),
        routing_strategy: store.settings.routing_strategy.clone(),
        ..Default::default()
    };
    let sections = store
        .sections
        .iter()
        .map(|section| crate::store::RoutingSection {
            enabled: section.enabled,
            match_all: section.match_all,
            action: section.action.clone(),
            connection_type: section.connection_type.clone(),
            ..Default::default()
        })
        .collect();
    RouterStoreData {
        settings,
        sections,
        ..RouterStoreData::empty_base()
    }
}

/// Self-contained FakeIP & public exit IP probe for frontend diagnostics.
pub async fn run_fakeip_probe(state: &Arc<AppState>, via_proxy: bool) -> Value {
    let d = {
        let store = state.data.read().await;
        build_fakeip_probe_store_snapshot(&store)
    };
    let wan6_cache = tokio::task::spawn_blocking(crate::store::probe_wan6_runtime_state)
        .await
        .unwrap_or_default();
    let wan_v6 = wan6_cache.wan_ipv6.first().cloned().unwrap_or_default();
    let ipv6_state =
        crate::store::resolve_effective_ipv6_state(&d.settings, wan6_cache.wan6_available);
    if via_proxy {
        let (v4_ok, _dns_ip, v6_ok, v6_ip, aaaa_suppressed) = probe_local_fakeip_dns_at(
            local_dns_probe_addr(&d.settings),
            &d.settings.fakeip_inet4_range,
            &d.settings.fakeip_inet6_range,
            ipv6_state.is_active(),
        )
        .await;
        let port = read_fakeip_probe_proxy_port(&d.settings.core_config_path);
        let proxy_url = format!("http://127.0.0.1:{port}");
        let curl_bin = resolve_curl_bin().await;
        let mut exit_ip = String::new();
        for url in [
            "https://cloudflare.com/cdn-cgi/trace",
            "https://1.1.1.1/cdn-cgi/trace",
        ] {
            let mut cmd = Command::new(&curl_bin);
            cmd.args([
                "-fsSL",
                "--connect-timeout",
                "5",
                "--max-time",
                "8",
                "-x",
                &proxy_url,
                url,
            ]);
            if let Some(ip) = run_curl_trace_ip(cmd).await
                && !ip.is_empty()
            {
                exit_ip = ip;
                break;
            }
        }
        format_fakeip_probe_payload(FakeIpProbePayloadInput {
            d: &d,
            ipv6_state,
            via_proxy: true,
            v4_ok,
            v4_ip: &exit_ip,
            v6_ok,
            v6_ip: if v6_ok { &v6_ip } else { "" },
            aaaa_suppressed,
        })
    } else {
        let mut cmd = Command::new(resolve_curl_bin().await);
        cmd.args([
            "-fsSL",
            "--noproxy",
            "*",
            "--connect-timeout",
            "4",
            "--max-time",
            "7",
            "https://1.1.1.1/cdn-cgi/trace",
        ]);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt as _;
            cmd.as_std_mut().gid(net_stack::DIRECT_PROBE_SKGID);
        }
        let direct_ip = run_curl_trace_ip(cmd).await.unwrap_or_default();
        format_fakeip_probe_payload(FakeIpProbePayloadInput {
            d: &d,
            ipv6_state,
            via_proxy: false,
            v4_ok: false,
            v4_ip: &direct_ip,
            v6_ok: false,
            v6_ip: &wan_v6,
            aaaa_suppressed: false,
        })
    }
}
