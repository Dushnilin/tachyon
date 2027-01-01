use super::helpers::*;
use super::http::*;
use super::*;

fn parse_bool_query(query: &str, key: &str, default: bool) -> bool {
    match extract_single_query_param(query, key)
        .map(|s| s.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("1" | "true" | "yes" | "on") => true,
        Some("0" | "false" | "no" | "off") => false,
        _ => default,
    }
}

fn json_str<'a>(val: &'a Value, keys: &[&str]) -> &'a str {
    for key in keys {
        if let Some(s) = val.get(*key).and_then(Value::as_str) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return trimmed;
            }
        }
    }
    ""
}

#[cfg(feature = "fuzzer")]
fn json_str_or_list(val: &Value, keys: &[&str]) -> String {
    for key in keys {
        match val.get(*key) {
            Some(Value::String(s)) => {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    return trimmed.to_string();
                }
            }
            Some(Value::Array(arr)) => {
                let joined: Vec<&str> = arr
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect();
                if !joined.is_empty() {
                    return joined.join(",");
                }
            }
            _ => {}
        }
    }
    String::new()
}

fn parse_optional_json_object(body: &[u8]) -> Result<Value, &'static str> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(json!({}));
    }
    serde_json::from_slice::<Value>(body).map_err(|_| "invalid json")
}

async fn dispatch_ubus_cli_json(
    stream: &mut TcpStream,
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    args: &[String],
) -> anyhow::Result<()> {
    let (code, stdout, stderr) =
        Box::pin(ubus_bridge::execute_tachyon_cli(args, state, core)).await;
    let trimmed = stdout.trim();
    if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
        let status = if code == 0 { 200 } else { 500 };
        send_json(stream, status, &val).await
    } else if code == 0 {
        send_json(
            stream,
            200,
            &json!({ "ok": true, "success": true, "output": trimmed }),
        )
        .await
    } else {
        let msg = if !stderr.trim().is_empty() {
            stderr.trim()
        } else {
            trimmed
        };
        send_json(
            stream,
            500,
            &json!({ "ok": false, "success": false, "error": msg }),
        )
        .await
    }
}

fn build_dns_benchmark_apply_args(val: &Value) -> Vec<String> {
    let mut args = vec!["dns_benchmark_apply".to_string()];
    if let Some(rec) = val.get("recommendation").filter(|v| v.is_object()) {
        if let Ok(raw) = serde_json::to_string(rec) {
            args.push(raw);
        }
        return args;
    }
    let has_array_fields = val.get("dns_server").is_some_and(Value::is_array)
        || val.get("bootstrap_dns_server").is_some_and(Value::is_array)
        || val.get("dns_fallback_server").is_some_and(Value::is_array);
    if has_array_fields {
        if let Ok(raw) = serde_json::to_string(val) {
            args.push(raw);
        }
        return args;
    }
    let dtype = json_str(val, &["dns_type"]);
    let daddr = json_str(val, &["dns_server"]);
    if !dtype.is_empty() || !daddr.is_empty() {
        args.push(dtype.to_string());
        if !daddr.is_empty() {
            args.push(daddr.to_string());
        }
    }
    args
}

async fn dispatch_fuzzer_api(
    stream: &mut TcpStream,
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    method: &str,
    path: &str,
    query: &str,
    body: &[u8],
) -> anyhow::Result<bool> {
    let is_fuzzer_route = matches!(
        (method, path),
        ("GET", "/api/fuzzer/strategies")
            | ("POST", "/api/fuzzer/start")
            | ("GET", "/api/fuzzer/status")
            | ("POST", "/api/fuzzer/stop")
            | ("GET", "/api/fuzzer/device-profiles")
            | ("POST", "/api/fuzzer/apply-device")
            | ("POST", "/api/fuzzer/apply")
            | ("POST", "/api/fuzzer/auto-apply")
            | ("POST", "/api/fuzzer/ai-synthesize")
            | ("GET", "/api/fuzzer/patterns")
            | ("POST", "/api/fuzzer/patterns")
            | ("POST", "/api/fuzzer/patterns/reset")
            | ("POST", "/api/fuzzer/detect-dpi")
            | ("GET", "/api/fuzzer/history")
            | ("POST", "/api/fuzzer/history/clear")
            | ("DELETE", "/api/fuzzer/history")
            | ("POST", "/api/fuzzer/inspect/start")
            | ("GET", "/api/fuzzer/inspect/status")
            | ("POST", "/api/fuzzer/inspect/stop")
    );
    if !is_fuzzer_route {
        return Ok(false);
    }

    #[cfg(not(feature = "fuzzer"))]
    {
        let _ = (state, core, query, body);
        send_requires_full(stream).await?;
        Ok(true)
    }

    #[cfg(feature = "fuzzer")]
    {
        match (method, path) {
            ("GET", "/api/fuzzer/strategies") => {
                let mode = extract_single_query_param(query, "mode")
                    .unwrap_or_else(|| "presets".to_string());
                let engine = extract_single_query_param(query, "engine").unwrap_or_default();
                let target = extract_single_query_param(query, "target").unwrap_or_default();
                let args = vec!["fuzzer_strategies".to_string(), mode, engine, target];
                Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
            }
            ("POST", "/api/fuzzer/start") => {
                let Ok(val) = parse_optional_json_object(body) else {
                    send_err(stream, 400, "invalid json").await?;
                    return Ok(true);
                };
                let engine = json_str(&val, &["engine"]);
                let target = json_str(&val, &["target"]);
                let custom_url = json_str_or_list(&val, &["custom_url", "custom_targets"]);
                let rule_section = json_str(&val, &["rule_section", "section"]);
                let custom_file = json_str(&val, &["custom_file"]);
                let mode = {
                    let m = json_str(&val, &["mode"]);
                    if m.is_empty() { "presets" } else { m }
                };
                let timeout_secs = val
                    .get("timeout_secs")
                    .and_then(|v| {
                        v.as_u64()
                            .map(|n| n.to_string())
                            .or_else(|| v.as_str().map(|s| s.trim().to_string()))
                    })
                    .unwrap_or_default();
                let device_profile = {
                    let p = json_str(&val, &["device_profile"]);
                    if p.is_empty() { "auto" } else { p }
                };
                let args = vec![
                    "fuzzer_start".to_string(),
                    engine.to_string(),
                    target.to_string(),
                    custom_url,
                    rule_section.to_string(),
                    custom_file.to_string(),
                    mode.to_string(),
                    timeout_secs,
                    device_profile.to_string(),
                ];
                Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
            }
            ("GET", "/api/fuzzer/status") => {
                let args = vec!["fuzzer_status".to_string()];
                Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
            }
            ("POST", "/api/fuzzer/stop") => {
                let args = vec!["fuzzer_stop".to_string()];
                Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
            }
            ("GET", "/api/fuzzer/device-profiles") => {
                let args = vec!["fuzzer_device_profiles".to_string()];
                Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
            }
            ("POST", "/api/fuzzer/apply-device") => {
                let Ok(val) = serde_json::from_slice::<Value>(body) else {
                    send_err(stream, 400, "invalid json").await?;
                    return Ok(true);
                };
                let raw = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
                let args = vec!["fuzzer_apply_device".to_string(), raw];
                Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
            }
            ("POST", "/api/fuzzer/apply") => {
                let Ok(val) = parse_optional_json_object(body) else {
                    send_err(stream, 400, "invalid json").await?;
                    return Ok(true);
                };
                let engine = {
                    let e = json_str(&val, &["engine"]);
                    if e.is_empty() { "desync" } else { e }
                };
                let strategy_args = json_str(&val, &["args", "strategy"]);
                let target_rule = json_str(&val, &["target_rule", "section"]);
                let args = vec![
                    "fuzzer_apply".to_string(),
                    engine.to_string(),
                    strategy_args.to_string(),
                    target_rule.to_string(),
                ];
                Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
            }
            ("POST", "/api/fuzzer/auto-apply") => {
                let Ok(val) = parse_optional_json_object(body) else {
                    send_err(stream, 400, "invalid json").await?;
                    return Ok(true);
                };
                let target_rule = json_str(&val, &["target_rule", "section"]);
                let args = vec!["fuzzer_auto_apply".to_string(), target_rule.to_string()];
                Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
            }
            ("POST", "/api/fuzzer/ai-synthesize") => {
                let Ok(val) = parse_optional_json_object(body) else {
                    send_err(stream, 400, "invalid json").await?;
                    return Ok(true);
                };
                let target = {
                    let t = json_str(&val, &["target"]);
                    if t.is_empty() { "youtube_suite" } else { t }
                };
                let prompt = json_str(&val, &["prompt", "context"]);
                // Match ubus_bridge positional layout: rest[1] = target, rest[3] = prompt.
                let args = vec![
                    "fuzzer_ai_synthesize".to_string(),
                    String::new(),
                    target.to_string(),
                    String::new(),
                    prompt.to_string(),
                ];
                Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
            }
            ("GET", "/api/fuzzer/patterns") => {
                let args = vec!["fuzzer_get_patterns".to_string()];
                Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
            }
            ("POST", "/api/fuzzer/patterns") => {
                let Ok(val) = serde_json::from_slice::<Value>(body) else {
                    send_err(stream, 400, "invalid json").await?;
                    return Ok(true);
                };
                let raw = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
                let args = vec!["fuzzer_save_patterns".to_string(), raw];
                Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
            }
            ("POST", "/api/fuzzer/patterns/reset") => {
                let args = vec!["fuzzer_reset_patterns".to_string()];
                Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
            }
            ("POST", "/api/fuzzer/detect-dpi") => {
                let Ok(val) = parse_optional_json_object(body) else {
                    send_err(stream, 400, "invalid json").await?;
                    return Ok(true);
                };
                let target = {
                    let t = json_str(&val, &["target"]);
                    if t.is_empty() { "youtube_suite" } else { t }
                };
                let custom_url = json_str(&val, &["custom_url"]);
                let args = vec![
                    "fuzzer_detect_dpi".to_string(),
                    target.to_string(),
                    custom_url.to_string(),
                ];
                Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
            }
            ("GET", "/api/fuzzer/history") => {
                let args = vec!["fuzzer_history".to_string()];
                Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
            }
            ("POST", "/api/fuzzer/history/clear") | ("DELETE", "/api/fuzzer/history") => {
                let args = vec!["fuzzer_clear_history".to_string()];
                Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
            }
            ("POST", "/api/fuzzer/inspect/start") => {
                let Ok(val) = parse_optional_json_object(body) else {
                    send_err(stream, 400, "invalid json").await?;
                    return Ok(true);
                };
                let target = {
                    let t = json_str(&val, &["target", "ruleset"]);
                    if t.is_empty() { "youtube_suite" } else { t }
                };
                let custom_targets = json_str_or_list(&val, &["custom_targets", "custom_domains"]);
                let brute = val.get("brute").and_then(Value::as_bool).unwrap_or(false);
                let verify_kb = val
                    .get("verify_kb")
                    .or_else(|| val.get("payload_size"))
                    .and_then(|v| {
                        v.as_u64()
                            .map(|n| n.to_string())
                            .or_else(|| v.as_str().map(|s| s.trim().to_string()))
                    })
                    .unwrap_or_else(|| "64".to_string());
                let probe_protocols = val
                    .get("probe_protocols")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                let args = vec![
                    "fuzzer_inspect_start".to_string(),
                    target.to_string(),
                    custom_targets,
                    if brute { "1" } else { "0" }.to_string(),
                    verify_kb,
                    if probe_protocols { "1" } else { "0" }.to_string(),
                ];
                Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
            }
            ("GET", "/api/fuzzer/inspect/status") => {
                let args = vec!["fuzzer_inspect_status".to_string()];
                Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
            }
            ("POST", "/api/fuzzer/inspect/stop") => {
                let args = vec!["fuzzer_inspect_stop".to_string()];
                Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
pub(super) async fn dispatch_parity_api(
    stream: &mut TcpStream,
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    method: &str,
    path: &str,
    query: &str,
    body: &[u8],
) -> anyhow::Result<bool> {
    let path = if path.len() > 1 {
        path.trim_end_matches('/')
    } else {
        path
    };
    if path.starts_with("/api/fuzzer/") {
        return Box::pin(dispatch_fuzzer_api(
            stream, state, core, method, path, query, body,
        ))
        .await;
    }

    match (method, path) {
        ("POST", "/api/dns/benchmark/start") => {
            let args = vec!["dns_benchmark_async".to_string()];
            Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
        }
        ("GET", "/api/dns/benchmark/status") => {
            send_json(
                stream,
                200,
                &ubus_bridge::read_dns_benchmark_status_cached(),
            )
            .await?;
        }
        ("POST", "/api/dns/benchmark/stop") => {
            let args = vec!["dns_benchmark_stop".to_string()];
            Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
        }
        ("POST", "/api/dns/benchmark/apply") => {
            let Ok(val) = parse_optional_json_object(body) else {
                send_err(stream, 400, "invalid json").await?;
                return Ok(true);
            };
            let args = build_dns_benchmark_apply_args(&val);
            Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
        }
        ("GET", "/api/core/telemetry-snapshot") => {
            let args = vec!["core_telemetry_snapshot".to_string()];
            Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
        }
        ("POST", "/api/core/autostart") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                send_err(stream, 400, "invalid json").await?;
                return Ok(true);
            };
            let Some(enabled) = val.get("enabled").and_then(Value::as_bool) else {
                send_json(
                    stream,
                    400,
                    &json!({"ok": false, "error": "enabled (boolean) is required"}),
                )
                .await?;
                return Ok(true);
            };
            let args = vec![if enabled { "enable" } else { "disable" }.to_string()];
            Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
        }
        ("GET", "/api/core/config") => {
            let masked = parse_bool_query(query, "masked", true);
            let want_json = extract_single_query_param(query, "format")
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("json"));
            let mut args = vec!["show_tachyon_core_config".to_string()];
            if want_json {
                args.push("json".to_string());
            }
            if !masked {
                args.push("raw".to_string());
            }
            let (code, stdout, stderr) =
                Box::pin(ubus_bridge::execute_tachyon_cli(&args, state, core)).await;
            let trimmed = stdout.trim();
            if code != 0 {
                let msg = if !stderr.trim().is_empty() {
                    stderr.trim()
                } else {
                    trimmed
                };
                send_json(
                    stream,
                    500,
                    &json!({ "ok": false, "success": false, "error": msg }),
                )
                .await?;
            } else if want_json {
                let config =
                    serde_json::from_str::<Value>(trimmed).unwrap_or_else(|_| json!(trimmed));
                send_json(
                    stream,
                    200,
                    &json!({
                        "ok": true,
                        "success": true,
                        "masked": masked,
                        "format": "json",
                        "config": config
                    }),
                )
                .await?;
            } else {
                send_json(
                    stream,
                    200,
                    &json!({
                        "ok": true,
                        "success": true,
                        "masked": masked,
                        "format": "yaml",
                        "config": trimmed
                    }),
                )
                .await?;
            }
        }
        ("GET", "/api/diagnostics/global-check") => {
            let masked = parse_bool_query(query, "masked", true);
            let mut args = vec!["global_check".to_string()];
            if masked {
                args.push("masked".to_string());
            }
            let (code, stdout, _) =
                Box::pin(ubus_bridge::execute_tachyon_cli(&args, state, core)).await;
            let report = stdout.trim();
            send_json(
                stream,
                200,
                &json!({
                    "ok": code == 0,
                    "success": code == 0,
                    "masked": masked,
                    "report": report,
                    "output": report,
                }),
            )
            .await?;
        }
        ("GET", "/api/diagnostics/dns-available") => {
            let args = vec!["check_dns_available".to_string()];
            Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
        }
        ("GET", "/api/diagnostics/core-check") => {
            let args = vec!["check_tachyon_core".to_string()];
            Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
        }
        ("GET", "/api/diagnostics/nft-check") => {
            let args = vec!["check_nft".to_string()];
            Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
        }
        ("GET", "/api/diagnostics/inbounds-check") => {
            let args = vec!["check_inbounds".to_string()];
            Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
        }
        ("GET", "/api/diagnostics/proxy-check") => {
            let args = vec!["check_proxy".to_string()];
            let (code, stdout, _) =
                Box::pin(ubus_bridge::execute_tachyon_cli(&args, state, core)).await;
            let report = stdout.trim();
            send_json(
                stream,
                200,
                &json!({
                    "ok": code == 0,
                    "success": code == 0,
                    "exit_code": code,
                    "report": report,
                    "output": report,
                }),
            )
            .await?;
        }
        ("GET", "/api/diagnostics/stability-report") => {
            let args = vec!["stability_report".to_string()];
            Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
        }
        ("GET", "/api/diagnostics/stability-status") => {
            let args = vec!["stability_status".to_string()];
            Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
        }
        ("GET", "/api/diagnostics/server-stats") => {
            let args = vec!["server_stats".to_string()];
            Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
        }
        ("POST", "/api/diagnostics/server-probe") => {
            let Ok(val) = parse_optional_json_object(body) else {
                send_err(stream, 400, "invalid json").await?;
                return Ok(true);
            };
            let target = json_str(&val, &["target", "server", "id", "tag"]);
            let mut args = vec!["server_probe".to_string()];
            if !target.is_empty() {
                args.push(target.to_string());
            }
            Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
        }
        ("POST", "/api/diagnostics/server-probe-all") => {
            let args = vec!["server_probe_all".to_string()];
            Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
        }
        ("POST", "/api/diagnostics/server-stats/reset") => {
            let args = vec!["server_stats_reset".to_string()];
            Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
        }
        ("POST", "/api/diagnostics/service-check/targets") => {
            let Ok(val) = parse_optional_json_object(body) else {
                send_err(stream, 400, "invalid json").await?;
                return Ok(true);
            };
            let all = val.get("all").and_then(Value::as_bool).unwrap_or(false);
            let mut args = vec![
                "service_health_check".to_string(),
                "get-targets".to_string(),
            ];
            if all {
                args.push("all".to_string());
            }
            Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
        }
        ("POST", "/api/diagnostics/service-check/domain") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                send_err(stream, 400, "invalid json").await?;
                return Ok(true);
            };
            let domain = json_str(&val, &["domain"]);
            if domain.is_empty() {
                send_json(
                    stream,
                    400,
                    &json!({"ok": false, "error": "domain is required"}),
                )
                .await?;
                return Ok(true);
            }
            let section = json_str(&val, &["section"]);
            let route_type = json_str(&val, &["route_type", "expected_route"]);
            let payload = json!({
                "domain": domain,
                "section": if section.is_empty() { "Custom" } else { section },
                "route_type": route_type,
            });
            let raw = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string());
            let args = vec![
                "service_health_check".to_string(),
                "check-domain".to_string(),
                raw,
            ];
            Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
        }
        ("POST", "/api/diagnostics/leak-check/start") => {
            let Ok(val) = parse_optional_json_object(body) else {
                send_err(stream, 400, "invalid json").await?;
                return Ok(true);
            };
            let plus = val.get("plus").and_then(Value::as_bool).unwrap_or(false);
            let mut args = vec!["leak_check_async".to_string()];
            if plus {
                args.push("plus".to_string());
            }
            Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
        }
        ("GET", "/api/diagnostics/leak-check/status") => {
            let job_id = extract_single_query_param(query, "job_id").unwrap_or_default();
            let mut args = vec!["leak_check_status".to_string()];
            if !job_id.trim().is_empty() {
                args.push(job_id.trim().to_string());
            }
            Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
        }
        ("GET", "/api/diagnostics/ai-doctor/last") => {
            #[cfg(not(feature = "ai-doctor"))]
            {
                send_requires_full(stream).await?;
            }
            #[cfg(feature = "ai-doctor")]
            {
                let res = Box::pin(ubus_bridge::read_ai_doctor_last_cached()).await;
                send_json(stream, 200, &res).await?;
            }
        }
        ("POST", "/api/devices/bypass") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                send_err(stream, 400, "invalid json").await?;
                return Ok(true);
            };
            let mut ip = json_str(&val, &["ip"]).to_string();
            if ip.is_empty() {
                let mac = json_str(&val, &["mac"]).to_ascii_lowercase();
                if !mac.is_empty()
                    && let Ok(devs) =
                        tokio::task::spawn_blocking(sys_info::discover_lan_devices).await
                    && let Some(found) = devs.into_iter().find(|d| d.mac.eq_ignore_ascii_case(&mac))
                {
                    ip = found.ip;
                }
            }
            if ip.is_empty() {
                send_json(
                    stream,
                    400,
                    &json!({"ok": false, "success": false, "error": "ip or resolvable mac is required"}),
                )
                .await?;
                return Ok(true);
            }
            let Ok(parsed_ip) = ip.trim().parse::<std::net::IpAddr>() else {
                send_json(
                    stream,
                    400,
                    &json!({"ok": false, "success": false, "error": "invalid ip address"}),
                )
                .await?;
                return Ok(true);
            };
            let mode = match val.get("bypass").and_then(Value::as_bool) {
                Some(true) => "enable",
                Some(false) => "disable",
                None => "toggle",
            };
            let args = vec![
                "toggle_client_bypass".to_string(),
                parsed_ip.to_string(),
                mode.to_string(),
            ];
            Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
        }
        ("GET", "/api/updates/edition/preflight") | ("POST", "/api/updates/edition/preflight") => {
            let (target, with_core) = if method == "GET" {
                let t = extract_single_query_param(query, "target")
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "light".to_string());
                let wc = parse_bool_query(query, "with_core", false);
                (t, wc)
            } else {
                let Ok(val) = parse_optional_json_object(body) else {
                    send_err(stream, 400, "invalid json").await?;
                    return Ok(true);
                };
                let t = {
                    let s = json_str(&val, &["target", "edition"]);
                    if s.is_empty() { "light" } else { s }
                };
                let wc = val
                    .get("with_core")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                (t.to_string(), wc)
            };
            let res = Box::pin(crate::updater::check_edition_switch_preflight(
                state, core, &target, with_core,
            ))
            .await;
            send_json(stream, 200, &res).await?;
        }
        ("POST", "/api/updates/edition/switch") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                send_err(stream, 400, "invalid json").await?;
                return Ok(true);
            };
            let target = json_str(&val, &["target", "edition"]);
            let with_core = val
                .get("with_core")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            match Box::pin(crate::updater::switch_edition(core, target, with_core)).await {
                Ok(res) => send_json(stream, 200, &res).await?,
                Err(err) => {
                    send_json(
                        stream,
                        400,
                        &json!({"ok": false, "success": false, "error": err}),
                    )
                    .await?;
                }
            }
        }
        ("GET", "/api/components/releases") => {
            let comp = extract_single_query_param(query, "component")
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "tachyon-core".to_string());
            let count = extract_single_query_param(query, "count")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(10);
            let page = extract_single_query_param(query, "page")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(1);
            let res = Box::pin(crate::updater::list_releases(core, &comp, count, page)).await;
            send_json(stream, 200, &res).await?;
        }
        ("GET", "/api/components/compare") => {
            let comp = extract_single_query_param(query, "component")
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "tachyon".to_string());
            let base = extract_single_query_param(query, "base").unwrap_or_default();
            let head = extract_single_query_param(query, "head").unwrap_or_default();
            if base.trim().is_empty() || head.trim().is_empty() {
                send_json(
                    stream,
                    400,
                    &json!({
                        "ok": false,
                        "error": "base and head commit sha are required",
                        "commits": [],
                    }),
                )
                .await?;
                return Ok(true);
            }
            let res = Box::pin(crate::updater::compare_component_commits(
                core, &comp, &base, &head,
            ))
            .await;
            send_json(stream, 200, &res).await?;
        }
        ("POST", "/api/components/install-version") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                send_err(stream, 400, "invalid json").await?;
                return Ok(true);
            };
            let comp = {
                let s = json_str(&val, &["component", "id"]);
                if s.is_empty() { "tachyon-core" } else { s }
            };
            let tag = json_str(&val, &["tag", "version"]);
            if tag.is_empty() {
                send_json(
                    stream,
                    400,
                    &json!({"ok": false, "success": false, "error": "tag or version is required"}),
                )
                .await?;
                return Ok(true);
            }
            let res = Box::pin(crate::updater::start_component_action(
                core,
                comp,
                "install_version",
                Some(tag),
            ))
            .await;
            send_json(stream, 200, &res).await?;
        }
        ("GET", "/api/components/jobs/status") => {
            let job_id = extract_single_query_param(query, "job_id").unwrap_or_default();
            let args = vec!["component_action_status".to_string(), job_id];
            Box::pin(dispatch_ubus_cli_json(stream, state, core, &args)).await?;
        }
        ("GET", "/api/core/switch-history") => {
            Box::pin(handle_core_switch_history(stream, state, core, query)).await?;
        }
        ("GET", "/api/components/jobs/log") => {
            let job_id = extract_single_query_param(query, "job_id").unwrap_or_default();
            let offset = extract_single_query_param(query, "offset")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0);
            send_json(stream, 200, &crate::updater::read_job_log(&job_id, offset)).await?;
        }
        _ => return Ok(false),
    }

    Ok(true)
}

#[cfg(not(feature = "switch-history"))]
async fn handle_core_switch_history(
    stream: &mut TcpStream,
    _state: &Arc<AppState>,
    _core: &Arc<CoreManager>,
    _query: &str,
) -> anyhow::Result<()> {
    send_json(
        stream,
        200,
        &json!({
            "events": [],
            "stats": Value::Null,
            "disabled": true,
            "requires_full": true,
            "edition": crate::store::TACHYON_EDITION,
        }),
    )
    .await
}

#[cfg(feature = "switch-history")]
async fn handle_core_switch_history(
    stream: &mut TcpStream,
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    query: &str,
) -> anyhow::Result<()> {
    let limit = extract_single_query_param(query, "limit")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(crate::switch_history::LIMIT);
    let group = extract_single_query_param(query, "group").unwrap_or_default();
    let reason = extract_single_query_param(query, "reason").unwrap_or_default();
    match crate::switch_history::recent(&crate::switch_history::path(), limit, &group, &reason) {
        Ok(events) => {
            let store_snap = state.data.read().await;
            let tag_map = crate::ubus_bridge::build_telemetry_tag_display_map(&store_snap);
            let mut tag_cache: std::collections::HashMap<String, String> =
                std::collections::HashMap::new();
            let enriched: Vec<Value> = events
                .into_iter()
                .map(|ev| {
                    let mut val =
                        crate::store::to_json_value_via_compact(&ev).unwrap_or(Value::Null);
                    if let Some(obj) = val.as_object_mut() {
                        for (raw_key, disp_key) in [
                            ("group", "group_display_name"),
                            ("from", "from_display_name"),
                            ("to", "to_display_name"),
                            ("primary", "primary_display_name"),
                        ] {
                            if let Some(raw_val) = obj
                                .get(raw_key)
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_owned)
                            {
                                let resolved = if let Some(cached) = tag_cache.get(&raw_val) {
                                    cached.clone()
                                } else {
                                    let name =
                                        crate::ubus_bridge::resolve_telemetry_tag_display_name(
                                            &raw_val,
                                            &tag_map,
                                            &store_snap,
                                        );
                                    tag_cache.insert(raw_val, name.clone());
                                    name
                                };
                                obj.insert(disp_key.to_string(), json!(resolved));
                            }
                        }
                    }
                    val
                })
                .collect();
            drop(store_snap);
            send_json(
                stream,
                200,
                &json!({ "events": enriched, "stats": core.switch_history_stats() }),
            )
            .await
        }
        Err(_) => {
            send_json(
                stream,
                500,
                &json!({ "ok": false, "error": "Switch history unavailable" }),
            )
            .await
        }
    }
}
