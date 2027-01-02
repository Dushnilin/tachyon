use super::auth::*;
use super::helpers::*;
use super::http::*;
use super::payloads::*;
#[cfg(feature = "server-inbounds")]
use super::server_batch::*;
use super::*;

#[allow(clippy::too_many_arguments)]
#[inline(never)]
pub(super) async fn dispatch_api(
    stream: &mut TcpStream,
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    method: &str,
    path: &str,
    query: &str,
    body: &[u8],
    host_hdr: Option<&str>,
) -> anyhow::Result<()> {
    match (method, path) {
        ("GET", "/api/bootstrap") => {
            state.touch_telemetry_access();
            let (redacted_store, platform_json) = {
                let store = state.data.read().await;
                (
                    redact_store_for_bootstrap(&store),
                    ubus_bridge::build_platform_info_json(&store),
                )
            };
            let live = {
                let live = state.live.read().await;
                crate::store::to_json_value_via_compact(&*live).unwrap_or_else(|_| json!({}))
            };
            let (sys_res, doctor, updates) = tokio::join!(
                tokio::task::spawn_blocking(sys_info::collect_host_info),
                async {
                    match tokio::time::timeout(
                        std::time::Duration::from_secs(4),
                        Box::pin(diagnostics::run_local_doctor_with_core(state, core)),
                    )
                    .await
                    {
                        Ok(rep) => rep,
                        Err(_) => Box::pin(diagnostics::run_local_doctor(state)).await,
                    }
                },
                Box::pin(core.check_updates()),
            );
            let sys = sys_res.unwrap_or_else(|_| sys_info::collect_host_info());
            send_json(
                stream,
                200,
                &json!({
                    "version": crate::store::TACHYON_VERSION,
                    "edition": crate::store::TACHYON_EDITION,
                    "edition_capabilities": crate::store::edition_capabilities_json(),
                    "platform": platform_json,
                    "system": sys,
                    "store": redacted_store,
                    "ui_prefs": ubus_bridge::read_ui_prefs_json_for_store(&state.path),
                    "live": live,
                    "doctor": doctor,
                    "updates": updates,
                }),
            )
            .await
        }
        ("GET", "/api/store") => {
            let redacted = {
                let store = state.data.read().await;
                redact_store_for_bootstrap(&store)
            };
            send_json(stream, 200, &redacted).await
        }
        ("GET", "/api/network/interfaces") => {
            let store_snap = state.data.read().await.clone();
            let live_lan = {
                let cached = state.live.read().await.lan_devices.clone();
                if cached.is_empty() {
                    sys_info::discover_lan_devices_async().await
                } else {
                    cached
                }
            };
            let payload = tokio::task::spawn_blocking(move || {
                build_network_interfaces_payload_with_devices(&store_snap, &live_lan)
            })
            .await
            .unwrap_or_else(|_| {
                json!({
                    "ok": true,
                    "host_hints": {},
                    "dhcp_leases": { "dhcp_leases": [], "dhcp6_leases": [] },
                    "interfaces": [],
                    "devices": {}
                })
            });
            send_json(stream, 200, &payload).await
        }
        ("GET", "/api/telemetry") => {
            state.touch_telemetry_access();
            let sys = sys_info::collect_host_info();
            let live = state.live.read().await;
            send_json(
                stream,
                200,
                &json!({
                    "system": sys,
                    "live": *live,
                }),
            )
            .await
        }
        ("GET", "/api/status") => {
            state.touch_telemetry_access();
            let status = Box::pin(ubus_bridge::build_status_json(state)).await;
            send_json(stream, 200, &status).await
        }
        ("GET", "/api/exit-country") => {
            let (refresh, node) = parse_exit_country_query(query);
            let res = Box::pin(ubus_bridge::get_exit_country(
                state,
                core,
                refresh,
                node.as_deref(),
            ))
            .await;
            send_json(stream, 200, &res).await
        }
        ("GET", "/api/keenetic/policies") => {
            let cache_path = crate::keenetic_policy::cache_path_for_store_path(&state.path);
            let value = crate::keenetic_policy::build_keenetic_policies_payload(&cache_path).await;
            send_json(stream, 200, &value).await
        }
        ("GET", "/api/keenetic/rci-token") => {
            if !crate::platform::is_keenetic() {
                send_json(
                    stream,
                    200,
                    &json!({"ok": false, "keenetic": false, "error": "not_keenetic"}),
                )
                .await
            } else {
                let st = crate::platform_keenetic::rci_token_status().await;
                send_json(
                    stream,
                    200,
                    &json!({
                        "ok": true,
                        "keenetic": true,
                        "has_token": st.present,
                        "valid": st.valid,
                        "error": null
                    }),
                )
                .await
            }
        }
        ("POST", "/api/keenetic/rci-token") => {
            if !crate::platform::is_keenetic() {
                send_json(
                    stream,
                    200,
                    &json!({"ok": false, "keenetic": false, "error": "not_keenetic"}),
                )
                .await
            } else {
                let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
                let explicit_remove = val.get("remove").and_then(Value::as_bool).unwrap_or(false);
                let (token, token_present) = match val.get("token") {
                    Some(Value::String(s)) => (s.clone(), true),
                    Some(_) => {
                        return send_err(stream, 200, "malformed").await;
                    }
                    None => (String::new(), false),
                };
                // Delete only on an explicit `remove:true` or an explicitly-empty string
                // token. A missing `token` key with no `remove` is a no-op (return status).
                let remove = explicit_remove || (token_present && token.trim().is_empty());
                if !remove && !token_present {
                    let st = crate::platform_keenetic::rci_token_status().await;
                    return send_json(
                        stream,
                        200,
                        &json!({"ok": true, "has_token": st.present, "valid": st.valid}),
                    )
                    .await;
                }
                let token_arg: &str = if remove { "" } else { token.as_str() };
                match crate::platform_keenetic::write_rci_token(token_arg).await {
                    Ok(()) => {
                        let st = crate::platform_keenetic::rci_token_status().await;
                        send_json(
                            stream,
                            200,
                            &json!({"ok": true, "has_token": st.present, "valid": st.valid}),
                        )
                        .await
                    }
                    Err(e) => {
                        send_err(stream, 200, e.as_code()).await
                    }
                }
            }
        }
        ("POST", "/api/core/start") => match core.start().await {
            Ok(()) => send_ok(stream).await,
            Err(e) => send_err(stream, 500, &e.to_string()).await,
        },
        ("POST", "/api/core/stop") => match core.stop().await {
            Ok(()) => send_ok(stream).await,
            Err(e) => send_err(stream, 500, &e.to_string()).await,
        },
        ("POST", "/api/core/reload") | ("POST", "/api/agent/v1/reload") => {
            match core.apply_or_reload().await {
                Ok(()) => send_ok(stream).await,
                Err(e) => {
                    send_err(stream, 500, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/core/restart") | ("POST", "/api/agent/v1/restart") => {
            match core.restart().await {
                Ok(()) => send_ok(stream).await,
                Err(e) => {
                    send_err(stream, 500, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/core/reload-plan") | ("GET", "/api/core/reload-plan") => {
            let candidate = Box::new(state.data.read().await.clone());
            let plan = Box::pin(core.preview_reload_plan_for_store(&candidate)).await;
            send_json(stream, 200, &plan).await
        }
        ("GET", "/api/core/mode") => {
            let info = core.get_clash_mode_info().await;
            send_json(stream, 200, &info).await
        }
        ("GET", "/api/ebpf/status") => {
            let res = match core
                .clash_request("GET", "/tachyon/ebpf/status", None)
                .await
            {
                Ok(v) => v,
                Err(_) => json!({
                    "active": false,
                    "fallback_active": false,
                    "backend": "stopped",
                    "kernel": crate::net_stack::probe_ebpf_tc_support(),
                }),
            };
            send_json(stream, 200, &res).await
        }
        ("GET", "/api/ebpf/stats") => {
            match core.clash_request("GET", "/tachyon/ebpf/stats", None).await {
                Ok(v) => send_json(stream, 200, &v).await,
                Err(e) => {
                    send_err(stream, 503, &e.to_string()).await
                }
            }
        }
        ("DELETE", "/api/ebpf/stats") => {
            match core
                .clash_request("DELETE", "/tachyon/ebpf/stats", None)
                .await
            {
                Ok(v) => send_json(stream, 200, &v).await,
                Err(e) => {
                    send_err(stream, 503, &e.to_string()).await
                }
            }
        }
        ("GET", "/api/ebpf/policy") => {
            match core
                .clash_request("GET", "/tachyon/ebpf/policy", None)
                .await
            {
                Ok(v) => send_json(stream, 200, &v).await,
                Err(e) => {
                    send_err(stream, 503, &e.to_string()).await
                }
            }
        }
        ("PUT", "/api/ebpf/policy") | ("POST", "/api/ebpf/policy") => {
            let payload = String::from_utf8_lossy(body).to_string();
            match core
                .clash_request("PUT", "/tachyon/ebpf/policy", Some(&payload))
                .await
            {
                Ok(v) => send_json(stream, 200, &v).await,
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("GET", "/api/ebpf/dscp") => {
            match core.clash_request("GET", "/tachyon/ebpf/dscp", None).await {
                Ok(v) => send_json(stream, 200, &v).await,
                Err(e) => {
                    send_err(stream, 503, &e.to_string()).await
                }
            }
        }
        ("PUT", "/api/ebpf/dscp") | ("POST", "/api/ebpf/dscp") => {
            let payload = String::from_utf8_lossy(body).to_string();
            match core
                .clash_request("PUT", "/tachyon/ebpf/dscp", Some(&payload))
                .await
            {
                Ok(v) => send_json(stream, 200, &v).await,
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/core/mode") | ("PATCH", "/api/core/mode") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let mode = val.get("mode").and_then(Value::as_str).unwrap_or("");
            match core.set_clash_mode(mode).await {
                Ok(res) => send_json(stream, 200, &res).await,
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("GET", "/api/routing-profiles") => {
            let overview = crate::routing_profiles::build_routing_profiles_overview(core).await;
            send_json(stream, 200, &overview).await
        }
        ("GET", "/api/webrtc/stun-exceptions") => {
            let exceptions = {
                let d = state.data.read().await;
                d.settings.webrtc_stun_exceptions.clone()
            };
            let derp = crate::net_stack::load_tailscale_derp_cache(std::path::Path::new(
                crate::net_stack::TAILSCALE_DERP_CACHE_PATH,
            ));
            let counters = crate::net_stack::read_webrtc_stun_exception_counters();
            let counters_json: serde_json::Map<String, Value> = counters
                .into_iter()
                .map(|(k, (packets, bytes))| (k, json!({"packets": packets, "bytes": bytes})))
                .collect();
            send_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "exceptions": exceptions,
                    "derp": derp_cache_status_json(derp.as_ref()),
                    "counters": Value::Object(counters_json),
                }),
            )
            .await
        }
        ("GET", "/api/webrtc/stun-exceptions/status") => {
            let derp = crate::net_stack::load_tailscale_derp_cache(std::path::Path::new(
                crate::net_stack::TAILSCALE_DERP_CACHE_PATH,
            ));
            let counters = crate::net_stack::read_webrtc_stun_exception_counters();
            let counters_json: serde_json::Map<String, Value> = counters
                .into_iter()
                .map(|(k, (packets, bytes))| (k, json!({"packets": packets, "bytes": bytes})))
                .collect();
            send_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "derp": derp_cache_status_json(derp.as_ref()),
                    "counters": Value::Object(counters_json),
                }),
            )
            .await
        }
        ("POST", "/api/webrtc/stun-exceptions") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_err(stream, 400, "invalid json").await;
            };
            let raw_list = if val.is_array() {
                val
            } else if let Some(arr) = val.get("exceptions") {
                arr.clone()
            } else {
                return send_json(
                    stream,
                    400,
                    &json!({"ok": false, "error": "expected array or object with 'exceptions' field"}),
                )
                .await;
            };
            let parsed: Vec<crate::store::WebrtcStunException> =
                match serde_json::from_value(raw_list) {
                    Ok(v) => v,
                    Err(e) => {
                        return send_json(
                        stream,
                        400,
                        &json!({"ok": false, "error": format!("invalid exceptions payload: {e}")}),
                    )
                    .await;
                    }
                };
            let normalized = crate::store::normalize_webrtc_stun_exceptions(parsed);
            for (idx, exc) in normalized.iter().enumerate() {
                if let Err(err) = crate::store::validate_webrtc_stun_exception(exc) {
                    return send_json(
                        stream,
                        400,
                        &json!({"ok": false, "index": idx, "id": exc.id, "error": err}),
                    )
                    .await;
                }
            }
            let mut candidate = state.data.read().await.clone();
            candidate.settings.webrtc_stun_exceptions = normalized.clone();
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    let apply_res = core.apply_or_reload().await;
                    let (runtime_outcome, runtime_error) = match apply_res {
                        Ok(()) => ("applied", Value::Null),
                        Err(e) => ("apply_failed", json!(e.to_string())),
                    };
                    send_json(
                        stream,
                        200,
                        &json!({
                            "ok": true,
                            "exceptions": normalized,
                            "plan": plan,
                            "runtime_outcome": runtime_outcome,
                            "runtime_error": runtime_error,
                        }),
                    )
                    .await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/webrtc/stun-exceptions/refresh-derp") => {
            let now_unix = crate::store::unix_now_secs().max(0) as u64;
            let cache_path = std::path::Path::new(crate::net_stack::TAILSCALE_DERP_CACHE_PATH);
            match core
                .curl_fetch_with_doh_fallback(
                    crate::net_stack::TAILSCALE_DERP_MAP_URL,
                    false,
                    15,
                    None,
                )
                .await
            {
                Ok(bytes) => {
                    let raw = String::from_utf8_lossy(&bytes);
                    match crate::net_stack::parse_tailscale_derpmap_json(&raw, now_unix) {
                        Ok(parsed) => {
                            if let Err(e) =
                                crate::net_stack::save_tailscale_derp_cache(cache_path, &parsed)
                            {
                                return send_json(
                                    stream,
                                    500,
                                    &json!({"ok": false, "error": format!("failed to write DERP cache: {e}")}),
                                )
                                .await;
                            }
                            let should_apply = {
                                let d = state.data.read().await;
                                crate::store::effective_webrtc_leak_protect(&d)
                                    && d.settings.webrtc_stun_exceptions.iter().any(|e| {
                                        e.enabled
                                            && e.target_mode.eq_ignore_ascii_case("tailscale_derp")
                                    })
                            };
                            if should_apply {
                                let _ = core.apply_or_reload().await;
                            }
                            send_json(
                                stream,
                                200,
                                &json!({
                                    "ok": true,
                                    "derp": derp_cache_status_json(Some(&parsed)),
                                }),
                            )
                            .await
                        }
                        Err(e) => {
                            send_json(
                                stream,
                                502,
                                &json!({"ok": false, "error": format!("invalid DERP map response: {e}")}),
                            )
                            .await
                        }
                    }
                }
                Err(e) => {
                    send_json(
                        stream,
                        502,
                        &json!({"ok": false, "error": format!("failed to fetch DERP map: {e}")}),
                    )
                    .await
                }
            }
        }
        ("POST", "/api/routing-profiles/save") => {
            match crate::routing_profiles::save_routing_profiles_payload(core, body).await {
                Ok(res) => send_json(stream, 200, &res).await,
                Err(e) => send_err(stream, 400, &e.to_string()).await,
            }
        }
        ("POST", "/api/routing-profiles/activate") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let raw_profile = val
                .get("profile")
                .or_else(|| val.get("mode"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if raw_profile.eq_ignore_ascii_case("auto") {
                {
                    let mut d = core.state.data.write().await;
                    d.settings.routing_profile_mode = "auto".to_string();
                }
                let _ = core.state.save().await;
                let _ = crate::routing_profiles::evaluate_and_apply_auto_profile(
                    core,
                    "manual_auto",
                    None,
                    None,
                )
                .await;
                let overview = crate::routing_profiles::build_routing_profiles_overview(core).await;
                send_json(stream, 200, &overview).await
            } else {
                let target = if raw_profile.is_empty() {
                    "rule"
                } else {
                    raw_profile
                };
                match crate::routing_profiles::apply_routing_profile(
                    core,
                    target,
                    Some("manual"),
                    "manual",
                    true,
                )
                .await
                {
                    Ok(_) => {
                        let overview =
                            crate::routing_profiles::build_routing_profiles_overview(core).await;
                        send_json(stream, 200, &overview).await
                    }
                    Err(e) => {
                        send_err(stream, 400, &e.to_string()).await
                    }
                }
            }
        }
        ("POST", "/api/routing-profiles/mwan3-hook") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let enable = val.get("enabled").and_then(Value::as_bool).unwrap_or(true);
            let res = if enable {
                crate::routing_profiles::install_mwan3_hook()
            } else {
                crate::routing_profiles::remove_mwan3_hook()
            };
            match res {
                Ok(()) => {
                    let overview =
                        crate::routing_profiles::build_routing_profiles_overview(core).await;
                    send_json(stream, 200, &overview).await
                }
                Err(e) => {
                    send_err(stream, 500, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/routing-profiles/mwan3-event") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let action = val.get("action").and_then(Value::as_str).unwrap_or("");
            let iface = val
                .get("interface")
                .or_else(|| val.get("iface"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let res = crate::routing_profiles::evaluate_and_apply_auto_profile(
                core,
                "mwan3_hook",
                Some(action),
                Some(iface),
            )
            .await;
            send_json(stream, 200, &res).await
        }
        ("GET", "/api/core/metrics") => match core.get_core_metrics().await {
            Ok(prom) => {
                send_bytes(
                    stream,
                    200,
                    "text/plain; version=0.0.4; charset=utf-8",
                    prom.as_bytes(),
                )
                .await
            }
            Err(e) => send_err(stream, 503, &e.to_string()).await,
        },
        ("GET", "/api/proxies/link") => {
            let name = query
                .split('&')
                .find_map(|pair| {
                    let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                    if k == "name" || k == "tag" {
                        Some(percent_decode_query_val(v))
                    } else {
                        None
                    }
                })
                .unwrap_or_default();
            match core.get_proxy_link(&name).await {
                Ok(mut val) => {
                    if let Some(obj) = val.as_object_mut() {
                        obj.entry("ok".to_string()).or_insert_with(|| json!(true));
                    }
                    send_json(stream, 200, &val).await
                }
                Err(e) => {
                    send_err(stream, 404, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/core/memory-trim") => {
            let _ = core
                .clash_request("POST", "/tachyon/memory/trim", Some("{}"))
                .await;
            send_ok(stream).await
        }
        ("GET", "/api/core/connections")
        | ("GET", "/api/diagnostics/connections")
        | ("GET", "/api/conntrack") => {
            state.touch_telemetry_access();
            let mut clash_conns = core
                .clash_request("GET", "/connections", None)
                .await
                .unwrap_or_else(
                    |_| json!({"connections": [], "uploadTotal": 0, "downloadTotal": 0}),
                );
            crate::ubus_bridge::filter_core_connections_for_state(state, &mut clash_conns).await;
            let conntrack = crate::ubus_bridge::read_filtered_conntrack_for_state(state, 150).await;
            let honeypot = state.live.read().await.honeypot_hits.clone();
            let mut merged = Vec::new();
            if let Some(arr) = clash_conns.get("connections").and_then(Value::as_array) {
                for c in arr {
                    let meta = c.get("metadata").cloned().unwrap_or_else(|| json!({}));
                    merged.push(json!({
                        "id": c.get("id").and_then(Value::as_str).unwrap_or(""),
                        "source": "core",
                        "network": meta.get("network").and_then(Value::as_str).unwrap_or("tcp"),
                        "src_ip": meta.get("sourceIP").and_then(Value::as_str).unwrap_or(""),
                        "dst_ip": meta.get("destinationIP").and_then(Value::as_str).unwrap_or(""),
                        "dst_port": meta.get("destinationPort").and_then(Value::as_str).and_then(|s| s.parse::<u16>().ok()).unwrap_or(443),
                        "host": meta.get("host").and_then(Value::as_str).unwrap_or(""),
                        "fake_ip": meta.get("fakeIP").and_then(Value::as_str).unwrap_or(""),
                        "dns_upstream": meta.get("dnsUpstream").and_then(Value::as_str).unwrap_or(""),
                        "resolved_ip": meta.get("resolvedIP").and_then(Value::as_str).unwrap_or(""),
                        "dns_resolution": meta.get("dnsResolution").and_then(Value::as_str).unwrap_or(""),
                        "dns_mode": meta.get("dnsMode").and_then(Value::as_str).unwrap_or(""),
                        "outbound": c.get("chains").and_then(Value::as_array).and_then(|ch| ch.first()).and_then(Value::as_str).unwrap_or("direct"),
                        "rule": c.get("rule").and_then(Value::as_str).unwrap_or(""),
                        "upload": c.get("upload").and_then(Value::as_u64).unwrap_or(0),
                        "download": c.get("download").and_then(Value::as_u64).unwrap_or(0),
                    }));
                }
            }
            for ct in &conntrack {
                let meta = ct.get("metadata").unwrap_or(&Value::Null);
                let dst_ip = meta
                    .get("destinationIP")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let host = meta
                    .get("host")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(dst_ip);
                let dst_port = meta
                    .get("destinationPort")
                    .and_then(|v| {
                        v.as_u64()
                            .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
                    })
                    .unwrap_or(0);
                let outbound = ct
                    .get("chains")
                    .and_then(Value::as_array)
                    .and_then(|ch| ch.first())
                    .and_then(Value::as_str)
                    .unwrap_or("direct-out");
                merged.push(json!({
                    "id": ct.get("id").and_then(Value::as_str).unwrap_or(""),
                    "source": "conntrack",
                    "network": meta.get("network").and_then(Value::as_str).unwrap_or("tcp"),
                    "src_ip": meta.get("sourceIP").and_then(Value::as_str).unwrap_or(""),
                    "dst_ip": dst_ip,
                    "dst_port": dst_port,
                    "host": host,
                    "outbound": outbound,
                    "rule": ct.get("rule").and_then(Value::as_str).unwrap_or("nf_conntrack"),
                    "upload": ct.get("upload").and_then(Value::as_u64).unwrap_or(0),
                    "download": ct.get("download").and_then(Value::as_u64).unwrap_or(0),
                }));
            }
            send_json(
                stream,
                200,
                &json!({
                    "connections": merged,
                    "clash": clash_conns,
                    "conntrack": conntrack,
                    "honeypot_hits": honeypot,
                }),
            )
            .await
        }
        ("POST", "/api/core/connections/close")
        | ("POST", "/api/diagnostics/connections/close") => {
            let id = serde_json::from_slice::<Value>(body)
                .ok()
                .and_then(|v| v.get("id").and_then(Value::as_str).map(String::from))
                .unwrap_or_default();
            let trimmed = id.trim();
            let target = if trimmed.is_empty() {
                "/connections".to_string()
            } else if !is_safe_clash_connection_id(trimmed) {
                return send_only_err(stream, 400, "invalid connection id").await;
            } else {
                format!("/connections/{trimmed}")
            };
            let _ = core.clash_request("DELETE", &target, None).await;
            send_ok(stream).await
        }
        ("POST", "/api/core/connections/close-filtered") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let client_ip = val
                .get("client_ip")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let host = val
                .get("host")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let outbound = val
                .get("outbound")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let section = val
                .get("section")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let dry_run = val.get("dry_run").and_then(Value::as_bool).unwrap_or(false);
            if client_ip.is_empty() && host.is_empty() && outbound.is_empty() && section.is_empty()
            {
                return send_json(
                    stream,
                    400,
                    &json!({
                        "ok": false,
                        "error": "At least one filter (client_ip, host, outbound, section) is required"
                    }),
                )
                .await;
            }
            let parsed = match core.clash_request("GET", "/connections", None).await {
                Ok(v) => v,
                Err(e) => {
                    return send_json(
                        stream,
                        502,
                        &json!({"ok": false, "error": format!("Failed to read active connections: {e}")}),
                    )
                    .await;
                }
            };
            let conns = parsed
                .get("connections")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut matched_ids = Vec::new();
            let mut sample = Vec::new();
            for conn in &conns {
                if matches_connection_filter(conn, &client_ip, &host, &outbound, &section) {
                    let id = conn
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    if is_safe_clash_connection_id(&id) {
                        if sample.len() < 15 {
                            let meta = conn.get("metadata").and_then(Value::as_object);
                            let dst_host = meta
                                .and_then(|m| m.get("host").and_then(Value::as_str))
                                .filter(|s| !s.is_empty())
                                .or_else(|| {
                                    meta.and_then(|m| {
                                        m.get("destinationIP").and_then(Value::as_str)
                                    })
                                })
                                .unwrap_or("");
                            let src_ip = meta
                                .and_then(|m| m.get("sourceIP").and_then(Value::as_str))
                                .unwrap_or("");
                            let chain = conn
                                .get("chains")
                                .and_then(Value::as_array)
                                .and_then(|arr| arr.last())
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            let rule = conn.get("rule").and_then(Value::as_str).unwrap_or("");
                            sample.push(json!({
                                "id": id,
                                "source_ip": src_ip,
                                "host": dst_host,
                                "outbound": chain,
                                "rule": rule,
                            }));
                        }
                        matched_ids.push(id);
                    }
                }
            }
            let matched = matched_ids.len();
            if dry_run {
                return send_json(
                    stream,
                    200,
                    &json!({
                        "ok": true,
                        "dry_run": true,
                        "matched": matched,
                        "closed": 0,
                        "sample": sample,
                    }),
                )
                .await;
            }
            let mut closed = 0usize;
            let mut failed = 0usize;
            for id in &matched_ids {
                let target = format!("/connections/{id}");
                if core.clash_request("DELETE", &target, None).await.is_ok() {
                    closed += 1;
                } else {
                    failed += 1;
                }
            }
            send_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "dry_run": false,
                    "matched": matched,
                    "closed": closed,
                    "failed": failed,
                }),
            )
            .await
        }
        ("GET", "/api/diagnostics/device-trace") => {
            let ip_raw = extract_single_query_param(query, "ip").unwrap_or_default();
            let mac_raw = extract_single_query_param(query, "mac").unwrap_or_default();
            let ip_input = ip_raw.trim();
            let mac_input = mac_raw.trim();
            let data_snap = state.data.read().await.clone();
            let mut cached_lan_dev: Option<crate::sys_info::LanDevice> = None;
            let resolved_ip = if !ip_input.is_empty() {
                if ip_input.parse::<std::net::IpAddr>().is_err() {
                    return send_json(
                        stream,
                        400,
                        &json!({"ok": false, "error": "Invalid or missing 'ip' query parameter"}),
                    )
                    .await;
                }
                ip_input.to_string()
            } else if !mac_input.is_empty() {
                let from_registry = data_snap
                    .device_registry
                    .iter()
                    .find(|(_, meta)| meta.mac.trim().eq_ignore_ascii_case(mac_input))
                    .map(|(reg_ip, _)| reg_ip.clone());
                if let Some(reg_ip) = from_registry {
                    reg_ip
                } else {
                    let found = crate::sys_info::discover_lan_devices_async()
                        .await
                        .into_iter()
                        .find(|d| d.mac.trim().eq_ignore_ascii_case(mac_input));
                    let Some(dev) = found else {
                        return send_json(
                            stream,
                            400,
                            &json!({
                                "ok": false,
                                "error": format!("Could not resolve IP address for MAC '{mac_input}'")
                            }),
                        )
                        .await;
                    };
                    let ip_found = dev.ip.clone();
                    cached_lan_dev = Some(dev);
                    ip_found
                }
            } else {
                return send_json(
                    stream,
                    400,
                    &json!({"ok": false, "error": "Invalid or missing 'ip' query parameter"}),
                )
                .await;
            };
            let ip_trimmed = resolved_ip.as_str();
            let stored_meta = data_snap.device_registry.get(ip_trimmed).cloned();
            let need_lan_lookup = cached_lan_dev.is_none()
                && stored_meta
                    .as_ref()
                    .is_none_or(|m| m.mac.trim().is_empty() || m.custom_name.trim().is_empty());
            let lan_dev = if cached_lan_dev.is_some() {
                cached_lan_dev
            } else if need_lan_lookup {
                crate::sys_info::discover_lan_devices_async()
                    .await
                    .into_iter()
                    .find(|d| d.ip.eq_ignore_ascii_case(ip_trimmed))
            } else {
                None
            };
            let device_meta =
                resolve_device_trace_meta(stored_meta.as_ref(), lan_dev.as_ref(), ip_trimmed);
            let matched_sections =
                build_device_trace_sections(&data_snap, ip_trimmed, device_meta.as_ref());
            let mut tcp_count = 0usize;
            let mut udp_count = 0usize;
            let mut by_outbound: std::collections::BTreeMap<String, usize> =
                std::collections::BTreeMap::new();
            let mut by_outbound_labels: std::collections::BTreeMap<String, String> =
                std::collections::BTreeMap::new();
            let mut active_sample = Vec::new();
            let mut total_active = 0usize;
            let mut clash_error: Option<String> = None;
            match core.clash_request("GET", "/connections", None).await {
                Ok(parsed) => {
                    if let Some(conns) = parsed.get("connections").and_then(Value::as_array) {
                        for conn in conns {
                            let meta = conn.get("metadata").and_then(Value::as_object);
                            let src_ip = meta
                                .and_then(|m| m.get("sourceIP").and_then(Value::as_str))
                                .unwrap_or("");
                            if !src_ip.eq_ignore_ascii_case(ip_trimmed) {
                                continue;
                            }
                            total_active += 1;
                            let net = meta
                                .and_then(|m| m.get("network").and_then(Value::as_str))
                                .unwrap_or("")
                                .to_ascii_lowercase();
                            if net == "udp" {
                                udp_count += 1;
                            } else {
                                tcp_count += 1;
                            }
                            let chains: Vec<String> = conn
                                .get("chains")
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
                            let (outbound, outbound_label, final_node) =
                                extract_trace_connection_labels(&data_snap, &chains);
                            *by_outbound.entry(outbound.clone()).or_insert(0) += 1;
                            by_outbound_labels
                                .entry(outbound.clone())
                                .or_insert_with(|| resolve_outbound_label(&data_snap, &outbound));
                            if active_sample.len() < 25 {
                                let dst_host = meta
                                    .and_then(|m| m.get("host").and_then(Value::as_str))
                                    .filter(|s| !s.is_empty())
                                    .or_else(|| {
                                        meta.and_then(|m| {
                                            m.get("destinationIP").and_then(Value::as_str)
                                        })
                                    })
                                    .unwrap_or("");
                                let dst_port = meta
                                    .and_then(|m| m.get("destinationPort"))
                                    .and_then(|p| {
                                        p.as_str()
                                            .map(String::from)
                                            .or_else(|| p.as_u64().map(|n| n.to_string()))
                                    })
                                    .unwrap_or_default();
                                let rule = conn.get("rule").and_then(Value::as_str).unwrap_or("");
                                let fake_ip = meta
                                    .and_then(|m| m.get("fakeIP").and_then(Value::as_str))
                                    .unwrap_or("");
                                let dns_upstream = meta
                                    .and_then(|m| m.get("dnsUpstream").and_then(Value::as_str))
                                    .unwrap_or("");
                                let resolved_ip = meta
                                    .and_then(|m| m.get("resolvedIP").and_then(Value::as_str))
                                    .unwrap_or("");
                                let dns_resolution = meta
                                    .and_then(|m| m.get("dnsResolution").and_then(Value::as_str))
                                    .unwrap_or("");
                                let dst_ip = meta
                                    .and_then(|m| m.get("destinationIP").and_then(Value::as_str))
                                    .unwrap_or("");
                                active_sample.push(json!({
                                    "id": conn.get("id").and_then(Value::as_str).unwrap_or(""),
                                    "network": net,
                                    "host": dst_host,
                                    "port": dst_port,
                                    "dst_ip": dst_ip,
                                    "fake_ip": fake_ip,
                                    "dns_upstream": dns_upstream,
                                    "resolved_ip": resolved_ip,
                                    "dns_resolution": dns_resolution,
                                    "outbound": outbound,
                                    "outbound_label": outbound_label,
                                    "final_node": final_node,
                                    "chains": chains,
                                    "rule": rule,
                                }));
                            }
                        }
                    }
                }
                Err(e) => {
                    clash_error = Some(e.to_string());
                }
            }
            let now_unix = crate::store::unix_now_secs();
            let qos_runtime = crate::net_stack::probe_qos_runtime_status(&data_snap);
            let qos_info = build_device_qos_info(device_meta.as_ref(), now_unix, qos_runtime);
            let mac_lower = device_meta
                .as_ref()
                .map(|m| m.mac.trim().to_ascii_lowercase())
                .unwrap_or_default();
            let name_lower = device_meta
                .as_ref()
                .map(|m| m.custom_name.trim().to_ascii_lowercase())
                .unwrap_or_default();
            let events: Vec<Value> = {
                let live = state.live.read().await;
                let mut matched_ev: Vec<Value> = live
                    .events
                    .iter()
                    .rev()
                    .filter(|ev| {
                        let txt = ev.message.to_ascii_lowercase();
                        txt.contains(&ip_trimmed.to_ascii_lowercase())
                            || (!mac_lower.is_empty() && txt.contains(&mac_lower))
                            || (!name_lower.is_empty() && txt.contains(&name_lower))
                    })
                    .take(20)
                    .filter_map(|ev| crate::store::to_json_value_via_compact(ev).ok())
                    .collect();
                if matched_ev.is_empty() {
                    matched_ev = live
                        .events
                        .iter()
                        .rev()
                        .take(10)
                        .filter_map(|ev| crate::store::to_json_value_via_compact(ev).ok())
                        .collect();
                }
                matched_ev
            };
            send_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "ip": ip_trimmed,
                    "device": device_meta,
                    "qos": qos_info,
                    "matched_sections": matched_sections,
                    "connections": {
                        "total": total_active,
                        "tcp_count": tcp_count,
                        "udp_count": udp_count,
                        "by_outbound": by_outbound,
                        "by_outbound_labels": by_outbound_labels,
                        "sample": active_sample,
                        "error": clash_error,
                    },
                    "events": events,
                }),
            )
            .await
        }
        ("GET", "/api/recovery/bundle") | ("POST", "/api/recovery/bundle") => {
            let (include_secrets, save_path_opt, categories_opt) = if method == "GET" {
                let inc = matches!(
                    extract_single_query_param(query, "include_secrets")
                        .unwrap_or_default()
                        .trim()
                        .to_ascii_lowercase()
                        .as_str(),
                    "1" | "true" | "yes" | "on"
                );
                let cats = extract_single_query_param(query, "categories")
                    .map(|s| vec![s])
                    .filter(|v| !v[0].trim().is_empty());
                (inc, None, cats)
            } else {
                let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
                let inc = val
                    .get("include_secrets")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let sp = val
                    .get("save_path")
                    .and_then(Value::as_str)
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                let cats = val
                    .get("categories")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect::<Vec<_>>()
                    })
                    .filter(|v| !v.is_empty());
                (inc, sp, cats)
            };
            let normalized_cats = normalize_recovery_categories(categories_opt.as_deref());
            let bundle = {
                let d = state.data.read().await;
                build_recovery_bundle_payload_with_categories(
                    &d,
                    &state.path,
                    include_secrets,
                    &normalized_cats,
                )
            };
            let yaml_text = crate::yaml_codec::to_yaml_string(&bundle);
            if let Some(raw_save) = save_path_opt {
                let validated = match validate_recovery_save_path(&raw_save) {
                    Ok(p) => p,
                    Err(e) => {
                        return send_err(stream, 400, &e.to_string()).await;
                    }
                };
                if let Some(parent) = validated.parent()
                    && let Err(e) = std::fs::create_dir_all(parent)
                {
                    return send_json(
                        stream,
                        500,
                        &json!({"ok": false, "error": format!("Failed to prepare target dir: {e}")}),
                    )
                    .await;
                }
                let use_json = validated
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("json"));
                let encoded = if use_json {
                    match serde_json::to_string_pretty(&bundle) {
                        Ok(s) => s,
                        Err(e) => {
                            return send_json(
                                stream,
                                500,
                                &json!({"ok": false, "error": format!("Failed to encode bundle: {e}")}),
                            )
                            .await;
                        }
                    }
                } else {
                    yaml_text.clone()
                };
                if let Err(e) = crypto_gen::write_file_if_changed(&validated, encoded.as_bytes()) {
                    return send_json(
                        stream,
                        500,
                        &json!({"ok": false, "error": format!("Failed to save recovery bundle: {e}")}),
                    )
                    .await;
                }
                return send_json(
                    stream,
                    200,
                    &json!({
                        "ok": true,
                        "saved_path": validated.to_string_lossy(),
                        "yaml": yaml_text,
                        "bundle": bundle,
                    }),
                )
                .await;
            }
            send_json(
                stream,
                200,
                &json!({"ok": true, "yaml": yaml_text, "bundle": bundle}),
            )
            .await
        }
        ("POST", "/api/recovery/verify") => {
            let (bundle_val, _, _) = match parse_recovery_bundle_request(body) {
                Ok(v) => v,
                Err(msg) => return send_err(stream, 400, &msg).await,
            };
            let res = verify_recovery_bundle_payload(&bundle_val);
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/recovery/restore") => {
            let (bundle_val, selected_cats, merge) = match parse_recovery_bundle_request(body) {
                Ok(v) => v,
                Err(msg) => return send_err(stream, 400, &msg).await,
            };
            let current = state.data.read().await.clone();
            let (candidate, restored_categories, counts) = match apply_recovery_bundle_restore(
                &current,
                &bundle_val,
                selected_cats.as_deref(),
                merge,
            ) {
                Ok(res) => res,
                Err(e) => return send_err(stream, 400, &e.to_string()).await,
            };
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    let _ = core.apply_or_reload().await;
                    send_json(
                        stream,
                        200,
                        &json!({
                            "ok": true,
                            "restored_categories": restored_categories,
                            "counts": Value::Object(counts),
                            "mode": if merge { "merge" } else { "replace" },
                            "plan": plan,
                        }),
                    )
                    .await
                }
                Err(e) => send_err(stream, 400, &e.to_string()).await,
            }
        }
        ("POST", "/api/core/route-domain") | ("POST", "/api/agent/v1/domain/add") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_only_err(stream, 400, "invalid json").await;
            };
            let domain = val
                .get("domain")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_lowercase();
            let section_id = val
                .get("section_id")
                .and_then(Value::as_str)
                .unwrap_or("block");
            if domain.is_empty() {
                return send_only_err(stream, 400, "domain is required").await;
            }
            let mut candidate = state.data.read().await.clone();
            if let Some(sec) = candidate.sections.iter_mut().find(|s| s.id == section_id) {
                if !sec
                    .domains
                    .iter()
                    .chain(sec.user_domains.iter())
                    .any(|d| d.eq_ignore_ascii_case(&domain))
                {
                    sec.user_domains.push(domain.clone());
                }
                if let Some(cref) = sec.condition_refs.first().cloned()
                    && let Some(cond) = candidate.conditions.iter_mut().find(|c| c.id == cref)
                    && !cond.is_composite()
                    && !cond
                        .domains
                        .iter()
                        .chain(cond.user_domains.iter())
                        .any(|d| d.eq_ignore_ascii_case(&domain))
                {
                    cond.user_domains.push(domain.clone());
                }
            }
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    let _ = core.apply_or_reload().await;
                    send_json(
                        stream,
                        200,
                        &json!({"ok": true, "domain": domain, "plan": plan}),
                    )
                    .await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/extensions/userscript/prepare") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let rotate = val
                .get("rotate_token")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let needs_new_token = {
                let d = state.data.read().await;
                rotate || d.settings.agent_api_token.trim().is_empty()
            };
            if needs_new_token {
                let mut candidate = state.data.read().await.clone();
                candidate.settings.agent_api_token = crypto_gen::generate_hex(32);
                if let Err(e) = commit_and_sync(state, candidate).await {
                    return send_err(stream, 500, &e.to_string()).await;
                }
            }
            let ticket = extensions::issue_userscript_ticket();
            send_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "install_url": format!("/api/extensions/{ticket}/tachyon-helper.user.js"),
                    "update_url": "/api/extensions/tachyon-helper.user.js",
                    "ticket_ttl_secs": extensions::USERSCRIPT_TICKET_TTL_SECS,
                    "token_configured": true,
                }),
            )
            .await
        }
        ("GET", "/api/extensions/context") => {
            let (router_name, core_running, sections) = {
                let d = state.data.read().await;
                let live = state.live.read().await;
                let secs: Vec<Value> = d
                    .sections
                    .iter()
                    .filter(|s| s.enabled)
                    .map(|s| {
                        json!({
                            "id": s.id,
                            "label": if s.label.trim().is_empty() { &s.id } else { &s.label },
                            "action": s.action,
                            "connection_type": s.connection_type,
                        })
                    })
                    .collect();
                (d.settings.router_name.clone(), live.core_running, secs)
            };
            let mut recent_failures: Vec<Value> = Vec::new();
            let mut seen_fail = std::collections::HashSet::new();
            let mut recent_blocked: Vec<String> = Vec::new();
            let mut seen_blk = std::collections::HashSet::new();
            if core_running
                && let Ok(flight) = core
                    .get_core_flight_query_with_options(true, None, None, None, None, None, 60, Some(false), &[])
                    .await
                && let Some(entries) = flight
                    .get("entries")
                    .or_else(|| flight.get("records"))
                    .and_then(Value::as_array)
            {
                for e in entries {
                    let raw_host = e
                        .get("host")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .or_else(|| e.get("destination").and_then(Value::as_str))
                        .unwrap_or("");
                    let Some(dom) = extensions::normalize_domain_token(raw_host) else {
                        continue;
                    };
                    let outbound = e
                        .get("outbound")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let status = e.get("status").and_then(Value::as_str).unwrap_or("");
                    let err_class = e
                        .get("error_kind")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    if matches!(outbound.as_str(), "block" | "reject")
                        || matches!(status, "block" | "reject" | "blocked")
                    {
                        if recent_blocked.len() < 10 && seen_blk.insert(dom.clone()) {
                            recent_blocked.push(dom);
                        }
                    } else if recent_failures.len() < 15 && seen_fail.insert(dom.clone()) {
                        recent_failures.push(json!({
                            "domain": dom,
                            "outbound": outbound,
                            "error_class": err_class,
                        }));
                    }
                }
            }
            send_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "version": env!("CARGO_PKG_VERSION"),
                    "router_name": router_name,
                    "core_running": core_running,
                    "sections": sections,
                    "recent_failures": recent_failures,
                    "recent_blocked": recent_blocked,
                }),
            )
            .await
        }
        ("POST", "/api/core/route-domains-batch") | ("POST", "/api/agent/v1/domains/batch") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_only_err(stream, 400, "invalid json").await;
            };
            let action = val
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("add")
                .trim();
            let section_id = val
                .get("section_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let raw_domains = val
                .get("domains")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let domains = extensions::normalize_batch_domains(raw_domains);
            if domains.is_empty() {
                return send_only_err(stream, 400, "domains array is required").await;
            }
            let mut candidate = state.data.read().await.clone();
            let changed = match extensions::apply_route_domains_batch(
                &mut candidate,
                action,
                section_id,
                &domains,
            ) {
                Ok(n) => n,
                Err(msg) => return send_only_err(stream, 400, &msg).await,
            };
            if changed == 0 {
                return send_json(
                    stream,
                    200,
                    &json!({
                        "ok": true,
                        "action": action,
                        "section_id": section_id,
                        "changed": 0,
                        "domains": domains,
                    }),
                )
                .await;
            }
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    let _ = core.apply_or_reload().await;
                    send_json(
                        stream,
                        200,
                        &json!({
                            "ok": true,
                            "action": action,
                            "section_id": section_id,
                            "changed": changed,
                            "domains": domains,
                            "plan": plan,
                        }),
                    )
                    .await
                }
                Err(e) => send_err(stream, 400, &e.to_string()).await,
            }
        }
        ("GET", "/api/config/yaml") => {
            let yaml = if crate::store::is_yaml_store_path(&state.path)
                && let Ok(raw) = std::fs::read_to_string(&state.path)
            {
                raw
            } else {
                let d = state.data.read().await;
                let map = crate::store::build_unified_tachyon_yaml_map(&d);
                crate::yaml_codec::to_yaml_string(&Value::Object(map))
            };
            send_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "path": state.path.to_string_lossy(),
                    "yaml": yaml,
                }),
            )
            .await
        }
        ("POST", "/api/config/yaml/validate") => {
            let raw_yaml = match serde_json::from_slice::<Value>(body) {
                Ok(v) => v
                    .get("yaml")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                Err(_) => String::from_utf8_lossy(body).into_owned(),
            };
            match crate::store::parse_store_from_str_tolerant(&raw_yaml) {
                Ok((parsed, _)) => {
                    let bin = core.resolve_bin_path().await;
                    if std::path::Path::new(&bin).exists()
                        && let Ok(ir) = crate::config_gen::compile_core_config(&parsed)
                        && let Err(err) =
                            crate::core_mgr::CoreManager::run_core_check_on_yaml_value(&bin, &ir)
                                .await
                    {
                        return send_err(stream, 400, &err.to_string()).await;
                    }
                    send_ok(stream).await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("PUT", "/api/config/yaml") => {
            let raw_yaml = match serde_json::from_slice::<Value>(body) {
                Ok(v) => v
                    .get("yaml")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                Err(_) => String::from_utf8_lossy(body).into_owned(),
            };
            let (mut candidate, _) = match crate::store::parse_store_from_str_tolerant(&raw_yaml) {
                Ok(res) => res,
                Err(e) => {
                    return send_err(stream, 400, &e.to_string()).await;
                }
            };
            let _ =
                crate::store::normalize_loaded_store_data(&mut candidate, &raw_yaml, &state.path);
            {
                let existing = state.data.read().await;
                preserve_redacted_store_secrets(&mut candidate, &existing);
            }
            let bin = core.resolve_bin_path().await;
            if std::path::Path::new(&bin).exists()
                && let Ok(ir) = crate::config_gen::compile_core_config(&candidate)
                && let Err(err) =
                    crate::core_mgr::CoreManager::run_core_check_on_yaml_value(&bin, &ir).await
            {
                return send_err(stream, 400, &err.to_string()).await;
            }
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    let _ = core.apply_or_reload().await;
                    send_plan_ok(stream, &plan).await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("PUT", "/api/store") | ("POST", "/api/wizard/apply") => {
            let Ok(mut candidate) = crate::store::from_json_slice_via_value::<RouterStoreData>(body) else {
                return send_only_err(stream, 400, "invalid store schema").await;
            };
            let (existing, prev_sources) = {
                let cur = state.data.read().await;
                let map: std::collections::HashMap<String, OutboundSource> = cur
                    .outbound_sources
                    .iter()
                    .map(|s| (s.id.clone(), s.clone()))
                    .collect();
                (cur.clone(), map)
            };
            preserve_redacted_store_secrets(&mut candidate, &existing);
            let mut subs_to_refresh = Vec::new();
            let mut inline_links_to_parse: Vec<(usize, Vec<String>)> = Vec::new();
            for (src_idx, src) in candidate.outbound_sources.iter_mut().enumerate() {
                #[cfg(feature = "warp-auto")]
                if src.source_type == "warp_auto" {
                    let raw_custom = src.warp_auto_check_custom_url.trim();
                    if !raw_custom.is_empty()
                        && let Err(err) = crate::warp_auto::validate_custom_probe_url(raw_custom)
                    {
                        return send_err(stream, 400, &err.to_string()).await;
                    }
                    if let Err(err) = crate::warp_auto::validate_warp_auto_overrides(src) {
                        return send_err(stream, 400, &err.to_string()).await;
                    }
                }
                if src.source_type == "amnezia_premium" {
                    let prev_opt = prev_sources.get(&src.id);
                    src.amnezia_premium_countries =
                        crate::amnezia_premium::normalize_selected_countries(
                            &src.amnezia_premium_countries,
                        )
                        .into_iter()
                        .take(crate::amnezia_premium::MAX_AMNEZIA_SYNC_COUNTRIES)
                        .collect();
                    crate::amnezia_premium::ensure_amnezia_credentials(src);
                    let key_changed = prev_opt.is_some_and(|p| {
                        p.amnezia_premium_key.trim() != src.amnezia_premium_key.trim()
                            || p.amnezia_premium_protocol.trim()
                                != src.amnezia_premium_protocol.trim()
                            || p.amnezia_premium_countries != src.amnezia_premium_countries
                            || p.amnezia_premium_endpoint.trim()
                                != src.amnezia_premium_endpoint.trim()
                    });
                    if !src.amnezia_premium_key.trim().is_empty()
                        && (src.cached_nodes.is_empty() || key_changed)
                    {
                        subs_to_refresh.push(src.id.clone());
                    }
                }
                if !src.proxy_links.is_empty() {
                    if let Err(err) = validate_source_proxy_links(&src.proxy_links) {
                        return send_err(stream, 400, &err.to_string()).await;
                    }
                    if src.source_type == "proxy_links" {
                        let active_links: std::collections::HashSet<&str> = src
                            .proxy_links
                            .iter()
                            .map(|s| s.trim())
                            .filter(|s| !s.is_empty())
                            .collect();
                        src.cached_nodes.retain(|n| {
                            let uri = n.raw_uri.trim();
                            uri.is_empty()
                                || uri.starts_with("json:")
                                || active_links.contains(uri)
                        });
                    }
                    if src.cached_nodes.is_empty() {
                        inline_links_to_parse.push((src_idx, src.proxy_links.clone()));
                    }
                } else if src.source_type == "proxy_links" {
                    src.cached_nodes.clear();
                } else if src.source_type == "subscription" {
                    let prev_opt = prev_sources.get(&src.id);
                    let fetch_changed = prev_opt.is_some_and(|prev| {
                        crate::store::subscription_fetch_settings_changed(prev, src)
                    });
                    if !src.auto_user_agent || fetch_changed {
                        src.sub_preferred_user_agent.clear();
                    }
                    if src.enabled
                        && !src.subscription_urls.is_empty()
                        && (src.cached_nodes.is_empty() || fetch_changed)
                    {
                        subs_to_refresh.push(src.id.clone());
                    }
                }
            }
            for (src_idx, links) in inline_links_to_parse {
                let mut taken_tags = std::collections::HashSet::new();
                for link_or_b64 in &links {
                    if let Ok(nodes) = core.parse_subscription_payload_via_core(link_or_b64).await {
                        let trimmed_link = link_or_b64.trim();
                        for mut node in nodes {
                            if !trimmed_link.is_empty()
                                && CoreManager::should_overwrite_proxy_link_raw_uri(&node.raw_uri)
                            {
                                node.raw_uri = trimmed_link.to_string();
                            }
                            crate::config_gen::assign_unique_node_tag(&mut node, &mut taken_tags);
                            candidate.outbound_sources[src_idx].cached_nodes.push(node);
                        }
                    }
                }
                candidate.outbound_sources[src_idx].last_updated_unix = unix_now_secs();
            }
            core.resolve_uncached_sources_via_core(&mut candidate).await;
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    #[cfg(feature = "warp-auto")]
                    {
                        let d_now = state.data.read().await;
                        crate::warp_auto::prune_orphan_state_files(state, &d_now);
                    }
                    for sid in &subs_to_refresh {
                        let _ = core.refresh_subscription_source(sid).await;
                    }
                    let _ = core.apply_or_reload().await;
                    send_plan_ok(stream, &plan).await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/settings/save") | ("POST", "/api/agent/v1/config/set") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_only_err(stream, 400, "invalid json").await;
            };
            let mut candidate = state.data.read().await.clone();
            let prev_update_channel = crate::updater::normalize_update_channel(
                &candidate.settings.component_update_channel,
            );
            #[cfg(feature = "stream")]
            let prev_stream_enabled = candidate.settings.stream_enabled;
            match apply_settings_save_payload(&candidate.settings, &val) {
                Ok(updated) => candidate.settings = updated,
                Err(err) => {
                    return send_err(stream, 400, &err.to_string()).await;
                }
            }
            #[cfg(feature = "stream")]
            let next_stream_enabled = candidate.settings.stream_enabled;
            let new_port = candidate.settings.listen_port;
            let new_base = candidate.settings.web_base_path.clone();
            let new_launcher_url = candidate.settings.luci_launcher_url.clone();
            let new_launcher_auto_open = candidate.settings.luci_launcher_auto_open;
            let next_update_channel = crate::updater::normalize_update_channel(
                &candidate.settings.component_update_channel,
            );
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    if next_update_channel != prev_update_channel {
                        crate::updater::invalidate_all_update_caches();
                    }
                    #[cfg(feature = "stream")]
                    if next_stream_enabled != prev_stream_enabled {
                        crate::stream_mgr::sync_stream_enabled_state(state, next_stream_enabled)
                            .await;
                    }
                    #[cfg(feature = "monitoring-full")]
                    {
                        let _ = crate::temp_overrides::process_watchdog_sweep(
                            core,
                            crate::store::unix_now_secs(),
                        )
                        .await;
                    }
                    if !crate::platform::is_entware() {
                        ubus_bridge::sync_router_luci_launcher(
                            new_port,
                            &new_base,
                            &new_launcher_url,
                            new_launcher_auto_open,
                        )
                        .await;
                    }
                    let _ = core.apply_or_reload().await;
                    send_plan_ok(stream, &plan).await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/sections/save") => {
            let mut candidate = state.data.read().await.clone();
            let existing = serde_json::from_slice::<Value>(body)
                .ok()
                .and_then(|v| v.get("id").and_then(Value::as_str).map(String::from))
                .and_then(|id| candidate.sections.iter().find(|s| s.id == id).cloned());
            #[cfg(feature = "monitoring-full")]
            let prev_active_tag = existing
                .as_ref()
                .map(|s| s.active_selected_tag.trim().to_string());
            let sec = match apply_section_save_payload(existing.as_ref(), body) {
                Ok(s) => s,
                Err(err) => {
                    return send_err(stream, 400, &err.to_string()).await;
                }
            };
            #[cfg(feature = "monitoring-full")]
            let saved_sec_id = sec.id.clone();
            #[cfg(feature = "monitoring-full")]
            let active_changed = prev_active_tag
                .as_deref()
                .is_some_and(|prev| prev != sec.active_selected_tag.trim());
            if let Some(slot) = candidate.sections.iter_mut().find(|s| s.id == sec.id) {
                *slot = sec;
            } else {
                candidate.sections.push(sec);
            }
            core.resolve_uncached_sources_via_core(&mut candidate).await;
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    #[cfg(feature = "monitoring-full")]
                    {
                        if active_changed {
                            let _ = crate::temp_overrides::cancel_override_for_state(
                                state,
                                &saved_sec_id,
                            );
                        }
                        let _ = crate::temp_overrides::process_watchdog_sweep(
                            core,
                            crate::store::unix_now_secs(),
                        )
                        .await;
                    }
                    let _ = core.apply_or_reload().await;
                    send_plan_ok(stream, &plan).await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/sections/delete") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_only_err(stream, 400, "invalid json").await;
            };
            let id = val.get("id").and_then(Value::as_str).unwrap_or("");
            let mut candidate = state.data.read().await.clone();
            candidate.sections.retain(|s| s.id != id);
            candidate.cleanup_dangling_section_refs(id);
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    #[cfg(feature = "monitoring-full")]
                    {
                        let _ = crate::temp_overrides::cancel_override_for_state(state, id);
                    }
                    let _ = core.apply_or_reload().await;
                    send_plan_ok(stream, &plan).await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/sections/select-node") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_only_err(stream, 400, "invalid json").await;
            };
            let section_id = val.get("section_id").and_then(Value::as_str).unwrap_or("");
            let tag = val
                .get("tag")
                .or_else(|| val.get("node_tag"))
                .and_then(Value::as_str)
                .unwrap_or("");
            match core.select_section_node(section_id, tag).await {
                Ok(()) => {
                    let cur = state.data.read().await.clone();
                    ubus_bridge::sync_from_store_to_json_and_cache(&cur);
                    send_ok(stream).await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        #[cfg(feature = "monitoring-full")]
        ("GET", "/api/routing/temp-overrides") => {
            let list = crate::temp_overrides::list_active_overrides(state).await;
            send_json(stream, 200, &json!({"ok": true, "overrides": list})).await
        }
        #[cfg(feature = "monitoring-full")]
        ("POST", "/api/routing/temp-overrides") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_err(stream, 400, "invalid json").await;
            };
            let section_id = val
                .get("section_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let target_tag = val
                .get("target_tag")
                .or_else(|| val.get("tag"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let ttl_secs = match crate::temp_overrides::parse_ttl_secs_json(val.get("ttl_secs")) {
                Ok(v) => v,
                Err(err) => {
                    return send_err(stream, 400, &err.to_string()).await;
                }
            };
            let reason = val
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("panel_temp_override");
            match crate::temp_overrides::set_temp_override(
                core, section_id, target_tag, ttl_secs, reason,
            )
            .await
            {
                Ok(view) => send_json(stream, 200, &json!({"ok": true, "override": view})).await,
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        #[cfg(feature = "monitoring-full")]
        ("POST", "/api/routing/temp-overrides/clear") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_err(stream, 400, "invalid json").await;
            };
            let section_id = val
                .get("section_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if section_id.is_empty() {
                return send_json(
                    stream,
                    400,
                    &json!({"ok": false, "error": "section_id is required"}),
                )
                .await;
            }
            match crate::temp_overrides::clear_and_revert_temp_override(core, section_id).await {
                Ok(reverted_to) => {
                    send_json(
                        stream,
                        200,
                        &json!({"ok": true, "reverted_to": reverted_to}),
                    )
                    .await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/sections/reorder") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_only_err(stream, 400, "invalid json").await;
            };
            let id = val.get("id").and_then(Value::as_str).unwrap_or("");
            let dir = val.get("dir").and_then(Value::as_i64).unwrap_or(0);
            let to_index = val.get("to_index").and_then(Value::as_u64);
            let mut candidate = state.data.read().await.clone();
            if let Some(idx) = candidate.sections.iter().position(|s| s.id == id) {
                let max_idx = candidate.sections.len().saturating_sub(1);
                let new_idx = if let Some(target) = to_index {
                    (target as usize).min(max_idx)
                } else {
                    (idx as isize + dir as isize).clamp(0, max_idx as isize) as usize
                };
                if new_idx != idx {
                    let item = candidate.sections.remove(idx);
                    candidate.sections.insert(new_idx, item);
                }
            }
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    let core_c = Arc::clone(core);
                    tokio::spawn(async move {
                        let _ = core_c.apply_or_reload().await;
                    });
                    send_plan_ok(stream, &plan).await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/sections/rebuild-preview") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_only_err(stream, 400, "invalid json").await;
            };
            let id = val.get("id").and_then(Value::as_str).unwrap_or("").trim();
            let opts = super::section_rebuild::SectionRebuildOptions::from_json(&val);
            let snap = state.data.read().await.clone();
            match super::section_rebuild::build_section_rebuild_preview(&snap, id, &opts) {
                Ok(preview) => send_json(stream, 200, &preview).await,
                Err(e) => {
                    let code = if e == "section not found" { 404 } else { 400 };
                    send_err(stream, code, &e).await
                }
            }
        }
        ("POST", "/api/sections/rebuild-apply") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_only_err(stream, 400, "invalid json").await;
            };
            let id = val.get("id").and_then(Value::as_str).unwrap_or("").trim().to_string();
            let opts = super::section_rebuild::SectionRebuildOptions::from_json(&val);
            let mut candidate = state.data.read().await.clone();
            let (new_id, rewired_count) =
                match super::section_rebuild::apply_section_rebuild_to_store(&mut candidate, &id, &opts) {
                    Ok(res) => res,
                    Err(e) => {
                        let code = if e == "section not found" { 404 } else { 400 };
                        return send_err(stream, code, &e).await;
                    }
                };
            core.resolve_uncached_sources_via_core(&mut candidate).await;
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    let _ = core.apply_or_reload().await;
                    send_json(
                        stream,
                        200,
                        &json!({
                            "ok": true,
                            "old_id": id,
                            "new_id": new_id,
                            "rewired_count": rewired_count,
                            "plan": plan,
                        }),
                    )
                    .await
                }
                Err(e) => send_err(stream, 400, &e.to_string()).await,
            }
        }
        ("POST", "/api/agent/v1/section/toggle") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_only_err(stream, 400, "invalid json").await;
            };
            let id = val
                .get("id")
                .or_else(|| val.get("section_id"))
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if id.is_empty() {
                return send_only_err(stream, 400, "missing id or section_id").await;
            }
            let mut candidate = state.data.read().await.clone();
            let Some(sec) = candidate.sections.iter_mut().find(|s| s.id == id) else {
                return send_only_err(stream, 404, &format!("section not found: {id}")).await;
            };
            sec.enabled = val
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(!sec.enabled);
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    #[cfg(feature = "monitoring-full")]
                    {
                        let _ = crate::temp_overrides::process_watchdog_sweep(
                            core,
                            crate::store::unix_now_secs(),
                        )
                        .await;
                    }
                    let _ = core.apply_or_reload().await;
                    send_plan_ok(stream, &plan).await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/conditions/save") => {
            let Ok(cond) = crate::store::from_json_slice_deduped::<TrafficCondition>(
                body,
                crate::store::CONDITION_ALIAS_PAIRS,
            ) else {
                return send_only_err(stream, 400, "invalid condition").await;
            };
            let mut candidate = state.data.read().await.clone();
            if let Some(existing) = candidate.conditions.iter_mut().find(|c| c.id == cond.id) {
                *existing = cond;
            } else {
                candidate.conditions.push(cond);
            }
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    let _ = core.apply_or_reload().await;
                    send_plan_ok(stream, &plan).await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/conditions/delete") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_only_err(stream, 400, "invalid json").await;
            };
            let id = val.get("id").and_then(Value::as_str).unwrap_or("");
            let mut candidate = state.data.read().await.clone();
            candidate.conditions.retain(|c| c.id != id);
            for sec in &mut candidate.sections {
                sec.condition_refs.retain(|r| r != id);
            }
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    let _ = core.apply_or_reload().await;
                    send_plan_ok(stream, &plan).await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/sources/save") => {
            let Ok(mut src) = crate::store::from_json_slice_deduped::<OutboundSource>(
                body,
                crate::store::SOURCE_ALIAS_PAIRS,
            ) else {
                return send_only_err(stream, 400, "invalid source").await;
            };
            let prev_source_opt = {
                let cur = state.data.read().await;
                cur.outbound_sources.iter().find(|s| s.id == src.id).cloned()
            };
            preserve_redacted_source_secrets(&mut src, prev_source_opt.as_ref());
            #[cfg(feature = "warp-auto")]
            if src.source_type == "warp_auto" {
                let raw_custom = src.warp_auto_check_custom_url.trim();
                if !raw_custom.is_empty()
                    && let Err(err) = crate::warp_auto::validate_custom_probe_url(raw_custom)
                {
                    return send_err(stream, 400, &err.to_string()).await;
                }
                if let Err(err) = crate::warp_auto::validate_warp_auto_overrides(&src) {
                    return send_err(stream, 400, &err.to_string()).await;
                }
            }
            let mut cleared_inline_nodes = false;
            if src.source_type != "fptn" {
                if !src.proxy_links.is_empty() {
                    if let Err(err) = validate_source_proxy_links(&src.proxy_links) {
                        return send_err(stream, 400, &err.to_string()).await;
                    }
                    src.cached_nodes.clear();
                    cleared_inline_nodes = true;
                    let mut taken_tags = std::collections::HashSet::new();
                    for link_or_b64 in &src.proxy_links {
                        if let Ok(nodes) = core.parse_subscription_payload_via_core(link_or_b64).await {
                            let trimmed_link = link_or_b64.trim();
                            for mut node in nodes {
                                if !trimmed_link.is_empty()
                                    && CoreManager::should_overwrite_proxy_link_raw_uri(&node.raw_uri)
                                {
                                    node.raw_uri = trimmed_link.to_string();
                                }
                                crate::config_gen::assign_unique_node_tag(&mut node, &mut taken_tags);
                                src.cached_nodes.push(node);
                            }
                        }
                    }
                } else if prev_source_opt
                    .as_ref()
                    .is_some_and(|p| !p.proxy_links.is_empty())
                {
                    src.cached_nodes.clear();
                    cleared_inline_nodes = true;
                }
            }
            if matches!(
                src.source_type.as_str(),
                "amnezia_config" | "openvpn" | "fptn" | "wdtt" | "csqtt"
            ) {
                let raw_changed = prev_source_opt.as_ref().is_some_and(|p| {
                    p.amnezia_configs != src.amnezia_configs
                        || p.amnezia_conf_text != src.amnezia_conf_text
                        || p.openvpn_config != src.openvpn_config
                        || p.fptn_access_token != src.fptn_access_token
                        || p.proxy_links != src.proxy_links
                        || p.csqtt_uri != src.csqtt_uri
                        || p.csqtt_server != src.csqtt_server
                        || p.server != src.server
                });
                if raw_changed {
                    src.cached_nodes.clear();
                    cleared_inline_nodes = true;
                }
                core.resolve_source_via_core(&mut src).await;
            }
            if src.source_type == "subscription" && !src.auto_user_agent {
                src.sub_preferred_user_agent.clear();
            }
            let mut sub_needs_refresh = src.enabled
                && src.source_type == "subscription"
                && !src.subscription_urls.is_empty()
                && src.cached_nodes.is_empty();
            let src_id = src.id.clone();
            let mut candidate = state.data.read().await.clone();
            let mut amnezia_needs_sync = false;
            if let Some(existing) = candidate
                .outbound_sources
                .iter_mut()
                .find(|s| s.id == src.id)
            {
                if src.source_type == "amnezia_premium" {
                    preserve_redacted_amnezia_fields(&mut src, Some(existing));
                    src.amnezia_premium_countries =
                        crate::amnezia_premium::normalize_selected_countries(
                            &src.amnezia_premium_countries,
                        )
                        .into_iter()
                        .take(crate::amnezia_premium::MAX_AMNEZIA_SYNC_COUNTRIES)
                        .collect();
                    crate::amnezia_premium::ensure_amnezia_credentials(&mut src);
                    let cfg_changed = existing.amnezia_premium_key.trim()
                        != src.amnezia_premium_key.trim()
                        || existing.amnezia_premium_protocol.trim()
                            != src.amnezia_premium_protocol.trim()
                        || existing.amnezia_premium_countries != src.amnezia_premium_countries
                        || existing.amnezia_premium_endpoint.trim()
                            != src.amnezia_premium_endpoint.trim();
                    if src.amnezia_premium_meta.is_none() && !cfg_changed {
                        src.amnezia_premium_meta = existing.amnezia_premium_meta.clone();
                    }
                    amnezia_needs_sync = src.enabled
                        && !src.amnezia_premium_key.trim().is_empty()
                        && (cfg_changed
                            || (src.cached_nodes.is_empty() && existing.cached_nodes.is_empty()));
                } else if src.source_type == "subscription" {
                    let fetch_changed =
                        crate::store::subscription_fetch_settings_changed(existing, &src);
                    if fetch_changed || !src.auto_user_agent {
                        src.sub_preferred_user_agent.clear();
                    }
                    if src.enabled && !src.subscription_urls.is_empty() && fetch_changed {
                        sub_needs_refresh = true;
                    }
                }
                if !cleared_inline_nodes
                    && src.cached_nodes.is_empty()
                    && !existing.cached_nodes.is_empty()
                {
                    src.cached_nodes = existing.cached_nodes.clone();
                }
                if !sub_needs_refresh && !amnezia_needs_sync {
                    src.last_updated_unix = unix_now_secs();
                }
                *existing = src;
            } else {
                if src.source_type == "amnezia_premium" {
                    src.amnezia_premium_countries =
                        crate::amnezia_premium::normalize_selected_countries(
                            &src.amnezia_premium_countries,
                        )
                        .into_iter()
                        .take(crate::amnezia_premium::MAX_AMNEZIA_SYNC_COUNTRIES)
                        .collect();
                    crate::amnezia_premium::ensure_amnezia_credentials(&mut src);
                    amnezia_needs_sync = src.enabled
                        && !src.amnezia_premium_key.trim().is_empty()
                        && src.cached_nodes.is_empty();
                }
                if !sub_needs_refresh && !amnezia_needs_sync {
                    src.last_updated_unix = unix_now_secs();
                }
                candidate.outbound_sources.push(src);
            }
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    if sub_needs_refresh || amnezia_needs_sync {
                        let _ = core.refresh_subscription_source(&src_id).await;
                    }
                    let _ = core.apply_or_reload().await;
                    send_plan_ok(stream, &plan).await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/sources/delete") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_only_err(stream, 400, "invalid json").await;
            };
            let id = val.get("id").and_then(Value::as_str).unwrap_or("");
            let mut candidate = state.data.read().await.clone();
            let deleted_amnezia: Vec<OutboundSource> = candidate
                .outbound_sources
                .iter()
                .filter(|s| {
                    s.id == id
                        && s.source_type == "amnezia_premium"
                        && !s.amnezia_premium_key.trim().is_empty()
                        && !s.amnezia_device_uuid.trim().is_empty()
                })
                .cloned()
                .collect();
            candidate.outbound_sources.retain(|s| s.id != id);
            for sec in &mut candidate.sections {
                sec.outbound_source_refs.retain(|r| r != id);
            }
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    if !deleted_amnezia.is_empty() {
                        let core_clone = Arc::clone(core);
                        tokio::spawn(async move {
                            for ds in deleted_amnezia {
                                let _ = core_clone.revoke_amnezia_premium_source(&ds).await;
                            }
                        });
                    }
                    #[cfg(feature = "warp-auto")]
                    {
                        crate::warp_auto::cancel_warp_auto_scan(id);
                        crate::warp_auto::delete_warp_auto_state(state, id);
                    }
                    let _ = core.apply_or_reload().await;
                    send_plan_ok(stream, &plan).await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/sources/refresh") => {
            let id = serde_json::from_slice::<Value>(body)
                .ok()
                .and_then(|v| v.get("id").and_then(Value::as_str).map(String::from))
                .unwrap_or_default();
            match core.refresh_subscription_source_with_stats(&id).await {
                Ok(stats) => {
                    let cur = state.data.read().await.clone();
                    ubus_bridge::sync_from_store_to_json_and_cache(&cur);
                    send_json(
                        stream,
                        200,
                        &json!({
                            "ok": true,
                            "updated": stats.updated_sources,
                            "accepted": stats.accepted,
                            "skipped": stats.skipped
                        }),
                    )
                    .await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/sources/benchmark") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let target = val
                .get("id")
                .or_else(|| val.get("url"))
                .or_else(|| val.get("target"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let probe_url = val
                .get("probe_url")
                .or_else(|| val.get("url_probe"))
                .and_then(Value::as_str);
            let rounds = val.get("rounds").and_then(Value::as_u64).map(|n| n as u32);
            let timeout_ms = val.get("timeout_ms").and_then(Value::as_u64);
            let concurrency = val
                .get("concurrency")
                .and_then(Value::as_u64)
                .map(|n| n as u32);
            let download_url = val.get("download_url").and_then(Value::as_str);
            let download_bytes = val.get("download_bytes").and_then(Value::as_u64);
            let top = val.get("top").and_then(Value::as_u64).map(|n| n as u32);
            match core
                .benchmark_subscription_cli_json(
                    target,
                    probe_url,
                    rounds,
                    timeout_ms,
                    concurrency,
                    download_url,
                    download_bytes,
                    top,
                )
                .await
            {
                Ok(rep) => send_json(stream, 200, &rep).await,
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/sources/warp-register") => match core.register_warp_source().await {
            Ok(val) => {
                let cur = state.data.read().await.clone();
                ubus_bridge::sync_from_store_to_json_and_cache(&cur);
                send_json(stream, 200, &val).await
            }
            Err(e) => send_err(stream, 400, &e.to_string()).await,
        },
        ("POST", "/api/outbounds/amnezia-premium/inspect") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_err(stream, 400, "invalid json").await;
            };
            let raw_key = val
                .get("key")
                .or_else(|| val.get("amnezia_premium_key"))
                .or_else(|| val.get("uri"))
                .or_else(|| val.get("vpn_uri"))
                .or_else(|| val.get("raw"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let endpoint_ov = val
                .get("endpoint")
                .or_else(|| val.get("amnezia_premium_endpoint"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let pubkey_ov = val
                .get("public_key")
                .or_else(|| val.get("amnezia_premium_public_key"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let fetch_account = val
                .get("fetch_account")
                .or_else(|| val.get("live"))
                .or_else(|| val.get("query_account"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let insecure = val
                .get("insecure")
                .or_else(|| val.get("subscription_insecure"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let source_id = val
                .get("source_id")
                .or_else(|| val.get("id"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let req_device_uuid = val
                .get("device_uuid")
                .or_else(|| val.get("amnezia_device_uuid"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let existing_device_uuid = if req_device_uuid.is_some() {
                req_device_uuid
            } else if let Some(sid) = source_id {
                let d = state.data.read().await;
                d.outbound_sources
                    .iter()
                    .find(|s| s.id == sid)
                    .map(|s| s.amnezia_device_uuid.trim().to_string())
                    .filter(|s| !s.is_empty())
            } else {
                None
            };
            let res = if fetch_account {
                crate::amnezia_premium::fetch_live_account_preview_with_device(
                    core,
                    raw_key,
                    endpoint_ov,
                    pubkey_ov,
                    existing_device_uuid.as_deref(),
                    None,
                    None,
                    insecure,
                )
                .await
            } else {
                crate::amnezia_premium::inspect_amnezia_premium_key(raw_key, endpoint_ov, pubkey_ov)
            };
            match res {
                Ok(out) => send_json(stream, 200, &out).await,
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/outbounds/amnezia-premium/sync") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let req_id = val
                .get("id")
                .or_else(|| val.get("source_id"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let rotate_device = val
                .get("rotate_device")
                .and_then(Value::as_bool)
                .unwrap_or(false);

            if req_id.is_empty() {
                let target_ids: Vec<String> = {
                    let d = state.data.read().await;
                    d.outbound_sources
                        .iter()
                        .filter(|s| s.enabled && s.source_type == "amnezia_premium")
                        .map(|s| s.id.clone())
                        .collect()
                };
                if target_ids.is_empty() {
                    return send_json(
                        stream,
                        400,
                        &json!({"ok": false, "error": "no enabled amnezia_premium sources found"}),
                    )
                    .await;
                }
                let mut reports = Vec::new();
                let mut errors = Vec::new();
                for sid in target_ids {
                    match core.sync_amnezia_premium_source_by_id(&sid).await {
                        Ok(rep) => reports.push(rep),
                        Err(e) => errors.push(json!({"source_id": sid, "error": e.to_string()})),
                    }
                }
                let status = if reports.is_empty() { 400 } else { 200 };
                return send_json(
                    stream,
                    status,
                    &json!({
                        "ok": !reports.is_empty(),
                        "synced": reports,
                        "errors": errors,
                    }),
                )
                .await;
            }

            let old_for_revoke = {
                let mut candidate = state.data.read().await.clone();
                let Some(slot) = candidate
                    .outbound_sources
                    .iter_mut()
                    .find(|s| s.id == req_id)
                else {
                    return send_json(
                        stream,
                        400,
                        &json!({"ok": false, "error": format!("Source '{req_id}' not found")}),
                    )
                    .await;
                };
                if slot.source_type != "amnezia_premium" {
                    return send_json(
                        stream,
                        400,
                        &json!({"ok": false, "error": format!("Source '{req_id}' is not amnezia_premium")}),
                    )
                    .await;
                }
                let prev_clone = slot.clone();
                let mut changed = false;
                if let Some(k) = val
                    .get("key")
                    .or_else(|| val.get("amnezia_premium_key"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != "[REDACTED]")
                {
                    slot.amnezia_premium_key = k.to_string();
                    changed = true;
                }
                if let Some(p) = val
                    .get("protocol")
                    .or_else(|| val.get("amnezia_premium_protocol"))
                    .and_then(Value::as_str)
                {
                    slot.amnezia_premium_protocol = p.trim().to_string();
                    changed = true;
                }
                if let Some(raw_countries) = val
                    .get("countries")
                    .or_else(|| val.get("amnezia_premium_countries"))
                {
                    let parsed_raw: Vec<String> = match raw_countries {
                        Value::Array(arr) => arr
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect(),
                        Value::String(s) => vec![s.clone()],
                        _ => Vec::new(),
                    };
                    slot.amnezia_premium_countries =
                        crate::amnezia_premium::normalize_selected_countries(&parsed_raw)
                            .into_iter()
                            .take(crate::amnezia_premium::MAX_AMNEZIA_SYNC_COUNTRIES)
                            .collect();
                    changed = true;
                }
                if let Some(ep) = val
                    .get("endpoint")
                    .or_else(|| val.get("amnezia_premium_endpoint"))
                    .and_then(Value::as_str)
                {
                    slot.amnezia_premium_endpoint = ep.trim().to_string();
                    changed = true;
                }
                if let Some(pk) = val
                    .get("public_key")
                    .or_else(|| val.get("amnezia_premium_public_key"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| *s != "[REDACTED]")
                {
                    slot.amnezia_premium_public_key = pk.to_string();
                    changed = true;
                }
                if rotate_device {
                    slot.amnezia_device_uuid.clear();
                    slot.amnezia_wg_privkey.clear();
                    slot.amnezia_xray_uuid.clear();
                    changed = true;
                }
                if changed && let Err(e) = commit_and_sync(state, candidate).await {
                    return send_err(stream, 400, &e.to_string()).await;
                }
                rotate_device.then_some(prev_clone)
            };

            if let Some(prev_src) = old_for_revoke
                && !prev_src.amnezia_device_uuid.trim().is_empty()
                && !prev_src.amnezia_premium_key.trim().is_empty()
            {
                let _ = core.revoke_amnezia_premium_source(&prev_src).await;
            }

            match core.sync_amnezia_premium_source_by_id(&req_id).await {
                Ok(report) => {
                    send_json(
                        stream,
                        200,
                        &json!({
                            "ok": true,
                            "source_id": report.source_id,
                            "node_count": report.node_count,
                            "locations": report.locations,
                            "protocols": report.protocols,
                            "account": {
                                "subscription_status": report.meta.subscription_status,
                                "end_date": report.meta.end_date,
                                "expire_unix": report.meta.expire_unix,
                                "active_device_count": report.meta.active_device_count,
                                "max_device_count": report.meta.max_device_count,
                            },
                            "meta": report.meta,
                            "warnings": report.warnings,
                        }),
                    )
                    .await
                }
                Err(e) => {
                    let meta = {
                        let d = state.data.read().await;
                        d.outbound_sources
                            .iter()
                            .find(|s| s.id == req_id)
                            .and_then(|s| s.amnezia_premium_meta.clone())
                    };
                    send_json(
                        stream,
                        400,
                        &json!({
                            "ok": false,
                            "error": e.to_string(),
                            "meta": meta,
                        }),
                    )
                    .await
                }
            }
        }
        ("GET", "/api/warp-auto/status") => {
            #[cfg(not(feature = "warp-auto"))]
            {
                let _ = query;
                send_requires_full(stream).await
            }
            #[cfg(feature = "warp-auto")]
            {
                let source_id = query.split('&').find_map(|pair| {
                    let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                    if k == "id" {
                        let dec = percent_decode_query_val(v);
                        let trimmed = dec.trim();
                        (!trimmed.is_empty()).then(|| trimmed.to_string())
                    } else {
                        None
                    }
                });
                let res = crate::warp_auto::get_public_status(state, source_id.as_deref()).await;
                send_json(stream, 200, &res).await
            }
        }
        ("POST", "/api/warp-auto/scan") => {
            #[cfg(not(feature = "warp-auto"))]
            {
                let _ = body;
                send_requires_full(stream).await
            }
            #[cfg(feature = "warp-auto")]
            {
                let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
                let id = val
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let force = val.get("force").and_then(Value::as_bool).unwrap_or(false);
                let async_mode = val.get("async").and_then(Value::as_bool).unwrap_or(false);
                if async_mode {
                    let res = crate::warp_auto::start_warp_auto_scan_async(core, &id, force).await;
                    let code = if res.get("ok").and_then(Value::as_bool) == Some(true) {
                        200
                    } else {
                        400
                    };
                    return send_json(stream, code, &res).await;
                }
                match Box::pin(crate::warp_auto::run_warp_auto_scan_target(
                    core, &id, force,
                ))
                .await
                {
                    Ok(res) => {
                        {
                            let cur = state.data.read().await;
                            ubus_bridge::sync_from_store_to_json_and_cache(&cur);
                        }
                        send_json(stream, 200, &res).await
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        let status = if msg.contains("already in progress") {
                            409
                        } else {
                            400
                        };
                        send_json(stream, status, &json!({"ok": false, "error": msg})).await
                    }
                }
            }
        }
        ("POST", "/api/warp-auto/cancel") => {
            #[cfg(not(feature = "warp-auto"))]
            {
                let _ = body;
                send_requires_full(stream).await
            }
            #[cfg(feature = "warp-auto")]
            {
                let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
                let id = val.get("id").and_then(Value::as_str).unwrap_or("").trim();
                let cancelled = crate::warp_auto::cancel_warp_auto_scan(id);
                send_json(
                    stream,
                    200,
                    &json!({"ok": true, "success": true, "cancelled": cancelled, "source_id": id}),
                )
                .await
            }
        }
        ("POST", "/api/warp-auto/reset") => {
            #[cfg(not(feature = "warp-auto"))]
            {
                let _ = body;
                send_requires_full(stream).await
            }
            #[cfg(feature = "warp-auto")]
            {
                let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
                let id = val.get("id").and_then(Value::as_str).unwrap_or("").trim();
                match Box::pin(crate::warp_auto::reset_warp_auto_scan_results(core, id)).await {
                    Ok(res) => send_json(stream, 200, &res).await,
                    Err(e) => {
                        send_json(
                            stream,
                            400,
                            &json!({"ok": false, "success": false, "error": e.to_string()}),
                        )
                        .await
                    }
                }
            }
        }
        ("POST", "/api/warp-auto/pin") => {
            #[cfg(not(feature = "warp-auto"))]
            {
                let _ = body;
                send_requires_full(stream).await
            }
            #[cfg(feature = "warp-auto")]
            {
                let Ok(val) = serde_json::from_slice::<Value>(body) else {
                    return send_only_err(stream, 400, "invalid json").await;
                };
                let id = val.get("id").and_then(Value::as_str).unwrap_or("").trim();
                let slot_raw = val.get("slot").and_then(Value::as_u64).unwrap_or(0);
                let pinned = val.get("pinned").and_then(Value::as_bool).unwrap_or(true);
                let Ok(slot) = u8::try_from(slot_raw) else {
                    return send_only_err(stream, 400, "invalid slot").await;
                };
                if id.is_empty() || slot == 0 {
                    return send_only_err(stream, 400, "id and slot required").await;
                }
                match Box::pin(crate::warp_auto::set_slot_pinned(core, id, slot, pinned)).await {
                    Ok(st) => {
                        {
                            let cur = state.data.read().await;
                            ubus_bridge::sync_from_store_to_json_and_cache(&cur);
                        }
                        send_json(stream, 200, &json!({"ok": true, "source": st})).await
                    }
                    Err(e) => {
                        send_err(stream, 400, &e.to_string()).await
                    }
                }
            }
        }
        ("GET", "/api/warp-auto/services") => {
            #[cfg(not(feature = "warp-auto"))]
            {
                let _ = query;
                send_requires_full(stream).await
            }
            #[cfg(feature = "warp-auto")]
            {
                let refresh = query.split('&').any(|pair| {
                    let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                    k == "refresh" && matches!(v.trim(), "1" | "true" | "yes")
                });
                let res =
                    Box::pin(crate::warp_auto::get_services_catalog_json(state, refresh)).await;
                send_json(stream, 200, &res).await
            }
        }
        ("POST", "/api/warp-auto/deploy") => {
            #[cfg(not(feature = "warp-auto"))]
            {
                let _ = body;
                send_requires_full(stream).await
            }
            #[cfg(feature = "warp-auto")]
            {
                let Ok(val) = serde_json::from_slice::<Value>(body) else {
                    return send_err(stream, 400, "invalid json").await;
                };
                match Box::pin(crate::warp_auto::deploy_warp_auto_slots(core, &val)).await {
                    Ok(res) => send_json(stream, 200, &res).await,
                    Err(e) => {
                        send_err(stream, 400, &e.to_string()).await
                    }
                }
            }
        }
        ("GET", "/api/warp-auto/export") => {
            #[cfg(not(feature = "warp-auto"))]
            {
                let _ = query;
                send_requires_full(stream).await
            }
            #[cfg(feature = "warp-auto")]
            {
                let source_id = query
                    .split('&')
                    .find_map(|pair| {
                        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                        (k == "id").then(|| percent_decode_query_val(v))
                    })
                    .unwrap_or_default();
                match Box::pin(crate::warp_auto::export_warp_auto_source(state, &source_id)).await {
                    Ok(res) => send_json(stream, 200, &res).await,
                    Err(e) => {
                        send_err(stream, 400, &e.to_string()).await
                    }
                }
            }
        }
        ("GET", "/api/stream/status") => {
            #[cfg(not(feature = "stream"))]
            {
                send_requires_full(stream).await
            }
            #[cfg(feature = "stream")]
            {
                let res = crate::stream_mgr::get_stream_status(state).await;
                send_json(stream, 200, &res).await
            }
        }
        ("POST", "/api/stream/action") => {
            #[cfg(not(feature = "stream"))]
            {
                let _ = body;
                send_requires_full(stream).await
            }
            #[cfg(feature = "stream")]
            {
                let action = serde_json::from_slice::<Value>(body)
                    .ok()
                    .and_then(|v| v.get("action").and_then(Value::as_str).map(str::to_string))
                    .unwrap_or_default();
                match crate::stream_mgr::run_stream_service_action(state, &action).await {
                    Ok(res) => send_json(stream, 200, &res).await,
                    Err(e) => send_err(stream, 400, &e.to_string()).await,
                }
            }
        }
        ("GET", "/api/stream/settings") => {
            #[cfg(not(feature = "stream"))]
            {
                send_requires_full(stream).await
            }
            #[cfg(feature = "stream")]
            {
                let res = crate::stream_mgr::get_stream_settings(state).await;
                send_json(stream, 200, &res).await
            }
        }
        ("POST", "/api/stream/settings") => {
            #[cfg(not(feature = "stream"))]
            {
                let _ = body;
                send_requires_full(stream).await
            }
            #[cfg(feature = "stream")]
            {
                let parsed = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
                match crate::stream_mgr::save_stream_settings(state, core, &parsed).await {
                    Ok(res) => send_json(stream, 200, &res).await,
                    Err(e) => send_err(stream, 400, &e.to_string()).await,
                }
            }
        }
        ("GET", "/api/tv-skip/status") => {
            #[cfg(not(feature = "tv-skip"))]
            {
                send_requires_full(stream).await
            }
            #[cfg(feature = "tv-skip")]
            {
                let res = crate::tv_skip::get_status(state).await;
                send_json(stream, 200, &res).await
            }
        }
        ("POST", "/api/tv-skip/action") => {
            #[cfg(not(feature = "tv-skip"))]
            {
                let _ = body;
                send_requires_full(stream).await
            }
            #[cfg(feature = "tv-skip")]
            {
                let action = serde_json::from_slice::<Value>(body)
                    .ok()
                    .and_then(|v| v.get("action").and_then(Value::as_str).map(str::to_string))
                    .unwrap_or_default();
                match crate::tv_skip::run_action(state, &action).await {
                    Ok(res) => send_json(stream, 200, &res).await,
                    Err(e) => send_err(stream, 400, &e.to_string()).await,
                }
            }
        }
        ("POST", "/api/tv-skip/settings") => {
            #[cfg(not(feature = "tv-skip"))]
            {
                let _ = body;
                send_requires_full(stream).await
            }
            #[cfg(feature = "tv-skip")]
            {
                let parsed = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
                match crate::tv_skip::save_settings(state, &parsed).await {
                    Ok(res) => send_json(stream, 200, &res).await,
                    Err(e) => send_err(stream, 400, &e.to_string()).await,
                }
            }
        }
        ("GET", "/api/tv-skip/discover") => {
            #[cfg(not(feature = "tv-skip"))]
            {
                send_requires_full(stream).await
            }
            #[cfg(feature = "tv-skip")]
            {
                let res = crate::tv_skip::discover_devices().await;
                send_json(stream, 200, &res).await
            }
        }
        ("POST", "/api/tv-skip/pair") => {
            #[cfg(not(feature = "tv-skip"))]
            {
                let _ = body;
                send_requires_full(stream).await
            }
            #[cfg(feature = "tv-skip")]
            {
                let parsed = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
                match crate::tv_skip::pair_device(state, &parsed).await {
                    Ok(res) => send_json(stream, 200, &res).await,
                    Err(e) => send_err(stream, 400, &e.to_string()).await,
                }
            }
        }
        ("POST", "/api/tv-skip/devices/toggle") => {
            #[cfg(not(feature = "tv-skip"))]
            {
                let _ = body;
                send_requires_full(stream).await
            }
            #[cfg(feature = "tv-skip")]
            {
                let parsed = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
                let id = parsed.get("id").and_then(Value::as_str).unwrap_or("");
                let en = parsed
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                match crate::tv_skip::toggle_device(state, id, en).await {
                    Ok(res) => send_json(stream, 200, &res).await,
                    Err(e) => send_err(stream, 400, &e.to_string()).await,
                }
            }
        }
        ("POST", "/api/tv-skip/devices/delete") => {
            #[cfg(not(feature = "tv-skip"))]
            {
                let _ = body;
                send_requires_full(stream).await
            }
            #[cfg(feature = "tv-skip")]
            {
                let parsed = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
                let id = parsed.get("id").and_then(Value::as_str).unwrap_or("");
                match crate::tv_skip::delete_device(state, id).await {
                    Ok(res) => send_json(stream, 200, &res).await,
                    Err(e) => send_err(stream, 400, &e.to_string()).await,
                }
            }
        }
        ("POST", "/api/balancers/save") => {
            let Ok(bal) = crate::store::from_json_slice_deduped::<BalancerConfig>(
                body,
                crate::store::BALANCER_ALIAS_PAIRS,
            ) else {
                return send_only_err(stream, 400, "invalid balancer").await;
            };
            let mut candidate = state.data.read().await.clone();
            if let Some(existing) = candidate.balancers.iter_mut().find(|b| b.id == bal.id) {
                *existing = bal;
            } else {
                candidate.balancers.push(bal);
            }
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    let _ = core.apply_or_reload().await;
                    send_plan_ok(stream, &plan).await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/balancers/delete") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_only_err(stream, 400, "invalid json").await;
            };
            let id = val.get("id").and_then(Value::as_str).unwrap_or("");
            let mut candidate = state.data.read().await.clone();
            candidate.balancers.retain(|b| b.id != id);
            for sec in &mut candidate.sections {
                sec.balancer_refs.retain(|r| r != id);
                let raw_bs = sec.balancer_settings.trim();
                if !raw_bs.is_empty()
                    && let Ok(Value::Object(mut bs_map)) = serde_json::from_str::<Value>(raw_bs)
                    && bs_map.remove(id).is_some()
                {
                    sec.balancer_settings = if bs_map.is_empty() {
                        String::new()
                    } else {
                        Value::Object(bs_map).to_string()
                    };
                }
            }
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    let _ = core.apply_or_reload().await;
                    send_plan_ok(stream, &plan).await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/groups/save") => {
            let Ok(grp) = crate::store::from_json_slice_deduped::<OutboundGroup>(
                body,
                crate::store::GROUP_ALIAS_PAIRS,
            ) else {
                return send_only_err(stream, 400, "invalid outbound group").await;
            };
            let mut candidate = state.data.read().await.clone();
            if let Some(existing) = candidate
                .outbound_groups
                .iter_mut()
                .find(|g| g.id == grp.id)
            {
                *existing = grp;
            } else {
                candidate.outbound_groups.push(grp);
            }
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    let _ = core.apply_or_reload().await;
                    send_plan_ok(stream, &plan).await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/groups/delete") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_only_err(stream, 400, "invalid json").await;
            };
            let id = val.get("id").and_then(Value::as_str).unwrap_or("");
            let mut candidate = state.data.read().await.clone();
            candidate.outbound_groups.retain(|g| g.id != id);
            for sec in &mut candidate.sections {
                if sec.outbound_group_ref == id {
                    sec.outbound_group_ref.clear();
                }
                sec.outbound_group_refs.retain(|r| r != id);
            }
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    let _ = core.apply_or_reload().await;
                    send_plan_ok(stream, &plan).await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/servers/save") => {
            #[cfg(not(feature = "server-inbounds"))]
            {
                let _ = (body, state, core);
                send_requires_full(stream).await
            }
            #[cfg(feature = "server-inbounds")]
            {
                let Ok(mut srv) = crate::store::from_json_slice_deduped::<InboundServer>(
                    body,
                    crate::store::SERVER_ALIAS_PAIRS,
                ) else {
                    return send_only_err(stream, 400, "invalid inbound server").await;
                };
                let mut candidate = state.data.read().await.clone();
                if let Some(existing) = candidate.servers.iter_mut().find(|s| s.id == srv.id) {
                    if !srv.clients_managed
                        && srv.clients.is_empty()
                        && (existing.clients_managed || !existing.clients.is_empty())
                    {
                        srv.clients_managed = existing.clients_managed;
                        srv.clients = existing.clients.clone();
                    }
                    // Drop stale Mieru port-range when the primary listen_port moves outside it.
                    if srv.protocol.eq_ignore_ascii_case("mieru")
                        && srv.listen_port > 0
                        && !srv.listen_port_range.trim().is_empty()
                        && srv.listen_port_range.trim() == existing.listen_port_range.trim()
                        && !crate::store::port_in_range_spec(
                            srv.listen_port,
                            &srv.listen_port_range,
                        )
                    {
                        srv.listen_port_range.clear();
                    }
                    *existing = srv;
                } else {
                    candidate.servers.push(srv);
                }
                match commit_and_sync(state, candidate).await {
                    Ok(plan) => {
                        let _ = core.apply_or_reload().await;
                        send_plan_ok(stream, &plan).await
                    }
                    Err(e) => {
                        send_err(stream, 400, &e.to_string()).await
                    }
                }
            }
        }
        ("POST", "/api/servers/delete") => {
            #[cfg(not(feature = "server-inbounds"))]
            {
                let _ = (body, state, core);
                send_requires_full(stream).await
            }
            #[cfg(feature = "server-inbounds")]
            {
                let Ok(val) = serde_json::from_slice::<Value>(body) else {
                    return send_only_err(stream, 400, "invalid json").await;
                };
                let id = val.get("id").and_then(Value::as_str).unwrap_or("");
                let mut candidate = state.data.read().await.clone();
                candidate.servers.retain(|s| s.id != id);
                match commit_and_sync(state, candidate).await {
                    Ok(plan) => {
                        let _ = core.apply_or_reload().await;
                        send_plan_ok(stream, &plan).await
                    }
                    Err(e) => {
                        send_err(stream, 400, &e.to_string()).await
                    }
                }
            }
        }
        ("GET", "/api/servers/share") => {
            #[cfg(not(feature = "server-inbounds"))]
            {
                let _ = (query, state, host_hdr);
                send_requires_full(stream).await
            }
            #[cfg(feature = "server-inbounds")]
            {
                let srv_id = query
                    .split('&')
                    .find_map(|p| p.strip_prefix("id="))
                    .unwrap_or("");
                let host_param = query
                    .split('&')
                    .find_map(|p| p.strip_prefix("host="))
                    .map(percent_decode_query_val)
                    .filter(|s| !s.trim().is_empty());
                let awg_ver_param = query
                    .split('&')
                    .find_map(|p| p.strip_prefix("awg_version="))
                    .map(percent_decode_query_val)
                    .filter(|s| !s.trim().is_empty());
                let d = state.data.read().await;
                let Some(srv) = d.servers.iter().find(|s| s.id == srv_id) else {
                    return send_only_err(stream, 404, "server not found").await;
                };
                let mut srv_eff = srv.clone();
                if let Some(ref ver) = awg_ver_param {
                    srv_eff.awg_version = ver.trim().to_string();
                }
                let eff_host = resolve_effective_sub_host(&d, host_hdr);
                let host_for_srv = if let Some(ref h) = host_param {
                    Some(h.as_str())
                } else if srv_eff.public_host.trim().is_empty() {
                    eff_host.as_deref()
                } else {
                    None
                };
                let uri = config_gen::build_server_share_uri(&srv_eff, host_for_srv);
                let wg_conf = if srv_eff.protocol == "awg" || srv_eff.protocol == "wireguard" {
                    config_gen::build_server_wg_conf(&srv_eff, host_for_srv)
                } else {
                    String::new()
                };
                send_json(
                    stream,
                    200,
                    &json!({
                        "ok": true,
                        "id": srv_eff.id,
                        "label": srv_eff.label,
                        "protocol": srv_eff.protocol,
                        "uri": uri,
                        "wg_conf": wg_conf,
                        "sub_url": format!("/sub/{}", d.settings.server_subscription_token),
                    }),
                )
                .await
            }
        }
        ("POST", "/api/servers/auto-configure") => {
            #[cfg(not(feature = "server-inbounds"))]
            {
                let _ = body;
                send_requires_full(stream).await
            }
            #[cfg(feature = "server-inbounds")]
            {
                let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
                let proto = val
                    .get("protocol")
                    .and_then(Value::as_str)
                    .unwrap_or("vless");
                let res = crypto_gen::auto_configure_server(proto);
                send_json(stream, 200, &res).await
            }
        }
        ("GET", "/api/servers/clients") => {
            #[cfg(not(feature = "server-inbounds"))]
            {
                let _ = (query, state, host_hdr);
                send_requires_full(stream).await
            }
            #[cfg(feature = "server-inbounds")]
            {
                let srv_id = query
                    .split('&')
                    .find_map(|p| {
                        p.strip_prefix("server_id=")
                            .or_else(|| p.strip_prefix("id="))
                    })
                    .unwrap_or("");
                core.sync_inbound_client_traffic_from_core(false).await;
                let d = state.data.read().await;
                let Some(srv) = d.servers.iter().find(|s| s.id == srv_id) else {
                    return send_only_err(stream, 404, "server not found").await;
                };
                let traffic_accounting_supported =
                    crate::core_mgr::CoreManager::server_protocol_supports_client_traffic(
                        &srv.protocol,
                    );
                let eff_host = resolve_effective_sub_host(&d, host_hdr);
                let host_for_srv = if srv.public_host.trim().is_empty() {
                    eff_host.as_deref()
                } else {
                    None
                };
                let sub_tok = d.settings.server_subscription_token.trim();
                let is_wg = matches!(srv.protocol.as_str(), "awg" | "wireguard");
                let now_secs = crate::store::unix_now_secs();
                let now_ms = now_secs.saturating_mul(1000);
                let mut active_count = 0usize;
                let clients: Vec<Value> = srv
                    .clients
                    .iter()
                    .map(|c| {
                        let expired = c.expiry_time > 0
                            && if c.expiry_time > 100_000_000_000 {
                                now_ms >= c.expiry_time
                            } else {
                                now_secs >= c.expiry_time
                            };
                        let quota_exceeded = c.total_limit_bytes > 0
                            && c.up.saturating_add(c.down) >= c.total_limit_bytes;
                        let status = if !c.enabled {
                            "disabled"
                        } else if expired {
                            "expired"
                        } else if quota_exceeded {
                            "quota_exceeded"
                        } else {
                            active_count += 1;
                            "active"
                        };
                        let uri = config_gen::build_client_share_uri(srv, c, host_for_srv);
                        let wg_conf = if is_wg {
                            config_gen::build_client_wg_conf(srv, c, host_for_srv)
                        } else {
                            String::new()
                        };
                        let sub_url = if !sub_tok.is_empty() && !c.sub_id.trim().is_empty() {
                            format!("/sub/{}/{}", sub_tok, c.sub_id.trim())
                        } else {
                            String::new()
                        };
                        json!({
                            "id": c.id,
                            "name": c.name,
                            "enabled": c.enabled,
                            "status": status,
                            "uuid": c.uuid,
                            "password": c.password,
                            "flow": c.flow,
                            "sub_id": c.sub_id,
                            "up": c.up,
                            "down": c.down,
                            "traffic_accounting_supported": traffic_accounting_supported,
                            "total_limit_bytes": c.total_limit_bytes,
                            "expiry_time": c.expiry_time,
                            "ip_limit": c.ip_limit,
                            "wg_public_key": c.wg_public_key,
                            "wg_private_key": c.wg_private_key,
                            "wg_client_ip": c.wg_client_ip,
                            "wg_has_private_key": !c.wg_private_key.trim().is_empty(),
                            "wg_conf": wg_conf,
                            "uri": uri,
                            "sub_url": sub_url,
                        })
                    })
                    .collect();
                send_json(
                    stream,
                    200,
                    &json!({
                        "ok": true,
                        "server_id": srv.id,
                        "label": srv.label,
                        "protocol": srv.protocol,
                        "traffic_accounting_supported": traffic_accounting_supported,
                        "awg_local_address": srv.awg_local_address,
                        "clients_managed": srv.clients_managed,
                        "active_count": active_count,
                        "clients": clients,
                    }),
                )
                .await
            }
        }
        ("POST", "/api/servers/clients") => {
            #[cfg(not(feature = "server-inbounds"))]
            {
                let _ = (body, state, core);
                send_requires_full(stream).await
            }
            #[cfg(feature = "server-inbounds")]
            {
                let Ok(val) = serde_json::from_slice::<Value>(body) else {
                    return send_only_err(stream, 400, "invalid json").await;
                };
                let srv_id = val
                    .get("server_id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let mut candidate = state.data.read().await.clone();
                let eff_host = resolve_effective_sub_host(&candidate, host_hdr);
                let Some(srv) = candidate.servers.iter_mut().find(|s| s.id == srv_id) else {
                    return send_only_err(stream, 404, "server not found").await;
                };
                let is_wg = matches!(srv.protocol.as_str(), "awg" | "wireguard");
                if is_wg
                    && !srv.clients_managed
                    && srv.clients.is_empty()
                    && !srv.awg_peer_public_key.trim().is_empty()
                {
                    let legacy_ip = normalize_wg_client_ip(&srv.awg_client_address)
                        .unwrap_or_else(|_| "10.8.0.2/32".to_string());
                    srv.clients.push(crate::store::InboundClient {
                        id: "peer-1".to_string(),
                        name: "Default Peer".to_string(),
                        enabled: true,
                        sub_id: crypto_gen::generate_hex(8),
                        wg_public_key: srv.awg_peer_public_key.trim().to_string(),
                        wg_private_key: srv.awg_client_private_key.trim().to_string(),
                        wg_client_ip: legacy_ip,
                        ..Default::default()
                    });
                }
                let client_val = val.get("client").cloned().unwrap_or_else(|| val.clone());
                let raw_id = client_val
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let client_id = if raw_id.is_empty() {
                    format!("cli_{}", crate::store::unix_now_secs())
                } else {
                    raw_id
                };
                let existing = srv.clients.iter().find(|c| c.id == client_id).cloned();
                let mut next = existing.unwrap_or_else(|| crate::store::InboundClient {
                    id: client_id.clone(),
                    enabled: true,
                    ..Default::default()
                });
                next.id = client_id;
                if let Some(n) = client_val.get("name").and_then(Value::as_str) {
                    next.name = n.trim().to_string();
                }
                if let Some(en) = client_val.get("enabled").and_then(Value::as_bool) {
                    next.enabled = en;
                }
                if let Some(u) = client_val.get("uuid").and_then(Value::as_str) {
                    next.uuid = u.trim().to_string();
                } else if next.uuid.is_empty()
                    && matches!(srv.protocol.as_str(), "vless" | "vmess" | "tuic" | "tewfai")
                {
                    next.uuid = crypto_gen::generate_uuid_v4();
                }
                if let Some(p) = client_val.get("password").and_then(Value::as_str) {
                    next.password = p.to_string();
                } else if next.password.is_empty()
                    && !matches!(
                        srv.protocol.as_str(),
                        "vless" | "vmess" | "awg" | "wireguard"
                    )
                {
                    next.password = crypto_gen::generate_hex(12);
                }
                if let Some(fl) = client_val.get("flow").and_then(Value::as_str) {
                    next.flow = fl.trim().to_string();
                }
                if let Some(sid) = client_val.get("sub_id").and_then(Value::as_str) {
                    let clean_sid: String = sid
                        .trim()
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
                        .collect();
                    next.sub_id = clean_sid;
                }
                if next.sub_id.trim().is_empty() {
                    next.sub_id = crypto_gen::generate_hex(8);
                }
                if let Some(lim) = client_val.get("total_limit_bytes").and_then(Value::as_u64) {
                    next.total_limit_bytes = lim;
                }
                if let Some(exp) = client_val.get("expiry_time").and_then(Value::as_i64) {
                    next.expiry_time = exp;
                }
                if let Some(ipl) = client_val.get("ip_limit").and_then(Value::as_u64) {
                    next.ip_limit = ipl as u32;
                }
                if is_wg {
                    let priv_in = client_val
                        .get("wg_private_key")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    let pub_in = client_val
                        .get("wg_public_key")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty());

                    match (priv_in, pub_in) {
                        (Some(priv_k), maybe_pub) => {
                            let Some(derived_pub) = crypto_gen::derive_wg_public_key(priv_k) else {
                                return send_json(
                                    stream,
                                    400,
                                    &json!({"ok": false, "error": "invalid wg_private_key (expected 32-byte base64 key)"}),
                                )
                                .await;
                            };
                            if let Some(pub_k) = maybe_pub
                                && pub_k != derived_pub
                            {
                                return send_json(
                                    stream,
                                    400,
                                    &json!({"ok": false, "error": "wg_public_key does not match wg_private_key"}),
                                )
                                .await;
                            }
                            next.wg_private_key = priv_k.to_string();
                            next.wg_public_key = derived_pub;
                        }
                        (None, Some(pub_k)) => {
                            if !crypto_gen::is_valid_wg_key(pub_k) {
                                return send_json(
                                    stream,
                                    400,
                                    &json!({"ok": false, "error": "invalid wg_public_key (expected 32-byte base64 key)"}),
                                )
                                .await;
                            }
                            if next.wg_public_key != pub_k {
                                next.wg_private_key.clear();
                            }
                            next.wg_public_key = pub_k.to_string();
                        }
                        (None, None) => {
                            if next.wg_public_key.trim().is_empty() {
                                let kp = crypto_gen::generate_wg_keypair();
                                next.wg_private_key = kp.private_key;
                                next.wg_public_key = kp.public_key;
                            }
                        }
                    }

                    let dup_key = srv.clients.iter().any(|c| {
                        c.id != next.id && c.wg_public_key.trim() == next.wg_public_key.trim()
                    }) || (!srv.awg_server_public_key.trim().is_empty()
                        && srv.awg_server_public_key.trim() == next.wg_public_key.trim());
                    if dup_key {
                        return send_json(
                            stream,
                            400,
                            &json!({"ok": false, "error": "peer public key already exists on this server"}),
                        )
                        .await;
                    }

                    let used_ips: Vec<String> = srv
                        .clients
                        .iter()
                        .filter(|c| c.id != next.id)
                        .map(|c| c.wg_client_ip.clone())
                        .collect();
                    let ip_in = client_val
                        .get("wg_client_ip")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    if let Some(raw_ip) = ip_in {
                        let normalized = match normalize_wg_client_ip(raw_ip) {
                            Ok(v) => v,
                            Err(msg) => {
                                return send_err(stream, 400, &msg.to_string()).await;
                            }
                        };
                        if let Some(v4) = extract_ipv4_host(&normalized) {
                            let server_v4 = extract_ipv4_host(&srv.awg_local_address);
                            if server_v4 == Some(v4) {
                                return send_json(
                                    stream,
                                    400,
                                    &json!({"ok": false, "error": "wg_client_ip conflicts with server tunnel IP"}),
                                )
                                .await;
                            }
                            if used_ips
                                .iter()
                                .filter_map(|u| extract_ipv4_host(u))
                                .any(|u| u == v4)
                            {
                                return send_json(
                                    stream,
                                    400,
                                    &json!({"ok": false, "error": "wg_client_ip is already assigned to another peer"}),
                                )
                                .await;
                            }
                        }
                        next.wg_client_ip = normalized;
                    } else if next.wg_client_ip.trim().is_empty() {
                        match allocate_next_wg_client_ip(&srv.awg_local_address, &used_ips) {
                            Ok(ip) => next.wg_client_ip = ip,
                            Err(msg) => {
                                return send_err(stream, 400, &msg.to_string()).await;
                            }
                        }
                    }
                }
                let host_for_srv = if srv.public_host.trim().is_empty() {
                    eff_host.as_deref()
                } else {
                    None
                };
                let wg_conf = if is_wg {
                    config_gen::build_client_wg_conf(srv, &next, host_for_srv)
                } else {
                    String::new()
                };
                srv.clients_managed = true;
                if let Some(slot) = srv.clients.iter_mut().find(|c| c.id == next.id) {
                    *slot = next.clone();
                } else {
                    srv.clients.push(next.clone());
                }
                match commit_and_sync(state, candidate).await {
                    Ok(plan) => {
                        let _ = core.apply_or_reload().await;
                        send_json(
                            stream,
                            200,
                            &json!({"ok": true, "client": next, "wg_conf": wg_conf, "plan": plan}),
                        )
                        .await
                    }
                    Err(e) => {
                        send_err(stream, 400, &e.to_string()).await
                    }
                }
            }
        }
        ("POST", "/api/servers/clients/delete") => {
            #[cfg(not(feature = "server-inbounds"))]
            {
                let _ = (body, state, core);
                send_requires_full(stream).await
            }
            #[cfg(feature = "server-inbounds")]
            {
                let Ok(val) = serde_json::from_slice::<Value>(body) else {
                    return send_only_err(stream, 400, "invalid json").await;
                };
                let srv_id = val.get("server_id").and_then(Value::as_str).unwrap_or("");
                let cli_id = val.get("client_id").and_then(Value::as_str).unwrap_or("");
                let mut candidate = state.data.read().await.clone();
                let Some(srv) = candidate.servers.iter_mut().find(|s| s.id == srv_id) else {
                    return send_only_err(stream, 404, "server not found").await;
                };
                srv.clients_managed = true;
                srv.clients.retain(|c| c.id != cli_id);
                let remaining = srv.clients.len();
                match commit_and_sync(state, candidate).await {
                    Ok(plan) => {
                        let _ = core.apply_or_reload().await;
                        send_json(
                            stream,
                            200,
                            &json!({"ok": true, "remaining": remaining, "clients_managed": true, "plan": plan}),
                        )
                        .await
                    }
                    Err(e) => {
                        send_err(stream, 400, &e.to_string()).await
                    }
                }
            }
        }
        ("POST", "/api/servers/clients/batch") | ("POST", "/api/server/clients/batch") => {
            #[cfg(not(feature = "server-inbounds"))]
            {
                let _ = (body, state, core);
                send_requires_full(stream).await
            }
            #[cfg(feature = "server-inbounds")]
            {
                handle_server_clients_batch(stream, state, core, body, host_hdr).await
            }
        }
        ("POST", "/api/servers/clients/toggle") => {
            #[cfg(not(feature = "server-inbounds"))]
            {
                let _ = (body, state, core);
                send_requires_full(stream).await
            }
            #[cfg(feature = "server-inbounds")]
            {
                let Ok(val) = serde_json::from_slice::<Value>(body) else {
                    return send_only_err(stream, 400, "invalid json").await;
                };
                let srv_id = val.get("server_id").and_then(Value::as_str).unwrap_or("");
                let cli_id = val.get("client_id").and_then(Value::as_str).unwrap_or("");
                let mut candidate = state.data.read().await.clone();
                let Some(srv) = candidate.servers.iter_mut().find(|s| s.id == srv_id) else {
                    return send_only_err(stream, 404, "server not found").await;
                };
                srv.clients_managed = true;
                let Some(cli) = srv.clients.iter_mut().find(|c| c.id == cli_id) else {
                    return send_only_err(stream, 404, "client not found").await;
                };
                cli.enabled = val
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(!cli.enabled);
                let next_enabled = cli.enabled;
                match commit_and_sync(state, candidate).await {
                    Ok(plan) => {
                        let _ = core.apply_or_reload().await;
                        send_json(
                            stream,
                            200,
                            &json!({"ok": true, "enabled": next_enabled, "plan": plan}),
                        )
                        .await
                    }
                    Err(e) => {
                        send_err(stream, 400, &e.to_string()).await
                    }
                }
            }
        }
        ("POST", "/api/servers/clients/reset-traffic") => {
            #[cfg(not(feature = "server-inbounds"))]
            {
                let _ = (body, state, core);
                send_requires_full(stream).await
            }
            #[cfg(feature = "server-inbounds")]
            {
                let Ok(val) = serde_json::from_slice::<Value>(body) else {
                    return send_only_err(stream, 400, "invalid json").await;
                };
                let srv_id = val.get("server_id").and_then(Value::as_str).unwrap_or("");
                let cli_id = val.get("client_id").and_then(Value::as_str).unwrap_or("");
                core.sync_inbound_client_traffic_from_core(false).await;
                let mut candidate = state.data.read().await.clone();
                let Some(srv) = candidate.servers.iter_mut().find(|s| s.id == srv_id) else {
                    return send_only_err(stream, 404, "server not found").await;
                };
                let Some(cli) = srv.clients.iter_mut().find(|c| c.id == cli_id) else {
                    return send_only_err(stream, 404, "client not found").await;
                };
                cli.up = 0;
                cli.down = 0;
                match commit_and_sync(state, candidate).await {
                    Ok(plan) => {
                        let _ = core.apply_or_reload().await;
                        send_plan_ok(stream, &plan).await
                    }
                    Err(e) => {
                        send_err(stream, 400, &e.to_string()).await
                    }
                }
            }
        }
        ("GET", "/api/servers/sub-wan/status") => {
            #[cfg(not(feature = "server-inbounds"))]
            {
                let _ = state;
                send_requires_full(stream).await
            }
            #[cfg(feature = "server-inbounds")]
            {
                let d = state.data.read().await;
                let report = crate::sub_wan::check_sub_wan_preflight(&d, cfg!(target_os = "linux"));
                send_json(stream, 200, &json!({"ok": true, "sub_wan": report})).await
            }
        }
        ("POST", "/api/servers/sub-wan/apply") => {
            #[cfg(not(feature = "server-inbounds"))]
            {
                let _ = (body, state);
                send_requires_full(stream).await
            }
            #[cfg(feature = "server-inbounds")]
            {
                let Ok(val) = serde_json::from_slice::<Value>(body) else {
                    return send_err(stream, 400, "invalid json").await;
                };
                let mut candidate = state.data.read().await.clone();
                if let Some(en) = val.get("enabled").and_then(Value::as_bool) {
                    candidate.settings.server_sub_wan_enabled = en;
                }
                if let Some(p) = val
                    .get("port")
                    .and_then(Value::as_u64)
                    .and_then(|n| u16::try_from(n).ok())
                {
                    candidate.settings.server_sub_wan_port = p;
                }
                if let Some(dom) = val.get("domain").and_then(Value::as_str) {
                    candidate.settings.server_sub_wan_domain = dom.trim().to_string();
                }
                if let Some(cert) = val.get("cert_path").and_then(Value::as_str) {
                    candidate.settings.server_sub_wan_cert = cert.trim().to_string();
                }
                if let Some(key) = val.get("key_path").and_then(Value::as_str) {
                    candidate.settings.server_sub_wan_key = key.trim().to_string();
                }
                if candidate.settings.server_sub_wan_enabled {
                    let report = crate::sub_wan::check_sub_wan_preflight(
                        &candidate,
                        cfg!(target_os = "linux"),
                    );
                    if !report.ready {
                        return send_json(
                            stream,
                            400,
                            &json!({
                                "ok": false,
                                "error": report.issues.join("; "),
                                "sub_wan": report,
                            }),
                        )
                        .await;
                    }
                }
                let snap = candidate.clone();
                match commit_and_sync(state, candidate).await {
                    Ok(_) => {
                        if let Err(err) = crate::sub_wan::sync_openwrt_sub_wan_uhttpd(&snap).await {
                            return send_err(stream, 500, &err.to_string()).await;
                        }
                        crate::net_stack::sync_openwrt_firewall_rules(&snap).await;
                        let report = crate::sub_wan::check_sub_wan_preflight(
                            &snap,
                            cfg!(target_os = "linux"),
                        );
                        send_json(stream, 200, &json!({"ok": true, "sub_wan": report})).await
                    }
                    Err(e) => {
                        send_err(stream, 400, &e.to_string()).await
                    }
                }
            }
        }
        ("POST", "/api/profiles/save") => {
            #[cfg(not(feature = "parental"))]
            {
                let _ = (body, state, core);
                send_requires_full(stream).await
            }
            #[cfg(feature = "parental")]
            {
                let Ok(prof) = crate::store::from_json_slice_deduped::<ParentalProfile>(
                    body,
                    crate::store::PROFILE_ALIAS_PAIRS,
                ) else {
                    return send_only_err(stream, 400, "invalid profile").await;
                };
                let mut candidate = state.data.read().await.clone();
                if let Some(existing) = candidate.profiles.iter_mut().find(|p| p.id == prof.id) {
                    *existing = prof;
                } else {
                    candidate.profiles.push(prof);
                }
                match commit_and_sync(state, candidate).await {
                    Ok(plan) => {
                        let _ = core.apply_or_reload().await;
                        send_plan_ok(stream, &plan).await
                    }
                    Err(e) => {
                        send_err(stream, 400, &e.to_string()).await
                    }
                }
            }
        }
        ("POST", "/api/profiles/delete") => {
            #[cfg(not(feature = "parental"))]
            {
                let _ = (body, state, core);
                send_requires_full(stream).await
            }
            #[cfg(feature = "parental")]
            {
                let Ok(val) = serde_json::from_slice::<Value>(body) else {
                    return send_only_err(stream, 400, "invalid json").await;
                };
                let id = val.get("id").and_then(Value::as_str).unwrap_or("");
                let mut candidate = state.data.read().await.clone();
                candidate.profiles.retain(|p| p.id != id);
                match commit_and_sync(state, candidate).await {
                    Ok(plan) => {
                        let _ = core.apply_or_reload().await;
                        send_plan_ok(stream, &plan).await
                    }
                    Err(e) => {
                        send_err(stream, 400, &e.to_string()).await
                    }
                }
            }
        }
        ("POST", "/api/schedules/save") => {
            #[cfg(not(feature = "parental"))]
            {
                let _ = (body, state, core);
                send_requires_full(stream).await
            }
            #[cfg(feature = "parental")]
            {
                let Ok(sched) = crate::store::from_json_slice_deduped::<ScheduleRule>(
                    body,
                    crate::store::SCHEDULE_ALIAS_PAIRS,
                ) else {
                    return send_only_err(stream, 400, "invalid schedule").await;
                };
                let mut candidate = state.data.read().await.clone();
                if let Some(existing) = candidate.schedules.iter_mut().find(|s| s.id == sched.id) {
                    *existing = sched;
                } else {
                    candidate.schedules.push(sched);
                }
                match commit_and_sync(state, candidate).await {
                    Ok(plan) => {
                        let _ = core.apply_or_reload().await;
                        send_plan_ok(stream, &plan).await
                    }
                    Err(e) => {
                        send_err(stream, 400, &e.to_string()).await
                    }
                }
            }
        }
        ("POST", "/api/schedules/delete") => {
            #[cfg(not(feature = "parental"))]
            {
                let _ = (body, state, core);
                send_requires_full(stream).await
            }
            #[cfg(feature = "parental")]
            {
                let Ok(val) = serde_json::from_slice::<Value>(body) else {
                    return send_only_err(stream, 400, "invalid json").await;
                };
                let id = val.get("id").and_then(Value::as_str).unwrap_or("");
                let mut candidate = state.data.read().await.clone();
                candidate.schedules.retain(|s| s.id != id);
                match commit_and_sync(state, candidate).await {
                    Ok(plan) => {
                        let _ = core.apply_or_reload().await;
                        send_plan_ok(stream, &plan).await
                    }
                    Err(e) => {
                        send_err(stream, 400, &e.to_string()).await
                    }
                }
            }
        }
        ("POST", "/api/guest-mode/save") => {
            #[cfg(not(feature = "parental"))]
            {
                let _ = (body, state, core);
                send_requires_full(stream).await
            }
            #[cfg(feature = "parental")]
            {
                let mut candidate = state.data.read().await.clone();
                match apply_guest_mode_save_payload(&candidate.guest_mode, body) {
                    Ok(gm) => candidate.guest_mode = gm,
                    Err(err) => {
                        return send_err(stream, 400, &err.to_string()).await;
                    }
                }
                match commit_and_sync(state, candidate).await {
                    Ok(plan) => {
                        let _ = core.apply_or_reload().await;
                        send_plan_ok(stream, &plan).await
                    }
                    Err(e) => {
                        send_err(stream, 400, &e.to_string()).await
                    }
                }
            }
        }
        ("GET", "/api/telegram/status") => {
            #[cfg(not(feature = "tg-bot"))]
            {
                send_requires_full(stream).await
            }
            #[cfg(feature = "tg-bot")]
            {
                let (enabled, running, configured, router_name, bot_proxy_section) = {
                    let d = state.data.read().await;
                    let token_present = !d.telegram.bot_token.trim().is_empty();
                    let admins_present = !d.telegram.admin_ids.is_empty();
                    (
                        d.telegram.enabled,
                        tg_bot::is_bot_effectively_running_parts(
                            d.telegram.enabled,
                            token_present,
                            admins_present,
                        ),
                        token_present && admins_present,
                        d.telegram.router_name.clone(),
                        d.telegram.bot_proxy_section.clone(),
                    )
                };
                send_json(
                    stream,
                    200,
                    &json!({
                        "ok": true,
                        "enabled": enabled,
                        "running": running,
                        "configured": configured,
                        "router_name": router_name,
                        "bot_proxy_section": bot_proxy_section,
                    }),
                )
                .await
            }
        }
        ("POST", "/api/telegram/save") => {
            #[cfg(not(feature = "tg-bot"))]
            {
                let _ = (body, state, core);
                send_requires_full(stream).await
            }
            #[cfg(feature = "tg-bot")]
            {
                let mut candidate = state.data.read().await.clone();
                let tg = match prepare_telegram_save_config(&candidate.telegram, body) {
                    Ok(cfg) => cfg,
                    Err(msg) => {
                        return send_err(stream, 400, &msg.to_string()).await;
                    }
                };
                let proxy_changed =
                    candidate.telegram.bot_proxy_section.trim() != tg.bot_proxy_section.trim();
                candidate.telegram = tg;
                let _saved_tg = &candidate.telegram;
                match commit_and_sync(state, candidate).await {
                    Ok(plan) => {
                        if proxy_changed {
                            let _ = core.apply_or_reload().await;
                        }
                        tg_bot::set_runtime_override(None);
                        tg_bot::notify_bot_wakeup();
                        send_plan_ok(stream, &plan).await
                    }
                    Err(e) => {
                        send_err(stream, 400, &e.to_string()).await
                    }
                }
            }
        }
        ("POST", "/api/telegram/test") => {
            #[cfg(not(feature = "tg-bot"))]
            {
                let _ = state;
                send_requires_full(stream).await
            }
            #[cfg(feature = "tg-bot")]
            match tg_bot::send_test_notification(state).await {
                Ok(sent) => send_json(stream, 200, &json!({"ok": true, "sent": sent})).await,
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/telegram/diagnose") | ("GET", "/api/telegram/diagnose") => {
            #[cfg(not(feature = "tg-bot"))]
            {
                let _ = (state, core);
                send_requires_full(stream).await
            }
            #[cfg(feature = "tg-bot")]
            {
                let report = tg_bot::diagnose_bot_connection(state, core).await;
                send_json(stream, 200, &report).await
            }
        }
        ("GET", "/api/diagnostics/fakeip-check") => {
            let res = diagnostics::run_fakeip_probe(state, true).await;
            send_json(stream, 200, &res).await
        }
        ("GET", "/api/diagnostics/ip-check") => {
            let res = diagnostics::run_fakeip_probe(state, false).await;
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/diagnostics/doctor")
        | ("GET", "/api/diagnostics/doctor")
        | ("GET", "/api/agent/v1/diagnose") => {
            let report = Box::pin(diagnostics::run_local_doctor_with_core(state, core)).await;
            send_json(stream, 200, &json!(report)).await
        }
        ("GET", "/api/diagnostics/fixes-catalog") => {
            let en = {
                let d = state.data.read().await;
                d.settings.lang.eq_ignore_ascii_case("en")
            };
            let items = crate::remediation::catalog_json_for_current_host(en);
            send_json(stream, 200, &json!({ "ok": true, "items": items })).await
        }
        ("POST", "/api/diagnostics/doctor/fix") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let allow_config = val
                .get("allow_config")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let fix_ids: Vec<String> = val
                .get("fix_ids")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            let mode = if !fix_ids.is_empty() {
                crate::remediation::DoctorPlanMode::Selected(fix_ids)
            } else if allow_config {
                crate::remediation::DoctorPlanMode::AllApproved
            } else {
                crate::remediation::DoctorPlanMode::SafeOnly
            };
            let res = Box::pin(crate::remediation::apply_doctor_plan(
                state, core, mode, "api",
            ))
            .await;
            send_json(stream, 200, &json!(res)).await
        }
        ("POST", "/api/diagnostics/ai-doctor") | ("POST", "/api/agent/v1/ai-doctor") => {
            #[cfg(not(feature = "ai-doctor"))]
            {
                let _ = (body, state, core);
                send_requires_full(stream).await
            }
            #[cfg(feature = "ai-doctor")]
            {
                let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
                let q = val.get("query").and_then(Value::as_str);
                let res = Box::pin(ai_doctor::run_ai_doctor_v4(state, core, q)).await;
                send_json(stream, 200, &res).await
            }
        }
        ("POST", "/api/diagnostics/ai-chat") => {
            #[cfg(not(feature = "ai-doctor"))]
            {
                let _ = (body, state, core);
                send_requires_full(stream).await
            }
            #[cfg(feature = "ai-doctor")]
            {
                let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
                let res = Box::pin(ai_doctor::run_ai_chat(state, core, &val)).await;
                send_json(stream, 200, &res).await
            }
        }
        ("POST", "/api/diagnostics/quick-fix")
        | ("POST", "/api/agent/v1/ai-doctor/fix")
        | ("POST", "/api/agent/v1/heal") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let fix_id = extract_quick_fix_id(&val);
            let dry_run = val.get("dry_run").and_then(Value::as_bool).unwrap_or(false);
            let force = val.get("force").and_then(Value::as_bool).unwrap_or(false);
            match Box::pin(diagnostics::apply_quick_fix_verified_with_trigger(
                state, core, &fix_id, dry_run, force, "api",
            ))
            .await
            {
                Ok(res) => send_json(stream, 200, &json!(res)).await,
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("GET", "/api/diagnostics/core-health") => {
            let res = match core.get_core_health().await {
                Ok(mut v) => {
                    if let Some(m) = v.as_object_mut() {
                        m.insert("ok".to_string(), json!(true));
                    }
                    v
                }
                Err(e) => json!({ "ok": false, "error": e.to_string() }),
            };
            send_json(stream, 200, &res).await
        }
        ("GET", "/api/diagnostics/anomalies") => {
            let res = core
                .get_core_anomalies()
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string(), "hosts": [] }));
            send_json(stream, 200, &res).await
        }
        ("GET", "/api/diagnostics/addresses") | ("GET", "/api/addresses") => {
            let fmt = query
                .split('&')
                .find_map(|p| p.strip_prefix("format="))
                .map(|s| s.trim().to_ascii_lowercase())
                .unwrap_or_default();
            if fmt == "hosts" || fmt == "ipset" {
                match core
                    .clash_request_raw("GET", &format!("/tachyon/addresses?format={fmt}"), None)
                    .await
                {
                    Ok(raw) => {
                        send_bytes(stream, 200, "text/plain; charset=utf-8", raw.as_bytes()).await
                    }
                    Err(e) => {
                        let msg = format!("# error: {e}\n");
                        send_bytes(stream, 502, "text/plain; charset=utf-8", msg.as_bytes()).await
                    }
                }
            } else {
                let res = match core.clash_request("GET", "/tachyon/addresses", None).await {
                    Ok(mut v) => {
                        if let Some(m) = v.as_object_mut() {
                            m.insert("ok".to_string(), json!(true));
                        }
                        v
                    }
                    Err(e) => {
                        json!({ "ok": false, "error": e.to_string(), "addresses": [], "counters": {} })
                    }
                };
                send_json(stream, 200, &res).await
            }
        }
        ("DELETE", "/api/diagnostics/addresses")
        | ("DELETE", "/api/addresses")
        | ("POST", "/api/diagnostics/addresses/clear") => {
            let ip_from_query = query
                .split('&')
                .find_map(|p| p.strip_prefix("ip="))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from);
            let ip_from_body = if ip_from_query.is_none() && !body.is_empty() {
                serde_json::from_slice::<Value>(body)
                    .ok()
                    .and_then(|v| {
                        v.get("ip")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .map(String::from)
                    })
                    .filter(|s| !s.is_empty())
            } else {
                None
            };
            let target = match ip_from_query.or(ip_from_body) {
                Some(ip) => format!("/tachyon/addresses?ip={ip}"),
                None => "/tachyon/addresses".to_string(),
            };
            let res = core
                .clash_request("DELETE", &target, None)
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/diagnostics/address-check") | ("POST", "/api/address-check") => {
            let body_str = std::str::from_utf8(body).unwrap_or("{}");
            let req_body = if body_str.trim().is_empty() {
                "{}"
            } else {
                body_str
            };
            let res = core
                .clash_request("POST", "/tachyon/address-check", Some(req_body))
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string(), "results": [] }));
            send_json(stream, 200, &res).await
        }
        ("GET", "/api/diagnostics/desync/domains") | ("GET", "/api/desync/domains") => {
            let res = match core
                .clash_request("GET", "/tachyon/desync/domains", None)
                .await
            {
                Ok(mut v) => {
                    if let Some(m) = v.as_object_mut() {
                        m.insert("ok".to_string(), json!(true));
                    }
                    v
                }
                Err(e) => {
                    json!({ "ok": false, "error": e.to_string(), "domains": [], "recipes": [], "profile": {} })
                }
            };
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/diagnostics/desync/domains") | ("POST", "/api/desync/domains") => {
            let body_str = std::str::from_utf8(body).unwrap_or("{}");
            let req_body = if body_str.trim().is_empty() {
                "{}"
            } else {
                body_str
            };
            let res = core
                .clash_request("POST", "/tachyon/desync/domains", Some(req_body))
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
            send_json(stream, 200, &res).await
        }
        ("DELETE", "/api/diagnostics/desync/domains") | ("DELETE", "/api/desync/domains") => {
            let host_from_query = query
                .split('&')
                .find_map(|p| p.strip_prefix("host="))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from);
            let target = match host_from_query {
                Some(h) => format!("/tachyon/desync/domains?host={h}"),
                None => "/tachyon/desync/domains".to_string(),
            };
            let res = core
                .clash_request("DELETE", &target, None)
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/diagnostics/desync/diagnose") | ("POST", "/api/desync/diagnose") => {
            let body_str = std::str::from_utf8(body).unwrap_or("{}");
            let req_body = if body_str.trim().is_empty() {
                "{}"
            } else {
                body_str
            };
            let res = core
                .clash_request("POST", "/tachyon/desync/diagnose", Some(req_body))
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/diagnostics/desync/probe") | ("POST", "/api/desync/probe") => {
            let body_str = std::str::from_utf8(body).unwrap_or("{}");
            let req_body = if body_str.trim().is_empty() {
                "{}"
            } else {
                body_str
            };
            let res = core
                .clash_request("POST", "/tachyon/desync/probe", Some(req_body))
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/diagnostics/desync/calibrate-ttl")
        | ("POST", "/api/desync/calibrate-ttl") => {
            let body_str = std::str::from_utf8(body).unwrap_or("{}");
            let req_body = if body_str.trim().is_empty() {
                "{}"
            } else {
                body_str
            };
            let res = core
                .clash_request("POST", "/tachyon/desync/calibrate-ttl", Some(req_body))
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
            send_json(stream, 200, &res).await
        }
        ("GET", "/api/desync/checkpoint/status")
        | ("GET", "/api/diagnostics/desync/checkpoint/status") => {
            let res = crate::adaptive_checkpoints::get_adaptive_checkpoint_status(core).await;
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/desync/checkpoint/save")
        | ("POST", "/api/diagnostics/desync/checkpoint/save") => {
            let res = crate::adaptive_checkpoints::sync_adaptive_checkpoint(core, true).await;
            let status = if res.get("ok").and_then(Value::as_bool) == Some(true) {
                200
            } else {
                400
            };
            send_json(stream, status, &res).await
        }
        ("GET", "/api/diagnostics/flight-failures") => {
            let outbound = query.split('&').find_map(|p| p.strip_prefix("outbound="));
            let limit = query
                .split('&')
                .find_map(|p| p.strip_prefix("limit="))
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(25)
                .clamp(1, 100);
            let res = core
                .get_core_flight_filtered(true, outbound, limit)
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string(), "entries": [] }));
            send_json(stream, 200, &res).await
        }
        ("GET", "/api/diagnostics/blackbox") => {
            let items = watchdog::list_blackboxes();
            send_json(stream, 200, &json!({ "ok": true, "items": items })).await
        }
        ("POST", "/api/diagnostics/blackbox/capture") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let reason = val
                .get("reason")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("manual");
            match watchdog::capture_blackbox(state, core, reason).await {
                Ok(summary) => {
                    send_json(stream, 200, &json!({ "ok": true, "blackbox": summary })).await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("GET", "/api/diagnostics/incidents") => {
            let items = diagnostics::load_incidents();
            send_json(stream, 200, &json!({ "ok": true, "items": items })).await
        }
        ("GET", "/api/diagnostics/self-heal/status") => {
            let (mode, enable_watchdog) = {
                let d = state.data.read().await;
                (
                    d.settings.self_heal_mode.clone(),
                    d.settings.enable_watchdog,
                )
            };
            let running = enable_watchdog && !core.is_manually_stopped();
            let live = state.live.read().await.clone();
            let now = crate::store::unix_now_secs();
            let (restarts_10m, active_backoffs): (usize, Vec<Value>) = {
                let wd = core.watchdog.lock().await;
                let r10 = wd
                    .restart_timestamps
                    .iter()
                    .filter(|&&t| now.saturating_sub(t) <= 600)
                    .count();
                (r10, wd.self_heal.active_backoffs_json(now))
            };
            let mut incidents = diagnostics::load_incidents();
            if incidents.len() > 20 {
                incidents = incidents.split_off(incidents.len() - 20);
            }
            send_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "running": running,
                    "enable_watchdog": enable_watchdog,
                    "mode": mode,
                    "watchdog_state": live.watchdog_state,
                    "last_action": live.watchdog_last_action,
                    "last_action_ts": live.watchdog_last_action_ts,
                    "emergency_bypass_active": live.emergency_bypass_active,
                    "emergency_bypass_since": live.emergency_bypass_since,
                    "emergency_bypass_reason": live.emergency_bypass_reason,
                    "flash_writes_1h": live.self_heal_flash_writes_1h,
                    "actions_10m": live.self_heal_actions_10m,
                    "restarts_10m": restarts_10m,
                    "active_backoffs": active_backoffs,
                    "incidents": incidents,
                }),
            )
            .await
        }
        ("POST", "/api/diagnostics/self-heal/reset-backoff") => {
            let cleared = {
                let mut wd = core.watchdog.lock().await;
                let n = wd.self_heal.backoffs.len();
                wd.self_heal.reset_all_backoffs();
                wd.proxy_health_fail_streak = 0;
                n
            };
            send_json(stream, 200, &json!({ "ok": true, "cleared": cleared })).await
        }
        ("POST", "/api/diagnostics/remediation/execute") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let res = Box::pin(execute_remediation_plan(state, core, &val)).await;
            send_json(stream, 200, &res).await
        }
        ("GET", "/api/smart-detect/status") => {
            #[cfg(not(feature = "smart-detect"))]
            {
                let _ = state;
                send_requires_full(stream).await
            }
            #[cfg(feature = "smart-detect")]
            {
                let res = crate::smart_detect::get_status(state).await;
                send_json(stream, 200, &res).await
            }
        }
        ("POST", "/api/smart-detect/probe") => {
            #[cfg(not(feature = "smart-detect"))]
            {
                let _ = (body, state, core);
                send_requires_full(stream).await
            }
            #[cfg(feature = "smart-detect")]
            {
                let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
                let domain = val.get("domain").and_then(Value::as_str).unwrap_or("");
                let apply = val.get("apply").and_then(Value::as_bool).unwrap_or(false);
                match Box::pin(crate::smart_detect::probe_single_domain(
                    state, core, domain, apply,
                ))
                .await
                {
                    Ok(outcome) => {
                        send_json(stream, 200, &json!({ "ok": true, "result": outcome })).await
                    }
                    Err(e) => {
                        send_err(stream, 400, &e.to_string()).await
                    }
                }
            }
        }
        ("POST", "/api/smart-detect/remove") => {
            #[cfg(not(feature = "smart-detect"))]
            {
                let _ = (body, state, core);
                send_requires_full(stream).await
            }
            #[cfg(feature = "smart-detect")]
            {
                let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
                let section_id = val.get("section_id").and_then(Value::as_str).unwrap_or("");
                let domain = val.get("domain").and_then(Value::as_str).unwrap_or("");
                let exclude = val.get("exclude").and_then(Value::as_bool).unwrap_or(false);
                match Box::pin(crate::smart_detect::remove_detected_domain(
                    state, core, section_id, domain, exclude,
                ))
                .await
                {
                    Ok(res) => send_json(stream, 200, &res).await,
                    Err(e) => {
                        send_err(stream, 400, &e.to_string()).await
                    }
                }
            }
        }
        ("POST", "/api/diagnostics/route-explain")
        | ("GET", "/api/agent/v1/route/explain")
        | ("POST", "/api/conditions/trace") => {
            match Box::pin(run_route_trace_checked(state, core, body)).await {
                Ok(res) => send_json(stream, 200, &res).await,
                Err((status, err_resp)) => send_json(stream, status, &err_resp).await,
            }
        }
        ("POST", "/api/diagnostics/dns-bench")
        | ("POST", "/api/dns/benchmark") => {
            let res = diagnostics::run_dns_speed_test().await;
            let best = res
                .first()
                .map(|r| r.server.as_str())
                .unwrap_or("Cloudflare");
            let dns_check = diagnostics::run_dns_check_with_engine(core, "www.youtube.com").await;
            send_json(
                stream,
                200,
                &json!({"recommended": best, "results": res, "engine_dns_check": dns_check}),
            )
            .await
        }
        ("POST", "/api/diagnostics/dns-check") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let dom = val
                .get("domain")
                .and_then(Value::as_str)
                .unwrap_or("www.youtube.com");
            let res = diagnostics::run_dns_check_with_engine(core, dom).await;
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/diagnostics/net-tool") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let tool = val.get("tool").and_then(Value::as_str).unwrap_or("ping");
            let target = val
                .get("target")
                .and_then(Value::as_str)
                .unwrap_or("1.1.1.1");
            let res = diagnostics::run_network_tool(tool, target).await;
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/diagnostics/speedtest/start") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let size_mb = val.get("size_mb").and_then(Value::as_u64).unwrap_or(25);
            let section = val
                .get("section")
                .and_then(Value::as_str)
                .unwrap_or("direct");
            let mirror = val
                .get("mirror")
                .and_then(Value::as_str)
                .unwrap_or("cloudflare");
            let res = diagnostics::start_speedtest_job(state, size_mb, section, mirror).await;
            send_json(stream, 200, &res).await
        }
        ("GET", "/api/diagnostics/speedtest/status") => {
            let res = diagnostics::get_speedtest_status();
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/diagnostics/speedtest/cancel") => {
            let res = diagnostics::cancel_speedtest_job();
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/diagnostics/mtu-scan") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let target = val
                .get("target")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty());
            let res = diagnostics::run_mtu_auto_scan(target).await;
            send_json(stream, 200, &res).await
        }
        ("GET", "/api/diagnostics/desync/scoreboard") => {
            let res = diagnostics::build_desync_scoreboard(core).await;
            send_json(stream, 200, &res).await
        }
        ("GET", "/api/diagnostics/flight") => {
            let res = core.get_core_flight_recorder().await;
            send_json(stream, 200, &res).await
        }
        ("DELETE", "/api/diagnostics/flight") | ("POST", "/api/diagnostics/flight/clear") => {
            let res = core.clear_core_flight_recorder().await;
            send_json(stream, 200, &res).await
        }
        ("GET", "/api/diagnostics/failover") | ("POST", "/api/diagnostics/failover") => {
            let res = core.get_core_failover().await;
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/diagnostics/failover-restore") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let tag = val.get("tag").and_then(Value::as_str).unwrap_or("");
            let res = core.restore_core_failover(tag).await;
            send_json(stream, 200, &res).await
        }
        ("GET", "/api/core/memory") => {
            let mut res = core.get_core_memory().await;
            crate::ubus_bridge::enrich_core_memory_fallback(&mut res);
            send_json(stream, 200, &res).await
        }
        ("GET", "/api/core/stats") | ("POST", "/api/core/stats") => {
            let reset = query.contains("reset=1");
            let res = core.get_core_stats(reset).await;
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/core/kick") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let user = val.get("user").and_then(Value::as_str).unwrap_or("");
            let inbound = val.get("inbound").and_then(Value::as_str).unwrap_or("");
            let res = core.kick_core_session(user, inbound).await;
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/core/route-recheck") => {
            let res = core.recheck_core_routes().await;
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/nodes/delay") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let tag = val.get("tag").and_then(Value::as_str).unwrap_or("");
            let timeout_ms = val
                .get("timeout")
                .and_then(Value::as_u64)
                .filter(|&ms| ms > 0)
                .unwrap_or(3500)
                .clamp(500, 15_000);
            let ms = core
                .probe_single_node_rtt_with_timeout(tag, timeout_ms)
                .await;
            send_json(
                stream,
                200,
                &json!({"ok": ms > 0, "tag": tag, "delay_ms": ms}),
            )
            .await
        }
        ("POST", "/api/nodes/exit") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let tag = val.get("tag").and_then(Value::as_str).unwrap_or("");
            let res = core.probe_node_exit_ip(tag).await;
            send_json(stream, 200, &res).await
        }
        ("GET", "/api/tailscale") => {
            let res = core.get_tailscale_status().await;
            send_json(stream, 200, &res).await
        }
        ("GET", "/api/tailscale/ping") | ("POST", "/api/tailscale/ping") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let q_param = |key: &str| -> Option<String> {
                query.split('&').find_map(|pair| {
                    let (k, v) = pair.split_once('=')?;
                    (k == key).then(|| percent_decode_query_val(v))
                })
            };
            let endpoint = q_param("endpoint")
                .or_else(|| {
                    val.get("endpoint")
                        .and_then(Value::as_str)
                        .map(String::from)
                })
                .unwrap_or_default();
            let address = q_param("address")
                .or_else(|| val.get("address").and_then(Value::as_str).map(String::from))
                .unwrap_or_default();
            let timeout_ms = q_param("timeout")
                .and_then(|s| s.parse::<u64>().ok())
                .or_else(|| val.get("timeout_ms").and_then(Value::as_u64))
                .unwrap_or(5000);
            match core
                .ping_tailscale_peer(&endpoint, &address, timeout_ms)
                .await
            {
                Ok(res) => send_json(stream, 200, &res).await,
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/diagnostics/probe-tls") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let target = val
                .get("target")
                .or_else(|| val.get("host"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let ip = val.get("ip").and_then(Value::as_str);
            let sni = val.get("sni").and_then(Value::as_str);
            let port = val.get("port").and_then(Value::as_u64).map(|n| n as u16);
            let fingerprint = val.get("fingerprint").and_then(Value::as_str);
            let http_get = val.get("http_get").and_then(Value::as_str);
            let routing_mark = val.get("routing_mark").and_then(Value::as_str);
            let timeout_ms = val.get("timeout_ms").and_then(Value::as_u64);
            let rep = diagnostics::run_probe_tls_with_core(
                core,
                target,
                ip,
                sni,
                port,
                fingerprint,
                http_get,
                routing_mark,
                timeout_ms,
            )
            .await;
            send_json(stream, 200, &rep).await
        }
        ("POST", "/api/diagnostics/fuzzer") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let target = val
                .get("target")
                .or_else(|| val.get("domain"))
                .and_then(Value::as_str)
                .unwrap_or("www.youtube.com");
            let res = diagnostics::run_desync_fuzzer(target).await;
            send_json(stream, 200, &fuzzer_response(&res)).await
        }
        ("POST", "/api/diagnostics/sni-scan") => {
            let custom = serde_json::from_slice::<Value>(body)
                .ok()
                .and_then(|v| {
                    v.get("domains").and_then(Value::as_array).map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(String::from)
                            .collect::<Vec<_>>()
                    })
                })
                .unwrap_or_default();
            let results = diagnostics::scan_sni_domains_with_core(Some(core), custom).await;
            let best_sni = results
                .first()
                .map(|r| r.domain.as_str())
                .unwrap_or("www.microsoft.com");
            send_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "best_sni": best_sni,
                    "candidates": results,
                    "results": results,
                }),
            )
            .await
        }
        ("POST", "/api/diagnostics/unlock-probe") => {
            let results = diagnostics::run_unlock_probe().await;
            send_json(
                stream,
                200,
                &json!({"ok": true, "services": results, "results": results}),
            )
            .await
        }
        ("POST", "/api/diagnostics/leak-check") | ("GET", "/api/diagnostics/leak-check") => {
            let res = diagnostics::run_leak_check(state, Some(core)).await;
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/diagnostics/urltest") => {
            let res = core.probe_all_nodes_rtt().await;
            send_json(stream, 200, &json!({"latencies": res})).await
        }
        ("GET", "/api/uplink-cache") => {
            let current_uplink = crate::uplink_route_cache::detect_current_uplink_key();
            let cache_path = crate::uplink_route_cache::cache_path_for_state(state);
            let cache = crate::uplink_route_cache::load_uplink_cache(&cache_path);
            send_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "current_uplink": current_uplink,
                    "cache": cache,
                }),
            )
            .await
        }
        ("POST", "/api/uplink-cache/reconcile") => {
            let res = Box::pin(core.reconcile_uplink_routes("manual")).await;
            send_json(stream, 200, &res).await
        }
        ("GET", "/api/diagnostics/config-plan") | ("POST", "/api/agent/v1/config/plan") => {
            handle_config_plan(stream, state, method, body).await
        }
        ("POST", "/api/diagnostics/preview-section-reorder") => {
            let moves: Vec<transaction::SectionMove> =
                crate::store::from_json_slice_via_value::<Vec<transaction::SectionMove>>(body)
                    .or_else(|_| {
                        serde_json::from_slice::<Value>(body).map(|v| {
                            v.get("moves")
                                .cloned()
                                .and_then(|m| serde_json::from_value(m).ok())
                                .unwrap_or_default()
                        })
                    })
                    .unwrap_or_default();
            let plan = {
                let d = state.data.read().await;
                transaction::preview_section_reorder(&d, &moves)
            };
            send_json(stream, 200, &json!({ "plan": plan })).await
        }
        #[cfg(feature = "monitoring-full")]
        ("POST", "/api/diagnostics/config-plan") => {
            handle_config_plan(stream, state, method, body).await
        }
        ("GET", "/api/diagnostics/support-bundle") | ("GET", "/api/agent/v1/support-bundle") => {
            let bundle = Box::pin(diagnostics::build_support_bundle_with_core(state, core)).await;
            send_json(stream, 200, &bundle).await
        }
        ("GET", "/api/diagnostics/bugreport") => {
            let yaml = Box::pin(diagnostics::build_bugreport_yaml(state, core)).await;
            send_yaml_attachment(stream, &yaml, "tachyon-bugreport.yaml").await
        }
        #[cfg(feature = "monitoring-full")]
        ("GET", "/api/diagnostics/service-health") => {
            let live = state.live.read().await;
            send_json(
                stream,
                200,
                &json!({
                    "service_health": live.service_health,
                    "adaptive_probes": live.adaptive_probe_stats,
                }),
            )
            .await
        }
        ("GET", "/api/diagnostics/known-good") | ("GET", "/api/agent/v1/known-good") => {
            let exists = state.lkg_path.exists();
            let live = state.live.read().await;
            send_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "exists": exists,
                    "path": state.lkg_path.to_string_lossy(),
                    "observing": live.lkg_observing,
                    "remaining_secs": live.lkg_remaining_secs,
                    "events": live.events,
                }),
            )
            .await
        }
        ("POST", "/api/diagnostics/known-good/promote") | ("POST", "/api/lkg/confirm") => {
            let promote_res = {
                let d = state.data.read().await;
                transaction::promote_to_known_good(&state.lkg_path, &d)
            };
            match promote_res {
                Ok(_) => {
                    let active_id = {
                        let mut live = state.live.write().await;
                        live.lkg_observing = false;
                        live.lkg_remaining_secs = 0;
                        live.last_auto_rollback_reason.clear();
                        live.last_auto_rollback_ts = 0;
                        live.push_event(
                            "info",
                            "known_good",
                            "Manual promotion to Last Known Good snapshot",
                        );
                        live.active_revision_id.clone()
                    };
                    let _target_opt = if active_id.trim().is_empty() {
                        None
                    } else {
                        Some(active_id.as_str())
                    };
                    #[cfg(feature = "config-history")]
                    let _ = config_history::mark_revision_status(
                        _target_opt,
                        "working",
                        "Подтверждён вручную (LKG)",
                    );
                    send_ok(stream).await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/diagnostics/known-good/rollback") | ("POST", "/api/lkg/rollback") => {
            match Box::pin(diagnostics::apply_quick_fix_verified_with_trigger(
                state,
                core,
                "rollback_known_good",
                false,
                true,
                "api",
            ))
            .await
            {
                Ok(res) => {
                    if res.ok {
                        let cur = state.data.read().await.clone();
                        ubus_bridge::sync_from_store_to_json_and_cache(&cur);
                    }
                    let mut payload = json!(res);
                    if !res.ok
                        && let Some(obj) = payload.as_object_mut()
                    {
                        obj.insert("error".to_string(), json!(res.message));
                    }
                    let status = if res.ok { 200 } else { 400 };
                    send_json(stream, status, &payload).await
                }
                Err(e) => send_err(stream, 400, &e.to_string()).await,
            }
        }
        ("GET", "/api/updates/check")
        | ("GET", "/api/components/status")
        | ("GET", "/api/releases") => {
            let info = Box::pin(build_managed_updates_payload(state, core)).await;
            send_json(stream, 200, &info).await
        }
        ("GET", "/api/updates/status") => {
            let st = crate::updater::read_list_update_status();
            send_json(stream, 200, &st).await
        }
        ("GET", "/api/updates/safe-update/status") => {
            let st = crate::updater::safe_update_status(state).await;
            send_json(stream, 200, &st).await
        }
        ("POST", "/api/updates/safe-update/confirm") => {
            let st = crate::updater::safe_update_confirm(state).await;
            send_json(stream, 200, &st).await
        }
        ("POST", "/api/updates/safe-update/rollback") => {
            let st = Box::pin(crate::updater::safe_update_rollback(state, core)).await;
            send_json(stream, 200, &st).await
        }
        ("POST", "/api/updates/lists") => {
            let res = Box::pin(core.run_update_job("lists")).await;
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/updates/run") => {
            let target = serde_json::from_slice::<Value>(body)
                .ok()
                .and_then(|v| v.get("target").and_then(Value::as_str).map(String::from))
                .unwrap_or_else(|| "lists".to_string());
            let res = Box::pin(core.run_update_job(&target)).await;
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/components/action") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let res = Box::pin(handle_component_action(state, core, &val)).await;
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/wizard/preview") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let input = val.get("input").and_then(Value::as_str).unwrap_or("");
            let res = Box::pin(core.preview_wizard_input(input)).await;
            send_json(stream, 200, &res).await
        }
        ("GET", "/api/jobs") => {
            let jobs = state.live.read().await.jobs.clone();
            send_json(stream, 200, &json!({"ok": true, "jobs": jobs})).await
        }
        ("POST", "/api/system/import-legacy") => {
            let mut candidate = state.data.read().await.clone();
            let count = candidate.import_legacy_router_files();
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    let _ = core.apply_or_reload().await;
                    send_json(
                        stream,
                        200,
                        &json!({"ok": true, "imported": count, "plan": plan}),
                    )
                    .await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("GET", "/api/backup") => {
            let cur_secs = snapshots::transient_json_sections(state).await;
            let scope = if query.contains("scope=routes") {
                "routes"
            } else {
                "full"
            };
            let prof = snapshots::build_active_profile(state, &cur_secs, "backup", scope).await;
            send_json(stream, 200, &json!(prof)).await
        }
        ("POST", "/api/restore") => {
            let cur_secs = snapshots::transient_json_sections(state).await;
            let _ = snapshots::snapshot_save(state, &cur_secs, "pre-restore").await;

            if let Ok(prof) = crate::store::from_json_slice_via_value::<snapshots::TachyonProfileV1>(body)
                && prof.format == snapshots::PROFILE_FORMAT
            {
                let mut candidate = *prof.store_data;
                if !prof.config_sections.is_empty() {
                    candidate.import_from_json_sections(&prof.config_sections);
                }
                {
                    let existing = state.data.read().await;
                    preserve_redacted_store_secrets(&mut candidate, &existing);
                }
                let _ = snapshots::restore_certs(state, &prof.certs);
                return match commit_and_sync(state, candidate).await {
                    Ok(plan) => {
                        let _ = core.apply_or_reload().await;
                        send_json(
                            stream,
                            200,
                            &json!({"ok": true, "format": prof.format, "counts": prof.counts, "plan": plan}),
                        )
                        .await
                    }
                    Err(e) => {
                        send_err(stream, 400, &e.to_string()).await
                    }
                };
            }

            let Ok(mut candidate) = crate::store::from_json_slice_via_value::<RouterStoreData>(body) else {
                return send_only_err(stream, 400, "invalid backup JSON").await;
            };
            {
                let existing = state.data.read().await;
                preserve_redacted_store_secrets(&mut candidate, &existing);
            }
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    let _ = core.apply_or_reload().await;
                    send_plan_ok(stream, &plan).await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("GET", "/api/snapshots") => {
            let res = snapshots::snapshot_list(state);
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/snapshots/save") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let name = val
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("manual");
            let cur_secs = snapshots::transient_json_sections(state).await;
            let res = snapshots::snapshot_save(state, &cur_secs, name).await;
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/snapshots/diff") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let file_arg = val.get("file").and_then(Value::as_str).unwrap_or("");
            let cur_secs = snapshots::transient_json_sections(state).await;
            let res = snapshots::snapshot_diff(state, &cur_secs, file_arg).await;
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/snapshots/restore") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let file_arg = val.get("file").and_then(Value::as_str).unwrap_or("");
            match snapshots::snapshot_restore(state, file_arg).await {
                Ok((prof, _restored_secs)) => {
                    let cur = state.data.read().await.clone();
                    ubus_bridge::sync_section_cache(&cur);
                    let _ = core.apply_or_reload().await;
                    send_json(
                        stream,
                        200,
                        &json!({
                            "ok": true,
                            "success": true,
                            "name": prof.name,
                            "stamp": prof.stamp,
                            "counts": prof.counts
                        }),
                    )
                    .await
                }
                Err(e) => {
                    send_json(
                        stream,
                        400,
                        &json!({"ok": false, "success": false, "error": e.to_string()}),
                    )
                    .await
                }
            }
        }
        ("POST", "/api/snapshots/delete") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let file_arg = val.get("file").and_then(Value::as_str).unwrap_or("");
            let res = snapshots::snapshot_delete(state, file_arg);
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/snapshots/export") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let is_template = val
                .get("template")
                .and_then(Value::as_bool)
                .unwrap_or(false)
                || val.get("scope").and_then(Value::as_str) == Some("template");
            let raw_target = val
                .get("target")
                .or_else(|| val.get("mode"))
                .or_else(|| val.get("file"))
                .or_else(|| val.get("scope"))
                .and_then(Value::as_str);
            let target_owned;
            let effective_target = if is_template {
                match raw_target {
                    Some("code")
                    | Some("code:routes")
                    | Some("code:full")
                    | Some("code:template") => Some("code:template"),
                    Some(t) if t != "template" && !t.starts_with("template:") => {
                        target_owned = format!("template:{t}");
                        Some(target_owned.as_str())
                    }
                    _ => Some("template"),
                }
            } else {
                raw_target
            };
            let cur_secs = snapshots::transient_json_sections(state).await;
            let mut res = snapshots::snapshot_export(state, &cur_secs, effective_target).await;
            let yaml_payload = crate::yaml_codec::to_yaml_string(&res);
            if let Some(obj) = res.as_object_mut() {
                obj.insert("yaml".to_string(), json!(yaml_payload));
            }
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/snapshots/import") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let spec = val
                .get("spec")
                .or_else(|| val.get("code"))
                .and_then(Value::as_str);
            let preserve_subscriptions = val.get("preserve_subscriptions").and_then(Value::as_bool);
            let cur_secs = snapshots::transient_json_sections(state).await;
            match snapshots::snapshot_import_with_options(
                state,
                &cur_secs,
                spec,
                preserve_subscriptions,
            )
            .await
            {
                snapshots::ImportOutcome::ResponseOnly(v) => send_json(stream, 200, &v).await,
                snapshots::ImportOutcome::AppliedState { response } => {
                    let cur = state.data.read().await.clone();
                    ubus_bridge::sync_section_cache(&cur);
                    let _ = core.apply_or_reload().await;
                    send_json(stream, 200, &response).await
                }
            }
        }
        ("GET", "/api/ticket/export") | ("POST", "/api/ticket/export") => {
            let res = snapshots::build_client_transfer_ticket(state).await;
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/ticket/import") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let raw_ticket = val
                .get("ticket")
                .or_else(|| val.get("code"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let cur_secs = snapshots::transient_json_sections(state).await;
            match snapshots::import_client_transfer_ticket(state, &cur_secs, raw_ticket).await {
                snapshots::ImportOutcome::ResponseOnly(v) => send_json(stream, 200, &v).await,
                snapshots::ImportOutcome::AppliedState { response } => {
                    let cur = state.data.read().await.clone();
                    ubus_bridge::sync_section_cache(&cur);
                    let _ = core.apply_or_reload().await;
                    send_json(stream, 200, &response).await
                }
            }
        }
        ("GET", "/api/device-enroll/status") => {
            let auth_path = device_enroll::resolve_device_auth_path(state);
            let enroll_state = device_enroll::load_device_auth_state_readonly(&auth_path);
            let resp = device_enroll::build_status_json(&enroll_state, unix_now_secs());
            send_json(stream, 200, &resp).await
        }
        ("POST", "/api/device-enroll/start") => {
            let (status, resp) = device_enroll_start_boxed(state, core, body).await;
            send_json(stream, status, &resp).await
        }
        ("POST", "/api/device-enroll/poll") => {
            let (status, resp) = device_enroll_poll_boxed(state, core).await;
            send_json(stream, status, &resp).await
        }
        ("POST", "/api/device-enroll/sync") => {
            let (status, resp) = device_enroll_sync_boxed(state, core).await;
            send_json(stream, status, &resp).await
        }
        ("POST", "/api/device-enroll/offline-request") => {
            let (status, resp) = device_enroll_offline_request_boxed(state, body).await;
            send_json(stream, status, &resp).await
        }
        ("POST", "/api/device-enroll/import-bundle") => {
            let (status, resp) = device_enroll_import_bundle_boxed(state, core, body).await;
            send_json(stream, status, &resp).await
        }
        ("DELETE", "/api/device-enroll") => {
            let auth_path = device_enroll::resolve_device_auth_path(state);
            if auth_path.exists() {
                let mut enroll_state = device_enroll::load_device_auth_state_readonly(&auth_path);
                enroll_state.clear_enrollment_session();
                if let Err(e) =
                    device_enroll::save_device_auth_state_if_changed(&auth_path, &enroll_state)
                {
                    return send_err(stream, 500, &e.to_string()).await;
                }
            }
            send_json(stream, 200, &json!({"ok": true, "unlinked": true})).await
        }
        ("GET", "/api/config/history") => {
            #[cfg(feature = "config-history")]
            let revisions = config_history::list_revisions();
            #[cfg(not(feature = "config-history"))]
            let revisions: Vec<Value> = Vec::new();
            let lkg_available = state.lkg_path.exists();
            let watchdog_enabled = { state.data.read().await.settings.enable_watchdog };
            let (
                lkg_observing,
                lkg_remaining_secs,
                active_revision_id,
                last_auto_rollback_reason,
                last_auto_rollback_ts,
            ) = {
                let live = state.live.read().await;
                (
                    live.lkg_observing,
                    live.lkg_remaining_secs,
                    live.active_revision_id.clone(),
                    live.last_auto_rollback_reason.clone(),
                    live.last_auto_rollback_ts,
                )
            };
            send_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "edition": crate::store::TACHYON_EDITION,
                    "revisions": revisions,
                    "lkg_available": lkg_available,
                    "lkg_observing": lkg_observing,
                    "lkg_remaining_secs": lkg_remaining_secs,
                    "active_revision_id": active_revision_id,
                    "auto_rollback_enabled": true,
                    "watchdog_enabled": watchdog_enabled,
                    "last_auto_rollback_reason": last_auto_rollback_reason,
                    "last_auto_rollback_ts": last_auto_rollback_ts,
                }),
            )
            .await
        }
        ("POST", "/api/config/history/rollback") => {
            let (status, resp) = rollback_config_history_boxed(state, core, body, None).await;
            send_json(stream, status, &resp).await
        }
        ("POST", "/api/settings/reset") => {
            let cur_secs = snapshots::transient_json_sections(state).await;
            match snapshots::reset_settings_to_defaults(state, &cur_secs).await {
                Ok((resp, _default_secs)) => {
                    let cur = state.data.read().await.clone();
                    ubus_bridge::sync_section_cache(&cur);
                    let _ = core.apply_or_reload().await;
                    send_json(stream, 200, &resp).await
                }
                Err(e) => {
                    send_json(
                        stream,
                        400,
                        &json!({"ok": false, "success": false, "error": e.to_string()}),
                    )
                    .await
                }
            }
        }
        ("POST", "/api/devices/wol") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_only_err(stream, 400, "invalid json").await;
            };
            let mac = val.get("mac").and_then(Value::as_str).unwrap_or("");
            let iface = val
                .get("interface")
                .and_then(Value::as_str)
                .unwrap_or("br-lan");
            match core.send_wake_on_lan(mac, iface).await {
                Ok(()) => send_ok(stream).await,
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/devices/limit") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_only_err(stream, 400, "invalid json").await;
            };
            let ip = val.get("ip").and_then(Value::as_str).unwrap_or("").trim();
            if ip.is_empty() || ip.parse::<std::net::IpAddr>().is_err() {
                return send_only_err(stream, 400, "invalid ip address").await;
            }
            let up_bps = val
                .get("limit_up_bps")
                .and_then(Value::as_u64)
                .unwrap_or_else(|| {
                    val.get("upload_mbps").and_then(Value::as_u64).unwrap_or(0) * 125_000
                });
            let down_bps = val
                .get("limit_down_bps")
                .and_then(Value::as_u64)
                .unwrap_or_else(|| {
                    val.get("download_mbps")
                        .and_then(Value::as_u64)
                        .unwrap_or(0)
                        * 125_000
                });
            match core.set_device_rate_limit(ip, up_bps, down_bps).await {
                Ok(res) => send_json(stream, 200, &res).await,
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/devices/meta") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_only_err(stream, 400, "invalid json").await;
            };
            let ip = val
                .get("ip")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if ip.is_empty() {
                return send_only_err(stream, 400, "missing ip").await;
            }
            let mut candidate = state.data.read().await.clone();
            let entry = candidate.device_registry.entry(ip.clone()).or_default();
            entry.ip = ip;
            if let Some(m) = val.get("mac").and_then(Value::as_str) {
                entry.mac = m.to_string();
            }
            if let Some(n) = val.get("custom_name").and_then(Value::as_str) {
                entry.custom_name = n.to_string();
            }
            if let Some(note) = val.get("note").and_then(Value::as_str) {
                entry.note = note.to_string();
            }
            if let Some(sl) = val.get("static_lease").and_then(Value::as_bool) {
                entry.static_lease = sl;
            }
            match commit_and_sync(state, candidate).await {
                Ok(plan) => send_plan_ok(stream, &plan).await,
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("GET", "/api/devices/qos") => {
            let d = state.data.read().await;
            let now_unix = crate::store::unix_now_secs();
            let runtime = crate::net_stack::probe_qos_runtime_status(&d);
            let mut devices: Vec<Value> = d
                .device_registry
                .iter()
                .map(|(ip, meta)| {
                    let (
                        eff_profile,
                        base_profile,
                        boost_until,
                        boost_duration_mins,
                        remaining_secs,
                    ) = effective_device_qos_fields(meta, now_unix);
                    json!({
                        "ip": ip,
                        "custom_name": meta.custom_name,
                        "mac": meta.mac,
                        "qos_profile": eff_profile,
                        "base_profile": base_profile,
                        "qos_boost_until": boost_until,
                        "boost_duration_mins": boost_duration_mins,
                        "remaining_secs": remaining_secs,
                    })
                })
                .collect();
            devices.sort_by(|a, b| {
                a.get("ip")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .cmp(b.get("ip").and_then(Value::as_str).unwrap_or(""))
            });
            send_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "settings": {
                        "smart_queue": d.settings.smart_queue,
                        "qos_cake_diffserv": d.settings.qos_cake_diffserv,
                        "qos_inbound_limit_kbps": d.settings.qos_inbound_limit_kbps,
                        "sqm_download_kbps": d.settings.sqm_download_kbps,
                        "sqm_upload_kbps": d.settings.sqm_upload_kbps,
                        "sqm_interface": d.settings.sqm_interface,
                    },
                    "runtime": runtime,
                    "devices": devices,
                }),
            )
            .await
        }
        ("POST", "/api/devices/qos") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_err(stream, 400, "invalid json").await;
            };
            let ip = val
                .get("ip")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if ip.parse::<std::net::IpAddr>().is_err() {
                return send_err(stream, 400, "invalid ip").await;
            }
            let raw_profile = val
                .get("profile")
                .or_else(|| val.get("qos_profile"))
                .and_then(Value::as_str)
                .unwrap_or("normal");
            let profile = match validate_qos_profile(raw_profile) {
                Ok(p) => p,
                Err(e) => {
                    return send_err(stream, 400, &e.to_string()).await;
                }
            };
            let raw_duration = val
                .get("duration_minutes")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let duration_mins = match parse_qos_duration_minutes(profile, raw_duration) {
                Ok(m) => m,
                Err(e) => {
                    return send_err(stream, 400, &e.to_string()).await;
                }
            };
            let now_unix = crate::store::unix_now_secs();
            let mut candidate = state.data.read().await.clone();
            let entry = candidate.device_registry.entry(ip.clone()).or_default();
            let boost_until =
                apply_device_qos_mutation(entry, &ip, profile, duration_mins, now_unix);
            let saved_base = entry.qos_base_profile.clone();
            let saved_dur = entry.qos_boost_duration_mins;
            match commit_and_sync(state, candidate).await {
                Ok(_) => {
                    let updated = state.data.read().await.clone();
                    crate::net_stack::apply_device_qos_stack(&updated).await;
                    let runtime = crate::net_stack::probe_qos_runtime_status(&updated);
                    send_json(
                        stream,
                        200,
                        &json!({
                            "ok": true,
                            "ip": ip,
                            "qos_profile": profile,
                            "base_profile": saved_base,
                            "qos_boost_until": boost_until,
                            "boost_duration_mins": saved_dur,
                            "runtime": runtime,
                        }),
                    )
                    .await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/ui/prefs") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_only_err(stream, 400, "invalid json").await;
            };
            let patch = match build_ui_prefs_patch(&val) {
                Ok(p) => p,
                Err(err) => {
                    return send_err(stream, 400, &err.to_string()).await;
                }
            };
            let merged = ubus_bridge::write_ui_prefs_patch_for_store(&state.path, &patch);
            let mut candidate = state.data.read().await.clone();
            ubus_bridge::apply_ui_prefs_to_settings(&mut candidate.settings, &merged);
            let ui_mode = candidate.settings.ui_mode.clone();
            match commit_and_sync(state, candidate).await {
                Ok(_) => {
                    send_json(
                        stream,
                        200,
                        &json!({"ok": true, "ui_mode": ui_mode, "ui_prefs": merged}),
                    )
                    .await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/profiles/quota") => {
            #[cfg(not(feature = "parental"))]
            {
                let _ = (body, state);
                send_requires_full(stream).await
            }
            #[cfg(feature = "parental")]
            {
                let Ok(val) = serde_json::from_slice::<Value>(body) else {
                    return send_only_err(stream, 400, "invalid json").await;
                };
                let id = val.get("id").and_then(Value::as_str).unwrap_or("");
                let action = val.get("action").and_then(Value::as_str).unwrap_or("add30");
                let mut candidate = state.data.read().await.clone();
                if let Some(p) = candidate.profiles.iter_mut().find(|x| x.id == id) {
                    match action {
                        "add30" => p.daily_quota_minutes = p.daily_quota_minutes.saturating_add(30),
                        "pause" => p.paused_until_unix = unix_now_secs() + 3600,
                        "resume" => p.paused_until_unix = 0,
                        "reset" => p.used_minutes_today = 0,
                        _ => {}
                    }
                }
                match commit_and_sync(state, candidate).await {
                    Ok(plan) => send_plan_ok(stream, &plan).await,
                    Err(e) => {
                        send_err(stream, 400, &e.to_string()).await
                    }
                }
            }
        }
        ("POST", "/api/devices/assign") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_only_err(stream, 400, "invalid json").await;
            };
            let ip = val
                .get("ip")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if ip.is_empty() || ip.parse::<std::net::IpAddr>().is_err() {
                return send_only_err(stream, 400, "invalid ip address").await;
            }
            let target_type = val
                .get("target_type")
                .and_then(Value::as_str)
                .unwrap_or("section");
            let target_id = val
                .get("target_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let mut candidate = state.data.read().await.clone();
            let is_direct = target_type == "direct" || target_id == "__direct__";
            if is_direct {
                for s in &mut candidate.sections {
                    s.fully_routed_ips.retain(|x| x.trim() != ip);
                }
                #[cfg(feature = "parental")]
                for p in &mut candidate.profiles {
                    p.device_ips.retain(|x| x.trim() != ip);
                }
                if !candidate
                    .settings
                    .excluded_ips
                    .iter()
                    .any(|x| x.trim() == ip)
                {
                    candidate.settings.excluded_ips.push(ip);
                }
            } else {
                candidate.settings.excluded_ips.retain(|x| x.trim() != ip);
                #[cfg(feature = "parental")]
                if target_type == "profile" {
                    for p in &mut candidate.profiles {
                        p.device_ips.retain(|x| x.trim() != ip);
                        if p.id == target_id {
                            p.device_ips.push(ip.clone());
                        }
                    }
                } else {
                    for s in &mut candidate.sections {
                        s.fully_routed_ips.retain(|x| x.trim() != ip);
                        if s.id == target_id {
                            s.fully_routed_ips.push(ip.clone());
                        }
                    }
                }
                #[cfg(not(feature = "parental"))]
                if target_type != "profile" {
                    for s in &mut candidate.sections {
                        s.fully_routed_ips.retain(|x| x.trim() != ip);
                        if s.id == target_id {
                            s.fully_routed_ips.push(ip.clone());
                        }
                    }
                }
            }
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    let _ = core.apply_or_reload().await;
                    send_plan_ok(stream, &plan).await
                }
                Err(e) => {
                    send_err(stream, 400, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/crypto/keygen") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let kind = val
                .get("kind")
                .or_else(|| val.get("type"))
                .and_then(Value::as_str)
                .unwrap_or("reality");
            let out = match kind {
                "wg" | "awg" | "wireguard" => json!(crypto_gen::generate_wg_keypair()),
                "uuid" => json!({"uuid": crypto_gen::generate_uuid_v4()}),
                "ss2022" => {
                    json!({"key": crypto_gen::generate_ss2022_key("2022-blake3-aes-256-gcm")})
                }
                "password" => json!({"password": crypto_gen::generate_alnum(24)}),
                "mtproto" => {
                    json!({"secret": format!("ee{}676f6f676c652e636f6d", crypto_gen::generate_hex(16))})
                }
                "tls_cert" => {
                    let sni = val
                        .get("sni")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or("tachyon.internal");
                    let raw_id = val
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or(sni);
                    let safe_id = config_gen::server_safe_cert_name(raw_id);
                    let cert_dir = state
                        .path
                        .parent()
                        .unwrap_or(crate::platform::paths().data_dir.as_path())
                        .join("server-certs");
                    let cert_path = cert_dir.join(format!("{safe_id}.crt"));
                    let key_path = cert_dir.join(format!("{safe_id}.key"));
                    let core_bin = { state.data.read().await.settings.core_bin_path.clone() };
                    let core_bin_opt = (!core_bin.trim().is_empty()).then_some(core_bin.as_str());
                    match crypto_gen::generate_tls_keypair_files(
                        core_bin_opt,
                        sni,
                        &cert_path,
                        &key_path,
                    )
                    .await
                    {
                        Ok(()) => json!({
                            "ok": true,
                            "sni": sni,
                            "cert_path": cert_path.to_string_lossy(),
                            "key_path": key_path.to_string_lossy()
                        }),
                        Err(e) => json!({
                            "ok": false,
                            "sni": sni,
                            "error": format!("{e:#}")
                        }),
                    }
                }
                _ => {
                    let kp = crypto_gen::generate_reality_keypair();
                    json!({
                        "private_key": kp.private_key,
                        "public_key": kp.public_key,
                        "short_id": crypto_gen::generate_short_id(4),
                        "uuid": crypto_gen::generate_uuid_v4()
                    })
                }
            };
            send_json(stream, 200, &out).await
        }
        // Agent REST v1 read endpoints (`13_REST_API_AND_MCP_SPECIFICATION.md`)
        ("GET", "/api/agent/v1/health") => {
            let live = state.live.read().await;
            send_json(
                stream,
                200,
                &json!({
                    "ok": live.core_running,
                    "core_running": live.core_running,
                    "core_pid": live.core_pid,
                    "uptime_secs": live.core_uptime_secs,
                }),
            )
            .await
        }
        ("GET", "/api/agent/v1/snapshot") => {
            let bundle = Box::pin(diagnostics::build_support_bundle_with_core(state, core)).await;
            send_json(stream, 200, &bundle).await
        }
        ("GET", "/api/dns/block-stats") => {
            #[cfg(not(feature = "adguard-hosts"))]
            {
                let _ = (query, state, core);
                send_requires_full(stream).await
            }
            #[cfg(feature = "adguard-hosts")]
            {
                let period = query
                    .split('&')
                    .find_map(|kv| kv.strip_prefix("period="))
                    .unwrap_or("24h");
                match Box::pin(crate::adguard_hosts::query_dns_block_stats_for_state(
                    state, core, period,
                ))
                .await
                {
                    Ok(stats) => {
                        let body =
                            crate::store::to_json_value_via_compact(&stats).unwrap_or_else(|_| json!({ "ok": false }));
                        send_json(stream, 200, &body).await
                    }
                    Err(e) => {
                        send_err(stream, 400, &e.to_string()).await
                    }
                }
            }
        }
        ("POST", "/api/dns/block-stats/clear") => {
            #[cfg(not(feature = "adguard-hosts"))]
            {
                send_requires_full(stream).await
            }
            #[cfg(feature = "adguard-hosts")]
            match crate::adguard_hosts::clear_dns_block_stats() {
                Ok(()) => send_ok(stream).await,
                Err(e) => {
                    send_err(stream, 500, &e.to_string()).await
                }
            }
        }
        ("POST", "/api/dns/block-exclude") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_only_err(stream, 400, "invalid json").await;
            };
            let domain = val
                .get("domain")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .trim_matches('.')
                .to_ascii_lowercase();
            if domain.is_empty()
                || domain.len() > 253
                || !domain.contains('.')
                || !domain
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'_')
            {
                return send_only_err(stream, 400, "invalid domain").await;
            }
            let mut candidate = state.data.read().await.clone();
            let mut updated_sections = 0usize;
            for sec in &mut candidate.sections {
                if sec.enabled
                    && matches!(sec.action.as_str(), "block" | "reject")
                    && !sec
                        .exclude_domains
                        .iter()
                        .any(|d| d.trim().eq_ignore_ascii_case(&domain))
                {
                    sec.exclude_domains.push(domain.clone());
                    updated_sections += 1;
                }
            }
            let allow_rule = format!("@@||{domain}^$important");
            if !candidate
                .settings
                .static_hosts
                .iter()
                .any(|line| line.trim().eq_ignore_ascii_case(&allow_rule))
            {
                candidate.settings.static_hosts.push(allow_rule);
                candidate.settings.hosts_enabled = true;
            }
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    let _ = core.apply_or_reload().await;
                    send_json(
                        stream,
                        200,
                        &json!({
                            "ok": true,
                            "domain": domain,
                            "updated_sections": updated_sections,
                            "impact": plan.restart_impact,
                        }),
                    )
                    .await
                }
                Err(e) => send_err(stream, 400, &e.to_string()).await,
            }
        }
        ("POST", "/api/dns/hosts/update") => {
            #[cfg(not(feature = "adguard-hosts"))]
            {
                let _ = (state, core);
                send_requires_full(stream).await
            }
            #[cfg(feature = "adguard-hosts")]
            match Box::pin(crate::adguard_hosts::update_hosts_lists(state, core, true)).await {
                Ok(res) => send_json(stream, 200, &res).await,
                Err(e) => {
                    send_err(stream, 500, &e.to_string()).await
                }
            }
        }
        ("GET", "/api/agent/v1/logs") => {
            let live = state.live.read().await;
            send_json(
                stream,
                200,
                &json!({
                    "logs": live.recent_logs,
                    "events": live.events,
                }),
            )
            .await
        }
        ("GET", "/api/agent/v1/config") => {
            let d = state.data.read().await;
            let v = crate::store::to_json_value_via_compact(&*d).unwrap_or_else(|_| json!({}));
            send_json(stream, 200, &crypto_gen::redact_json_value(&v)).await
        }
        ("GET", "/api/agent/v1/docs/search") => {
            #[cfg(not(feature = "ai-doctor"))]
            {
                let _ = query;
                send_requires_full(stream).await
            }
            #[cfg(feature = "ai-doctor")]
            {
                let q = query
                    .split('&')
                    .find_map(|p| p.strip_prefix("q="))
                    .unwrap_or("");
                let hits = diagnostics::search_knowledge_docs(q);
                send_json(stream, 200, &json!({"results": hits})).await
            }
        }
        ("GET", "/api/agent/v1/openapi.json") => {
            send_json(
                stream,
                200,
                &json!({
                    "openapi": "3.1.0",
                    "info": {
                        "title": "Tachyon Router Agent API",
                        "version": crate::store::TACHYON_VERSION
                    }
                }),
            )
            .await
        }
        ("POST", "/api/dns/speed-test/start") => {
            Box::pin(async move {
                let Ok(val) = serde_json::from_slice::<Value>(body) else {
                    return send_err(stream, 400, "invalid json").await;
                };
                let mut resp = ubus_bridge::dns_speed_test_start(&val).await;
                let ok = resp
                    .get("success")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                resp["ok"] = json!(ok);
                let status = if ok { 200 } else { 400 };
                send_json(stream, status, &resp).await
            })
            .await
        }
        ("GET", "/api/dns/speed-test/status") => {
            let mut resp = ubus_bridge::dns_speed_test_status();
            let ok = resp.get("success").and_then(Value::as_bool).unwrap_or(true);
            resp["ok"] = json!(ok);
            if let Some(obj) = resp.as_object_mut() {
                obj.entry("id".to_string()).or_insert_with(|| json!(""));
            }
            send_json(stream, 200, &resp).await
        }
        ("POST", "/api/watchdog/action") => {
            Box::pin(async move {
                let Ok(val) = serde_json::from_slice::<Value>(body) else {
                    return send_err(stream, 400, "invalid json").await;
                };
                let action = val
                    .get("action")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                if !matches!(action, "start" | "stop" | "reset_backoff") {
                    return send_json(
                        stream,
                        400,
                        &json!({"ok": false, "error": "unsupported watchdog action"}),
                    )
                    .await;
                }
                let d = state.data.read().await.clone();
                let rest = [action.to_string()];
                let mut resp =
                    ubus_bridge::handle_watchdog_command("watchdog", &rest, &d, state, core).await;
                let ok = resp.get("success").and_then(Value::as_bool).unwrap_or(true);
                resp["ok"] = json!(ok);
                send_json(stream, 200, &resp).await
            })
            .await
        }
        ("POST", "/api/telegram/action") => {
            #[cfg(not(feature = "tg-bot"))]
            {
                let _ = (body, state);
                send_requires_full(stream).await
            }
            #[cfg(feature = "tg-bot")]
            {
                Box::pin(async move {
                    let Ok(val) = serde_json::from_slice::<Value>(body) else {
                        return send_json(
                            stream,
                            400,
                            &json!({"ok": false, "error": "invalid json"}),
                        )
                        .await;
                    };
                    let action = val
                        .get("action")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .unwrap_or("");
                    match action {
                        "start" => tg_bot::set_runtime_override(Some(true)),
                        "stop" => tg_bot::set_runtime_override(Some(false)),
                        "restart" => tg_bot::set_runtime_override(None),
                        _ => {
                            return send_json(
                                stream,
                                400,
                                &json!({"ok": false, "error": "unsupported telegram action"}),
                            )
                            .await;
                        }
                    }
                    tg_bot::notify_bot_wakeup();
                    let running = {
                        let d = state.data.read().await;
                        tg_bot::is_bot_effectively_running(&d)
                    };
                    send_json(stream, 200, &json!({"ok": true, "running": running})).await
                })
                .await
            }
        }
        ("POST", "/api/outbounds/probe-url") => {
            Box::pin(async move {
                let Ok(val) = serde_json::from_slice::<Value>(body) else {
                    return send_err(stream, 400, "invalid json").await;
                };
                let target = val
                    .get("target")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                let url = val
                    .get("url")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("https://www.gstatic.com/generate_204");
                if !(url.starts_with("http://") || url.starts_with("https://")) {
                    return send_json(
                        stream,
                        400,
                        &json!({"ok": false, "error": "invalid url: expected http:// or https://"}),
                    )
                    .await;
                }
                let timeout_ms = val
                    .get("timeout_ms")
                    .and_then(Value::as_u64)
                    .unwrap_or(5000)
                    .clamp(1000, 10_000);
                let mut resp = if target.is_empty() || target.eq_ignore_ascii_case("all") {
                    let store = state.data.read().await.clone();
                    let group_id = val
                        .get("group")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .unwrap_or("all");
                    ubus_bridge::handle_probe_outbound_url_batch(
                        &store, core, url, group_id, timeout_ms,
                    )
                    .await
                } else {
                    ubus_bridge::probe_outbound_url_single(core, target, url, timeout_ms).await
                };
                let ok = resp
                    .get("success")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                resp["ok"] = json!(ok);
                send_json(stream, 200, &resp).await
            })
            .await
        }
        ("POST", "/api/outbounds/fptn-decode") => {
            Box::pin(async move {
                let Ok(val) = serde_json::from_slice::<Value>(body) else {
                    return send_err(stream, 400, "invalid json").await;
                };
                let token = val
                    .get("token")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string();
                if token.is_empty() {
                    return send_json(
                        stream,
                        400,
                        &json!({"ok": false, "error": "token is required"}),
                    )
                    .await;
                }
                let core_bin = state.data.read().await.settings.core_bin_path.clone();
                let decoded = tokio::task::spawn_blocking(move || {
                    config_gen::decode_fptn_token_json_with_core_bin(&token, Some(&core_bin))
                })
                .await
                .ok()
                .flatten();
                match decoded {
                    Some(doc) => {
                        let servers = config_gen::collect_fptn_token_servers(&doc);
                        send_json(stream, 200, &json!({"ok": true, "servers": servers})).await
                    }
                    None => {
                        send_json(
                            stream,
                            400,
                            &json!({"ok": false, "error": "invalid or undecodable fptn token"}),
                        )
                        .await
                    }
                }
            })
            .await
        }
        ("POST", "/api/rulesets/preview") => {
            Box::pin(async move {
                let Ok(val) = serde_json::from_slice::<Value>(body) else {
                    return send_err(stream, 400, "invalid json").await;
                };
                let (target_ref, format_hint, limit) = {
                    let store = state.data.read().await;
                    match validate_ruleset_preview_target(&val, &store) {
                        Ok(parsed) => parsed,
                        Err(err) => {
                            return send_err(stream, 400, &err.to_string()).await;
                        }
                    }
                };
                let resolved_path =
                    match ubus_bridge::resolve_and_extract_ruleset_boxed(&target_ref, core).await {
                        Ok(p) => p,
                        Err(err) => {
                            return send_err(stream, 400, &err.to_string()).await;
                        }
                    };
                let path_buf = std::path::PathBuf::from(resolved_path);
                let preview = tokio::task::spawn_blocking(move || {
                    read_ruleset_preview_from_file(&path_buf, format_hint.as_deref(), limit)
                })
                .await
                .unwrap_or_else(|e| Err(format!("preview task failed: {e}")));
                match preview {
                    Ok(resp) => send_json(stream, 200, &resp).await,
                    Err(err) => send_err(stream, 400, &err.to_string()).await,
                }
            })
            .await
        }
        ("GET", "/api/runtime/section-state") => {
            let resp = tokio::task::spawn_blocking(read_runtime_section_state)
                .await
                .unwrap_or_else(|_| {
                    json!({
                        "ok": true,
                        "priority": {},
                        "section_cache": {},
                        "errors": {},
                    })
                });
            send_json(stream, 200, &resp).await
        }
        ("POST", "/api/settings/secrets") => {
            Box::pin(async move {
                let Ok(val) = serde_json::from_slice::<Value>(body) else {
                    return send_err(stream, 400, "invalid json").await;
                };
                let mut candidate = state.data.read().await.clone();
                let updated = match apply_settings_secrets_payload(&candidate.settings, &val) {
                    Ok((next, fields)) => {
                        candidate.settings = next;
                        fields
                    }
                    Err(err) => {
                        return send_err(stream, 400, &err.to_string()).await;
                    }
                };
                if updated.is_empty() {
                    return send_json(stream, 200, &json!({"ok": true, "updated": []})).await;
                }
                let needs_reload = updated
                    .iter()
                    .any(|f| *f == "clash_api_secret" || *f == "yacd_secret_key");
                match commit_and_sync(state, candidate).await {
                    Ok(_) => {
                        if needs_reload {
                            match core.apply_or_reload().await {
                                Ok(_) => {
                                    send_json(
                                        stream,
                                        200,
                                        &json!({"ok": true, "updated": updated, "applied": true}),
                                    )
                                    .await
                                }
                                Err(e) => {
                                    eprintln!(
                                        "[tachyon] core reload failed after updating settings secrets: {e:#}"
                                    );
                                    send_json(
                                        stream,
                                        200,
                                        &json!({
                                            "ok": true,
                                            "updated": updated,
                                            "applied": false,
                                            "reload_error": e.to_string(),
                                        }),
                                    )
                                    .await
                                }
                            }
                        } else {
                            send_json(stream, 200, &json!({"ok": true, "updated": updated})).await
                        }
                    }
                    Err(e) => {
                        send_err(stream, 400, &e.to_string()).await
                    }
                }
            })
            .await
        }
        ("POST", "/api/config/apply-batch") => {
            let (status, resp) = apply_config_batch_boxed(state, core, body, None).await;
            send_json(stream, status, &resp).await
        }
        ("GET", p) if p.starts_with("/api/diagnostics/blackbox/") => {
            let id = p.trim_start_matches("/api/diagnostics/blackbox/");
            match watchdog::read_blackbox(id) {
                Ok(doc) => send_json(stream, 200, &doc).await,
                Err(e) => {
                    send_err(stream, 404, &e.to_string()).await
                }
            }
        }
        ("GET", p)
            if p.starts_with("/api/servers/clients/batch/")
                || p.starts_with("/api/server/clients/batch/") =>
        {
            #[cfg(not(feature = "server-inbounds"))]
            {
                let _ = p;
                send_requires_full(stream).await
            }
            #[cfg(feature = "server-inbounds")]
            {
                let key = p
                    .strip_prefix("/api/servers/clients/batch/")
                    .or_else(|| p.strip_prefix("/api/server/clients/batch/"))
                    .unwrap_or("")
                    .trim();
                match lookup_batch_idempotency(key, crate::store::unix_now_secs().max(0) as u64) {
                    Some(entry) => send_json(stream, entry.status, &entry.response).await,
                    None => {
                        send_json(
                            stream,
                            404,
                            &json!({"ok": false, "error": "batch idempotency key not found"}),
                        )
                        .await
                    }
                }
            }
        }
        _ => {
            if Box::pin(super::parity::dispatch_parity_api(
                stream, state, core, method, path, query, body,
            ))
            .await?
            {
                Ok(())
            } else {
                send_only_err(stream, 404, "not found").await
            }
        }
    }
}

pub(super) async fn execute_remediation_plan(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    val: &Value,
) -> Value {
    let dry_run = val.get("dry_run").and_then(Value::as_bool).unwrap_or(false);
    let confirm_high_risk = val
        .get("confirm_high_risk")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let steps = val
        .get("steps")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut results = Vec::new();
    let mut skipped = Vec::new();
    let mut all_ok = true;
    for step in steps.into_iter().take(8) {
        if let Some(patch_val) = step.get("patch").filter(|v| v.is_object()) {
            let patch: crate::remediation::TypedConfigPatch =
                match serde_json::from_value(patch_val.clone()) {
                    Ok(p) => p,
                    Err(e) => {
                        all_ok = false;
                        results.push(json!({
                            "ok": false,
                            "risk_tier": "config_change",
                            "error": format!("Некорректный формат patch: {e}"),
                        }));
                        continue;
                    }
                };
            let fix_id = crate::remediation::typed_patch_fix_id(&patch);
            if !dry_run && !confirm_high_risk {
                all_ok = false;
                let item = json!({
                    "ok": false,
                    "fix_id": fix_id,
                    "risk_tier": "config_change",
                    "requires_confirmation": true,
                    "message": "Требуется подтверждение confirm_high_risk: true для изменения конфигурации (TypedConfigPatch)",
                });
                skipped.push(item.clone());
                results.push(item);
                continue;
            }
            match Box::pin(crate::remediation::apply_typed_config_patch_verified(
                state, core, &patch, dry_run, "api",
            ))
            .await
            {
                Ok(res) => {
                    if !res.ok {
                        all_ok = false;
                    }
                    results.push(json!(res));
                }
                Err(e) => {
                    all_ok = false;
                    results.push(json!({
                        "ok": false,
                        "fix_id": fix_id,
                        "risk_tier": "config_change",
                        "error": e.to_string(),
                    }));
                }
            }
            continue;
        }

        let fix_id = step
            .get("fix_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if fix_id.is_empty() {
            continue;
        }
        let risk = crate::remediation::risk_tier_str(&fix_id);
        if (risk == "config_change" || risk == "disruptive") && !dry_run && !confirm_high_risk {
            all_ok = false;
            let item = json!({
                "ok": false,
                "fix_id": fix_id,
                "risk_tier": risk,
                "requires_confirmation": true,
                "message": "Требуется подтверждение confirm_high_risk: true для шага повышенного риска",
            });
            skipped.push(item.clone());
            results.push(item);
            continue;
        }
        match Box::pin(diagnostics::apply_quick_fix_verified_with_trigger(
            state,
            core,
            &fix_id,
            dry_run,
            confirm_high_risk,
            "api",
        ))
        .await
        {
            Ok(res) => {
                if !res.ok {
                    all_ok = false;
                }
                results.push(json!(res));
            }
            Err(e) => {
                all_ok = false;
                results.push(json!({
                    "ok": false,
                    "fix_id": fix_id,
                    "risk_tier": risk,
                    "error": e.to_string(),
                }));
            }
        }
    }
    json!({
        "ok": all_ok,
        "dry_run": dry_run,
        "results": results,
        "skipped": skipped,
    })
}

pub(crate) fn map_component_action_for_updater(action: &str) -> &str {
    match action.trim() {
        "update" => "install",
        other => other,
    }
}

pub(crate) struct ComponentEntrySpec<'a> {
    pub(crate) id: &'a str,
    pub(crate) name: &'a str,
    pub(crate) repo: String,
    pub(crate) current_version: &'a str,
    pub(crate) current_sha: &'a str,
    pub(crate) installed: bool,
    pub(crate) edition: &'a str,
    pub(crate) update_channel: &'a str,
    pub(crate) backup_version: &'a str,
    pub(crate) cached: Option<&'a Value>,
}

pub(crate) fn build_component_entry(spec: ComponentEntrySpec<'_>) -> Value {
    let ComponentEntrySpec {
        id,
        name,
        repo,
        current_version,
        current_sha,
        installed,
        edition,
        update_channel,
        backup_version,
        cached,
    } = spec;
    let cached_str = |k: &str| -> String {
        cached
            .and_then(|c| c.get(k))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let latest = cached_str("latest_version");
    let latest_tag = {
        let tag = cached_str("latest_tag");
        if tag.is_empty() { latest.clone() } else { tag }
    };
    let status = {
        let raw = cached_str("status");
        if !raw.is_empty() {
            raw
        } else if !installed {
            "not_installed".to_string()
        } else {
            "unknown".to_string()
        }
    };
    let prerelease = cached
        .and_then(|c| c.get("prerelease"))
        .and_then(Value::as_bool)
        .unwrap_or_else(|| {
            !latest.is_empty() && crate::updater::split_version_parts(&latest).1.is_some()
        });
    let release_notes = cached
        .and_then(|c| c.get("release_notes").or_else(|| c.get("body")))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let release_url = cached_str("release_url");
    let latest_sha = cached_str("latest_sha");
    let resolved_cur_sha = {
        let from_cache = cached_str("current_sha");
        if !from_cache.is_empty() {
            from_cache
        } else {
            current_sha.to_string()
        }
    };
    let compare_url = {
        let from_cache = cached_str("compare_url");
        if !from_cache.is_empty() {
            from_cache
        } else if status == "outdated_same_release" {
            crate::updater::build_github_compare_url(&repo, &resolved_cur_sha, &latest_sha)
        } else {
            String::new()
        }
    };
    let compare_commits = cached
        .and_then(|c| c.get("compare_commits"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let compare_total_commits = cached
        .and_then(|c| c.get("compare_total_commits"))
        .and_then(Value::as_u64)
        .unwrap_or(compare_commits.len() as u64);
    let checked_at = cached
        .and_then(|c| c.get("checked_at").or_else(|| c.get("updated_at")))
        .cloned()
        .unwrap_or(Value::Null);
    let can_rollback = installed && !backup_version.is_empty() && backup_version != current_version;

    json!({
        "id": id,
        "component": id,
        "name": name,
        "repo": repo,
        "installed": installed,
        "version": current_version,
        "latest": latest,
        "latest_tag": latest_tag,
        "status": status,
        "prerelease": prerelease,
        "release_notes": release_notes,
        "release_url": release_url,
        "current_sha": resolved_cur_sha,
        "latest_sha": latest_sha,
        "compare_url": compare_url,
        "compare_commits": compare_commits,
        "compare_total_commits": compare_total_commits,
        "backup_version": backup_version,
        "can_rollback": can_rollback,
        "edition": edition,
        "update_channel": update_channel,
        "checked_at": checked_at,
    })
}

async fn build_managed_updates_payload(state: &Arc<AppState>, _core: &Arc<CoreManager>) -> Value {
    let (core_ver_raw, core_edition_raw) = {
        let live = state.live.read().await;
        (live.core_version.clone(), live.core_edition.clone())
    };
    let update_channel = {
        let ch = &state.data.read().await.settings.component_update_channel;
        crate::updater::normalize_update_channel(ch).to_string()
    };
    let data_dir = crate::snapshots::data_dir_for_state(state);
    let (tachyon_bak, core_bak) = tokio::task::spawn_blocking(move || {
        (
            crate::snapshots::read_backup_meta(&data_dir, "tachyon"),
            crate::snapshots::read_backup_meta(&data_dir, "tachyon-core"),
        )
    })
    .await
    .unwrap_or((None, None));

    let core_ver_clean = core_ver_raw.trim().to_string();
    let core_installed = !core_ver_clean.is_empty() && core_ver_clean != "not installed";
    let core_ver_display = if core_installed {
        core_ver_clean.as_str()
    } else {
        "not installed"
    };
    let core_edition = if core_edition_raw.trim().is_empty() {
        String::new()
    } else {
        core_edition_raw.trim().to_ascii_lowercase()
    };

    let check_cache = crate::updater::read_component_check_cache_for(
        crate::store::TACHYON_VERSION,
        crate::store::TACHYON_COMMIT_SHA,
        core_installed.then_some(core_ver_clean.as_str()),
        &update_channel,
    );
    let find_cached = |comp: &str| -> Option<&Value> {
        check_cache
            .get("results")
            .and_then(Value::as_array)
            .and_then(|arr| {
                arr.iter()
                    .find(|r| r.get("component").and_then(Value::as_str) == Some(comp))
            })
    };
    let tachyon_cached = find_cached("tachyon");
    let core_cached = find_cached("tachyon-core").or_else(|| find_cached("tachyon_core"));

    let tachyon_bak_ver = tachyon_bak
        .as_ref()
        .map(|m| m.version.as_str())
        .unwrap_or("");
    let core_bak_ver = core_bak.as_ref().map(|m| m.version.as_str()).unwrap_or("");

    let tachyon_entry = build_component_entry(ComponentEntrySpec {
        id: "tachyon",
        name: "Tachyon",
        repo: crate::updater::component_repo("tachyon"),
        current_version: crate::store::TACHYON_VERSION,
        current_sha: crate::store::TACHYON_COMMIT_SHA,
        installed: true,
        edition: crate::store::TACHYON_EDITION,
        update_channel: &update_channel,
        backup_version: tachyon_bak_ver,
        cached: tachyon_cached,
    });
    let core_entry = build_component_entry(ComponentEntrySpec {
        id: "tachyon-core",
        name: "Tachyon Core",
        repo: crate::updater::component_repo("tachyon-core"),
        current_version: core_ver_display,
        current_sha: "",
        installed: core_installed,
        edition: &core_edition,
        update_channel: &update_channel,
        backup_version: core_bak_ver,
        cached: core_cached,
    });

    let checked_at = tachyon_entry
        .get("checked_at")
        .filter(|v| !v.is_null())
        .or_else(|| core_entry.get("checked_at").filter(|v| !v.is_null()))
        .cloned()
        .unwrap_or(Value::Null);
    let orch_latest = tachyon_entry
        .get("latest")
        .and_then(Value::as_str)
        .unwrap_or("");
    let core_latest = core_entry
        .get("latest")
        .and_then(Value::as_str)
        .unwrap_or("");

    json!({
        "ok": true,
        "update_channel": update_channel,
        "checked_at": checked_at,
        "orchestrator_version": crate::store::TACHYON_VERSION,
        "orchestrator_latest": orch_latest,
        "core_installed": core_ver_display,
        "core_latest": core_latest,
        "components": [tachyon_entry, core_entry],
        "results": check_cache.get("results").cloned().unwrap_or_else(|| json!([])),
        "check_cache": check_cache,
    })
}

async fn handle_component_action(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    val: &Value,
) -> Value {
    let component = val
        .get("component")
        .or_else(|| val.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("tachyon-core")
        .trim();
    let raw_action = val
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("update")
        .trim();
    let variant = val
        .get("variant")
        .or_else(|| val.get("arg"))
        .or_else(|| val.get("tag"))
        .or_else(|| val.get("channel"))
        .and_then(Value::as_str);

    if raw_action == "set_update_channel" {
        let channel = crate::updater::normalize_update_channel(variant.unwrap_or("auto"));
        let mut candidate = state.data.read().await.clone();
        candidate.settings.component_update_channel = channel.to_string();
        let save_ok = commit_and_sync(state, candidate).await.is_ok();
        crate::updater::invalidate_all_update_caches();
        let job_id = format!("rust-channel-{channel}");
        return json!({
            "ok": save_ok,
            "success": save_ok,
            "job_id": job_id,
            "status": if save_ok { "completed" } else { "failed" },
            "phase": if save_ok { "completed" } else { "failed" },
            "running": false,
            "completed": true,
            "component": component,
            "action": raw_action,
            "update_channel": channel,
            "changed": save_ok,
            "exit_code": i32::from(!save_ok),
            "message": match channel {
                "beta" => "Канал обновлений: Beta и RC",
                "stable" => "Канал обновлений: только стабильные",
                _ => "Канал обновлений: Авто",
            }
        });
    }

    let mapped_action = map_component_action_for_updater(raw_action);
    if matches!(
        mapped_action,
        "check_update"
            | "install"
            | "reinstall"
            | "install_version"
            | "install_tachyon_core"
            | "install_stable"
            | "install_extended"
            | "install_extended_compressed"
            | "install_tiny"
            | "install_lx"
    ) {
        let mut res = Box::pin(crate::updater::start_component_action(
            core,
            component,
            mapped_action,
            variant,
        ))
        .await;
        if let Some(obj) = res.as_object_mut() {
            let ok = obj.get("success").and_then(Value::as_bool).unwrap_or(false);
            obj.entry("ok".to_string()).or_insert_with(|| json!(ok));
        }
        return res;
    }

    let v = Box::pin(core.component_action(component, raw_action, variant)).await;
    let inner = v.get("result").filter(|r| r.is_object());
    let ok = inner
        .and_then(|r| r.get("ok").and_then(Value::as_bool))
        .or_else(|| v.get("ok").and_then(Value::as_bool))
        .unwrap_or(true);
    let msg = inner
        .and_then(|r| r.get("message").or_else(|| r.get("error")))
        .or_else(|| v.pointer("/result/result/message"))
        .or_else(|| v.pointer("/result/result/error"))
        .or_else(|| v.get("message"))
        .or_else(|| v.get("error"))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("OK");
    let public_comp = match component.to_ascii_lowercase().as_str() {
        "tachyon-core" | "tachyon_core" | "tachyoncore" => "tachyon-core",
        _ => component,
    };
    json!({
        "ok": ok,
        "success": ok,
        "component": public_comp,
        "action": raw_action,
        "status": if ok { "completed" } else { "failed" },
        "running": false,
        "completed": true,
        "exit_code": i32::from(!ok),
        "message": msg,
        "result": inner.cloned().unwrap_or(v),
    })
}
