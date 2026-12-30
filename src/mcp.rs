//! Model Context Protocol (MCP) JSON-RPC 2.0 server (`/mcp` HTTP and `tachyon mcp` stdio).
//!
//! Exposes redacted router diagnostics, `route_explain`, `config_plan`, and quick fixes to LLM agents.

use std::io::{BufRead, Write};
use std::sync::Arc;

use serde_json::{Value, json};

use crate::core_mgr::CoreManager;
use crate::crypto_gen;
use crate::diagnostics;
use crate::store::AppState;
use crate::transaction;
use crate::watchdog;

#[inline(never)]
fn mcp_tools_list_response(id: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "tools": [
                {
                    "name": "get_status",
                    "description": "Get redacted system, core, and doctor status",
                    "inputSchema": { "type": "object", "properties": {} }
                },
                {
                    "name": "route_explain",
                    "description": "Simulate packet routing across active sections and optionally verify inbound/auth_user against live engine route-check",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "client_ip": { "type": "string" },
                            "target": { "type": "string" },
                            "port": { "type": "integer" },
                            "protocol": { "type": "string" },
                            "inbound": { "type": "string" },
                            "auth_user": { "type": "string" }
                        },
                        "required": ["target"]
                    }
                },
                {
                    "name": "config_plan",
                    "description": "Validate current configuration and check for collisions",
                    "inputSchema": { "type": "object", "properties": {} }
                },
                {
                    "name": "apply_quick_fix",
                    "description": "Run an automated quick-fix action by ID with before/after verification or dry-run preview",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "fix_id": { "type": "string" },
                            "dry_run": { "type": "boolean" },
                            "force": { "type": "boolean" }
                        },
                        "required": ["fix_id"]
                    }
                },
                {
                    "name": "run_doctor_repair",
                    "description": "Run Doctor diagnostics and apply safe or approved remediation fixes in causal order",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "allow_config": { "type": "boolean" },
                            "fix_ids": {
                                "type": "array",
                                "items": { "type": "string" }
                            }
                        }
                    }
                },
                {
                    "name": "get_core_health",
                    "description": "Get live tachyon-core telemetry: memory, FDs, UDP NAT, FakeIP pool, DNS servers, and per-outbound DialErrorClass health",
                    "inputSchema": { "type": "object", "properties": {} }
                },
                {
                    "name": "get_anomalies",
                    "description": "Get domains experiencing repeated connection failures in the last 5 minutes",
                    "inputSchema": { "type": "object", "properties": {} }
                },
                {
                    "name": "get_flight_failures",
                    "description": "Get recent failed, rejected, or zero-transfer sessions from Flight Recorder filtered by outbound, inbound, host, auth_user, or time",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "outbound": { "type": "string" },
                            "inbound": { "type": "string" },
                            "host": { "type": "string" },
                            "auth_user": { "type": "string" },
                            "since_ms": { "type": "integer" },
                            "only_failed": { "type": "boolean" },
                            "limit": { "type": "integer" }
                        }
                    }
                },
                {
                    "name": "get_core_logs",
                    "description": "Get recent structured tachyon-core logs filtered by severity level",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "level": { "type": "string" },
                            "limit": { "type": "integer" }
                        }
                    }
                },
                {
                    "name": "capture_blackbox",
                    "description": "Capture an anonymized diagnostic Blackbox snapshot to tmpfs (no NAND flash wear)",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "reason": { "type": "string" }
                        }
                    }
                },
                {
                    "name": "flush_dns",
                    "description": "Flush tachyon-core DNS response cache and/or upstream address resolution cache",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "scope": { "type": "string", "enum": ["cache", "upstream", "all"] }
                        }
                    }
                },
                {
                    "name": "reset_outbound",
                    "description": "Reset/rebind an outbound (e.g. WireGuard rebind / Urltest probe) and optionally close stalled sessions",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "tag": { "type": "string" },
                            "close_sessions": { "type": "boolean" },
                            "stalled_only_ms": { "type": "integer" }
                        },
                        "required": ["tag"]
                    }
                }
            ]
        }
    })
}

#[inline(never)]
fn mcp_build_support_bundle<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Value> + Send + 'a>> {
    Box::pin(async move {
        Box::pin(diagnostics::refresh_live_telemetry(state, core)).await;
        Box::pin(diagnostics::build_support_bundle_with_core(state, core)).await
    })
}

#[inline(never)]
fn mcp_apply_quick_fix<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    fix_id: &'a str,
    dry_run: bool,
    force: bool,
) -> std::pin::Pin<
    Box<
        dyn std::future::Future<Output = anyhow::Result<diagnostics::VerifiedFixResult>>
            + Send
            + 'a,
    >,
> {
    Box::pin(async move {
        Box::pin(diagnostics::refresh_live_telemetry(state, core)).await;
        Box::pin(diagnostics::apply_quick_fix_verified_with_trigger(
            state, core, fix_id, dry_run, force, "mcp",
        ))
        .await
    })
}

#[inline(never)]
fn mcp_run_local_doctor<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = diagnostics::DoctorReport> + Send + 'a>> {
    Box::pin(async move {
        Box::pin(diagnostics::refresh_live_telemetry(state, core)).await;
        Box::pin(diagnostics::run_local_doctor_with_core(state, core)).await
    })
}

#[inline(never)]
fn mcp_read_resource<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    id: Value,
    uri: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Value> + Send + 'a>> {
    Box::pin(async move {
        let res_val = match uri {
            "tachyon://status" => mcp_build_support_bundle(state, core).await,
            "tachyon://config-plan" => {
                let d = state.data.read().await;
                json!(transaction::analyze_config_plan(&d))
            }
            "tachyon://doctor" => {
                json!(mcp_run_local_doctor(state, core).await)
            }
            "tachyon://fixes-catalog" => {
                let items: Vec<Value> = crate::remediation::catalog_json_for_current_host(true)
                    .into_iter()
                    .filter(|v| {
                        v.get("applicable")
                            .and_then(Value::as_bool)
                            .unwrap_or(false)
                    })
                    .collect();
                json!({ "items": items })
            }
            "tachyon://health" => Box::pin(core.get_core_health())
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() })),
            "tachyon://anomalies" => Box::pin(core.get_core_anomalies())
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() })),
            _ => json!({ "error": format!("Unknown resource URI: {uri}") }),
        };
        let redacted = crypto_gen::redact_json_value(&res_val);
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "contents": [{
                    "uri": uri,
                    "mimeType": "application/json",
                    "text": serde_json::to_string_pretty(&redacted).unwrap_or_default()
                }]
            }
        })
    })
}

#[inline(never)]
fn mcp_capture_blackbox<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    reason: &'a str,
) -> std::pin::Pin<
    Box<
        dyn std::future::Future<Output = anyhow::Result<crate::store::BlackboxSummary>> + Send + 'a,
    >,
> {
    Box::pin(async move {
        Box::pin(diagnostics::refresh_live_telemetry(state, core)).await;
        Box::pin(watchdog::capture_blackbox(state, core, reason)).await
    })
}

#[inline(never)]
fn mcp_route_explain<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    args: &'a Value,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Value> + Send + 'a>> {
    Box::pin(async move {
        let client_ip = args
            .get("client_ip")
            .and_then(Value::as_str)
            .unwrap_or("192.168.1.100");
        let target = args
            .get("target")
            .and_then(Value::as_str)
            .unwrap_or("youtube.com");
        let port = args.get("port").and_then(Value::as_u64).unwrap_or(443) as u16;
        let proto = args
            .get("protocol")
            .and_then(Value::as_str)
            .unwrap_or("tcp");
        let inbound = args.get("inbound").and_then(Value::as_str);
        let auth_user = args.get("auth_user").and_then(Value::as_str);
        let store = Box::new(state.data.read().await.clone());
        if inbound.is_some_and(|s| !s.trim().is_empty())
            || auth_user.is_some_and(|s| !s.trim().is_empty())
        {
            Box::pin(diagnostics::explain_route_with_engine_ctx(
                core, &store, client_ip, target, port, proto, inbound, auth_user,
            ))
            .await
        } else {
            let mut sim = json!(diagnostics::explain_route(
                &store, client_ip, target, port, proto
            ));
            sim["evidence_kind"] = json!("simulation");
            sim
        }
    })
}

#[inline(never)]
fn mcp_run_doctor_repair<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    args: &'a Value,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Value> + Send + 'a>> {
    Box::pin(async move {
        let allow_config = args
            .get("allow_config")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let fix_ids: Vec<String> = args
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
        Box::pin(diagnostics::refresh_live_telemetry(state, core)).await;
        let res = Box::pin(crate::remediation::apply_doctor_plan(
            state, core, mode, "mcp",
        ))
        .await;
        json!(res)
    })
}

#[inline(never)]
fn mcp_get_flight_failures<'a>(
    core: &'a Arc<CoreManager>,
    args: &'a Value,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Value> + Send + 'a>> {
    Box::pin(async move {
        let only_failed = args
            .get("only_failed")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let outbound = args.get("outbound").and_then(Value::as_str);
        let inbound = args.get("inbound").and_then(Value::as_str);
        let host = args.get("host").and_then(Value::as_str);
        let auth_user = args.get("auth_user").and_then(Value::as_str);
        let since_ms = args.get("since_ms").and_then(Value::as_u64);
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(20)
            .clamp(1, 100) as usize;
        match Box::pin(core.get_core_flight_query(
            only_failed,
            outbound,
            inbound,
            host,
            auth_user,
            since_ms,
            limit,
        ))
        .await
        {
            Ok(mut val) => {
                if let Some(obj) = val.as_object_mut() {
                    let matched_count = obj
                        .get("entries")
                        .and_then(Value::as_array)
                        .map_or(0, Vec::len);
                    let found = matched_count > 0;
                    obj.insert("evidence_kind".to_string(), json!("runtime"));
                    obj.insert("found".to_string(), json!(found));
                    obj.insert("matched_count".to_string(), json!(matched_count));
                    if !found {
                        obj.insert(
                            "note".to_string(),
                            json!("No matching flight entries found for the specified filters; an empty filtered result does not prove traffic succeeded."),
                        );
                    }
                }
                val
            }
            Err(e) => {
                json!({ "ok": false, "evidence_kind": "runtime", "found": false, "error": e.to_string() })
            }
        }
    })
}

#[inline(never)]
fn mcp_tools_call<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    id: Value,
    params: &'a Value,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Value> + Send + 'a>> {
    Box::pin(async move {
        let tool_name = params.get("name").and_then(Value::as_str).unwrap_or("");
        let canonical_tool = tool_name.strip_prefix("tachyon_").unwrap_or(tool_name);
        let empty_args = Value::Null;
        let args = params.get("arguments").unwrap_or(&empty_args);
        let output = match canonical_tool {
            "get_status" => mcp_build_support_bundle(state, core).await,
            "route_explain" => mcp_route_explain(state, core, args).await,
            "config_plan" => {
                let d = state.data.read().await;
                json!(transaction::analyze_config_plan(&d))
            }
            "apply_quick_fix" => {
                let fix_id = args.get("fix_id").and_then(Value::as_str).unwrap_or("");
                let dry_run = args
                    .get("dry_run")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let force = args.get("force").and_then(Value::as_bool).unwrap_or(false);
                match mcp_apply_quick_fix(state, core, fix_id, dry_run, force).await {
                    Ok(res) => json!(res),
                    Err(e) => json!({ "ok": false, "error": e.to_string() }),
                }
            }
            "run_doctor_repair" => mcp_run_doctor_repair(state, core, args).await,
            "get_core_health" => Box::pin(core.get_core_health())
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() })),
            "get_anomalies" => Box::pin(core.get_core_anomalies())
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() })),
            "get_flight_failures" => mcp_get_flight_failures(core, args).await,
            "get_core_logs" => {
                let level = args.get("level").and_then(Value::as_str).unwrap_or("warn");
                let limit = args
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(50)
                    .clamp(1, 256) as usize;
                Box::pin(core.get_core_recent_logs(level, limit))
                    .await
                    .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }))
            }
            "capture_blackbox" => {
                let reason = args
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("manual");
                match mcp_capture_blackbox(state, core, reason).await {
                    Ok(summary) => json!({ "ok": true, "blackbox": summary }),
                    Err(e) => json!({ "ok": false, "error": e.to_string() }),
                }
            }
            "flush_dns" => {
                let scope = args.get("scope").and_then(Value::as_str).unwrap_or("all");
                Box::pin(core.flush_core_dns(scope))
                    .await
                    .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }))
            }
            "reset_outbound" => {
                let tag = args.get("tag").and_then(Value::as_str).unwrap_or("");
                let close_sessions = args
                    .get("close_sessions")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                let stalled_only_ms = args.get("stalled_only_ms").and_then(Value::as_u64);
                Box::pin(core.reset_core_outbound(tag, close_sessions, stalled_only_ms))
                    .await
                    .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }))
            }
            _ => json!({ "error": format!("Unknown tool: {tool_name}") }),
        };
        let redacted = crypto_gen::redact_json_value(&output);
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "content": [{
                    "type": "text",
                    "text": serde_json::to_string_pretty(&redacted).unwrap_or_default()
                }]
            }
        })
    })
}

#[inline(never)]
pub fn handle_mcp_rpc<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    req: &'a Value,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Value> + Send + 'a>> {
    Box::pin(async move {
        let id = req.get("id").cloned().unwrap_or(Value::Null);
        let method = req.get("method").and_then(Value::as_str).unwrap_or("");
        let empty_params = Value::Null;
        let params = req.get("params").unwrap_or(&empty_params);

        match method {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "serverInfo": {
                        "name": "tachyon-mcp",
                        "version": crate::store::TACHYON_VERSION
                    },
                    "capabilities": {
                        "tools": {},
                        "resources": {}
                    }
                }
            }),
            "resources/list" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "resources": [
                        { "uri": "tachyon://status", "name": "Router & Tachyon Status", "mimeType": "application/json" },
                        { "uri": "tachyon://config-plan", "name": "Compiled Configuration Plan", "mimeType": "application/json" },
                        { "uri": "tachyon://doctor", "name": "Local Diagnostics Report", "mimeType": "application/json" },
                        { "uri": "tachyon://fixes-catalog", "name": "Quick-Fix Catalog", "mimeType": "application/json" },
                        { "uri": "tachyon://health", "name": "Live tachyon-core Health", "mimeType": "application/json" },
                        { "uri": "tachyon://anomalies", "name": "Active Connection Anomalies", "mimeType": "application/json" }
                    ]
                }
            }),
            "resources/read" => {
                let uri = params.get("uri").and_then(Value::as_str).unwrap_or("");
                mcp_read_resource(state, core, id, uri).await
            }
            "tools/list" => mcp_tools_list_response(id),
            "tools/call" => mcp_tools_call(state, core, id, params).await,
            "notifications/initialized" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {}
            }),
            _ if method.starts_with("notifications/") => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {}
            }),
            _ => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {
                    "code": -32601,
                    "message": format!("Method not found: {method}")
                }
            }),
        }
    })
}

/// Run MCP server over stdin/stdout (`tachyon mcp`).
pub async fn run_stdio_mcp(state: Arc<AppState>, core: Arc<CoreManager>) -> anyhow::Result<()> {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else {
            break;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(trimmed) {
            Ok(req) => {
                let has_id = req.get("id").is_some_and(|v| !v.is_null());
                let resp = handle_mcp_rpc(&state, &core, &req).await;
                if has_id {
                    let mut out = serde_json::to_vec(&resp)?;
                    out.push(b'\n');
                    stdout.write_all(&out)?;
                    stdout.flush()?;
                }
            }
            Err(_) => {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": {
                        "code": -32700,
                        "message": "Parse error"
                    }
                });
                let mut out = serde_json::to_vec(&err_resp)?;
                out.push(b'\n');
                stdout.write_all(&out)?;
                stdout.flush()?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_mcp_tools_list_and_verified_dry_run_call() {
        let dir = std::env::temp_dir().join(format!("tachyon-mcp-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
        let core = CoreManager::new(Arc::clone(&state));

        let list_resp = handle_mcp_rpc(
            &state,
            &core,
            &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
        )
        .await;
        let tools = list_resp["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 12);
        for required in [
            "get_core_health",
            "get_anomalies",
            "get_flight_failures",
            "get_core_logs",
            "capture_blackbox",
            "flush_dns",
            "reset_outbound",
            "run_doctor_repair",
        ] {
            assert!(
                tools.iter().any(|t| t["name"] == required),
                "missing tool {required}"
            );
        }

        let fix_resp = handle_mcp_rpc(
            &state,
            &core,
            &json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {
                    "name": "apply_quick_fix",
                    "arguments": { "fix_id": "trim_core_memory", "dry_run": true }
                }
            }),
        )
        .await;
        let text = fix_resp["result"]["content"][0]["text"].as_str().unwrap();
        let parsed: Value = serde_json::from_str(text).unwrap();
        assert_eq!(parsed["ok"], true);
        assert_eq!(parsed["dry_run"], true);
        assert_eq!(parsed["risk_tier"], "safe");

        let route_resp = handle_mcp_rpc(
            &state,
            &core,
            &json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "route_explain",
                    "arguments": {
                        "client_ip": "192.168.1.100",
                        "target": "example.com",
                        "port": 443,
                        "protocol": "tcp"
                    }
                }
            }),
        )
        .await;
        let route_text = route_resp["result"]["content"][0]["text"]
            .as_str()
            .expect("route_explain text");
        let route: Value = serde_json::from_str(route_text).expect("route_explain JSON");
        assert_eq!(route["target"], "example.com");
        assert_eq!(route["port"], 443);
        assert_eq!(route["protocol"], "tcp");
        assert_eq!(route["evidence_kind"], "simulation");

        let flight_tool = tools
            .iter()
            .find(|t| t["name"] == "get_flight_failures")
            .unwrap();
        let flight_props = flight_tool["inputSchema"]["properties"]
            .as_object()
            .unwrap();
        for key in ["inbound", "host", "auth_user", "since_ms", "only_failed"] {
            assert!(flight_props.contains_key(key), "missing flight prop {key}");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_mcp_notifications_and_status_bundle_redaction_and_version() {
        let dir = std::env::temp_dir().join(format!("tachyon-mcp-644-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
        {
            let mut d = state.data.write().await;
            d.servers.push(crate::store::InboundServer {
                id: "srv_json_secret".into(),
                enabled: true,
                label: "Secret JSON Proxy".into(),
                protocol: "json_inbound".into(),
                isolate_lan_for_users: true,
                inbound_json: r#"{"type":"http","tag":"custom-https","listen":"192.168.1.1","listen_port":8443,"users":[{"username":"alice","password":"TOP-SECRET-JSON-PASSWORD"}],"tls":{"enabled":true,"key_path":"/etc/key"}}"#.into(),
                ..Default::default()
            });
            d.outbound_sources.push(crate::store::OutboundSource {
                id: "sub_secret".into(),
                source_type: "subscription".into(),
                subscription_urls: vec!["https://example.invalid/super-secret-sub".into()],
                cached_nodes: vec![crate::store::ParsedProxyNode {
                    tag: "Secret Node".into(),
                    protocol: "vless".into(),
                    raw_uri: "vless://secret-uuid@1.2.3.4:443#Node".into(),
                    ..Default::default()
                }],
                ..Default::default()
            });
        }
        let core = CoreManager::new(Arc::clone(&state));

        let notif = handle_mcp_rpc(
            &state,
            &core,
            &json!({"jsonrpc": "2.0", "id": 10, "method": "notifications/initialized"}),
        )
        .await;
        assert!(
            notif.get("error").is_none(),
            "notifications/initialized must not return error: {notif}"
        );
        assert_eq!(notif["result"], json!({}));

        let status_resp = handle_mcp_rpc(
            &state,
            &core,
            &json!({
                "jsonrpc": "2.0",
                "id": 11,
                "method": "tools/call",
                "params": { "name": "get_status", "arguments": {} }
            }),
        )
        .await;
        let text = status_resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap();
        assert!(
            !text.contains("super-secret-sub"),
            "subscription URL leaked in get_status: {text}"
        );
        let parsed: Value = serde_json::from_str(text).unwrap();
        assert_eq!(parsed["bundle_version"], crate::store::TACHYON_VERSION);
        let secret_src = parsed["config_redacted"]["outbound_sources"]
            .as_array()
            .and_then(|arr| arr.iter().find(|s| s["id"] == "sub_secret"))
            .expect("sub_secret must be present in config_redacted");
        assert_eq!(secret_src["subscription_urls"], json!(["[REDACTED]"]));
        assert!(secret_src.get("cached_nodes").is_none());
        assert_eq!(secret_src["cached_nodes_count"], json!(1));
        assert!(!text.contains("secret-uuid"));
        assert!(!text.contains("TOP-SECRET-JSON-PASSWORD"));
        let eff_inbs = parsed["effective_inbounds"]
            .as_array()
            .expect("effective_inbounds array");
        let custom_inb = eff_inbs
            .iter()
            .find(|s| s["id"] == "srv_json_secret")
            .expect("srv_json_secret present in effective_inbounds");
        assert_eq!(custom_inb["effective_tags"], json!(["custom-https"]));
        assert_eq!(custom_inb["isolate_lan_for_users"], json!(true));
        assert_eq!(
            custom_inb["effective_listeners"][0]["listen_port"],
            json!(8443)
        );
        assert_eq!(custom_inb["effective_listeners"][0]["has_tls"], json!(true));

        let doctor_resp = handle_mcp_rpc(
            &state,
            &core,
            &json!({
                "jsonrpc": "2.0",
                "id": 12,
                "method": "resources/read",
                "params": { "uri": "tachyon://doctor" }
            }),
        )
        .await;
        let doc_text = doctor_resp["result"]["contents"][0]["text"]
            .as_str()
            .unwrap();
        let doc_val: Value = serde_json::from_str(doc_text).unwrap();
        let findings = doc_val["findings"].as_array().unwrap();
        for f in findings {
            if matches!(f["id"].as_str(), Some("core_stopped") | Some("nft_missing")) {
                assert!(
                    !f["evidence"].is_null(),
                    "finding {} must include structured evidence",
                    f["id"]
                );
            }
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
