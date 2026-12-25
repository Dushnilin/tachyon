use super::http::*;
use super::*;

#[cfg(feature = "server-inbounds")]
#[derive(Debug, Clone)]
pub(super) struct BatchIdempotencyEntry {
    pub(super) body_sha256: String,
    pub(super) status: u16,
    pub(super) response: Value,
    pub(super) created_at: u64,
}

#[cfg(feature = "server-inbounds")]
#[derive(Debug, Clone)]
pub(super) struct BatchOpError {
    pub(super) status: u16,
    pub(super) op_index: usize,
    pub(super) server_id: String,
    pub(super) client_id: String,
    pub(super) error: String,
}

#[cfg(feature = "server-inbounds")]
#[derive(Debug, Clone)]
pub(super) struct BatchRevocationTarget {
    pub(super) inbound_tag: String,
    pub(super) user: String,
}

#[cfg(feature = "server-inbounds")]
pub(super) fn batch_idempotency_store()
-> &'static std::sync::Mutex<std::collections::HashMap<String, BatchIdempotencyEntry>> {
    static STORE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, BatchIdempotencyEntry>>,
    > = std::sync::OnceLock::new();
    STORE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

#[cfg(feature = "server-inbounds")]
pub(super) fn lookup_batch_idempotency(key: &str, now_unix: u64) -> Option<BatchIdempotencyEntry> {
    if key.is_empty() {
        return None;
    }
    let mut guard = batch_idempotency_store()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    guard.retain(|_, v| now_unix.saturating_sub(v.created_at) < 3600);
    guard.get(key).cloned()
}

#[cfg(feature = "server-inbounds")]
pub(super) fn save_batch_idempotency(
    key: &str,
    body_sha256: String,
    status: u16,
    response: Value,
    now_unix: u64,
) {
    if key.is_empty() {
        return;
    }
    let mut guard = batch_idempotency_store()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    guard.retain(|_, v| now_unix.saturating_sub(v.created_at) < 3600);
    if guard.len() >= 256
        && let Some(oldest_key) = guard
            .iter()
            .min_by_key(|(_, v)| v.created_at)
            .map(|(k, _)| k.clone())
    {
        guard.remove(&oldest_key);
    }
    guard.insert(
        key.to_string(),
        BatchIdempotencyEntry {
            body_sha256,
            status,
            response,
            created_at: now_unix,
        },
    );
}

#[cfg(feature = "server-inbounds")]
pub(super) fn apply_server_client_batch_operations(
    candidate: &mut RouterStoreData,
    ops: &[Value],
    eff_host: Option<&str>,
) -> Result<(Vec<Value>, Vec<BatchRevocationTarget>), BatchOpError> {
    let mut results = Vec::with_capacity(ops.len());
    let mut revocations = Vec::new();
    for (op_index, op_val) in ops.iter().enumerate() {
        let Some(op_obj) = op_val.as_object() else {
            return Err(BatchOpError {
                status: 400,
                op_index,
                server_id: String::new(),
                client_id: String::new(),
                error: "operation must be an object".to_string(),
            });
        };
        let op_kind = op_obj
            .get("op")
            .or_else(|| op_obj.get("action"))
            .and_then(Value::as_str)
            .unwrap_or("upsert")
            .trim()
            .to_ascii_lowercase();
        let srv_id = op_obj
            .get("server_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let Some(srv) = candidate.servers.iter_mut().find(|s| s.id == srv_id) else {
            return Err(BatchOpError {
                status: 404,
                op_index,
                server_id: srv_id,
                client_id: String::new(),
                error: "server not found".to_string(),
            });
        };
        let inbound_tag = format!("srv-{}", srv.id);
        match op_kind.as_str() {
            "upsert" | "add" | "update" => {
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
                let client_val = op_obj
                    .get("client")
                    .cloned()
                    .unwrap_or_else(|| op_val.clone());
                let raw_id = client_val
                    .get("id")
                    .or_else(|| op_obj.get("client_id"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let client_id = if raw_id.is_empty() {
                    format!("cli_{}_{}", crate::store::unix_now_secs(), op_index)
                } else {
                    raw_id
                };
                let existing = srv.clients.iter().find(|c| c.id == client_id).cloned();
                let mut next = existing
                    .clone()
                    .unwrap_or_else(|| crate::store::InboundClient {
                        id: client_id.clone(),
                        enabled: true,
                        ..Default::default()
                    });
                next.id = client_id.clone();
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
                    next.sub_id = sid
                        .trim()
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
                        .collect();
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
                                return Err(BatchOpError {
                                    status: 400,
                                    op_index,
                                    server_id: srv_id,
                                    client_id,
                                    error: "invalid wg_private_key (expected 32-byte base64 key)"
                                        .to_string(),
                                });
                            };
                            if let Some(pub_k) = maybe_pub
                                && pub_k != derived_pub
                            {
                                return Err(BatchOpError {
                                    status: 400,
                                    op_index,
                                    server_id: srv_id,
                                    client_id,
                                    error: "wg_public_key does not match wg_private_key"
                                        .to_string(),
                                });
                            }
                            next.wg_private_key = priv_k.to_string();
                            next.wg_public_key = derived_pub;
                        }
                        (None, Some(pub_k)) => {
                            if !crypto_gen::is_valid_wg_key(pub_k) {
                                return Err(BatchOpError {
                                    status: 400,
                                    op_index,
                                    server_id: srv_id,
                                    client_id,
                                    error: "invalid wg_public_key (expected 32-byte base64 key)"
                                        .to_string(),
                                });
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
                        return Err(BatchOpError {
                            status: 400,
                            op_index,
                            server_id: srv_id,
                            client_id,
                            error: "peer public key already exists on this server".to_string(),
                        });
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
                                return Err(BatchOpError {
                                    status: 400,
                                    op_index,
                                    server_id: srv_id,
                                    client_id,
                                    error: msg,
                                });
                            }
                        };
                        if let Some(v4) = extract_ipv4_host(&normalized) {
                            let server_v4 = extract_ipv4_host(&srv.awg_local_address);
                            if server_v4 == Some(v4) {
                                return Err(BatchOpError {
                                    status: 400,
                                    op_index,
                                    server_id: srv_id,
                                    client_id,
                                    error: "wg_client_ip conflicts with server tunnel IP"
                                        .to_string(),
                                });
                            }
                            if used_ips
                                .iter()
                                .filter_map(|u| extract_ipv4_host(u))
                                .any(|u| u == v4)
                            {
                                return Err(BatchOpError {
                                    status: 400,
                                    op_index,
                                    server_id: srv_id,
                                    client_id,
                                    error: "wg_client_ip is already assigned to another peer"
                                        .to_string(),
                                });
                            }
                        }
                        next.wg_client_ip = normalized;
                    } else if next.wg_client_ip.trim().is_empty() {
                        match allocate_next_wg_client_ip(&srv.awg_local_address, &used_ips) {
                            Ok(ip) => next.wg_client_ip = ip,
                            Err(msg) => {
                                return Err(BatchOpError {
                                    status: 400,
                                    op_index,
                                    server_id: srv_id,
                                    client_id,
                                    error: msg,
                                });
                            }
                        }
                    }
                }
                if let Some(prev) = existing.as_ref() {
                    let creds_changed = prev.uuid != next.uuid
                        || prev.password != next.password
                        || (prev.enabled && !next.enabled);
                    if creds_changed && !prev.name.trim().is_empty() {
                        revocations.push(BatchRevocationTarget {
                            inbound_tag: inbound_tag.clone(),
                            user: prev.name.clone(),
                        });
                    }
                }
                let host_for_srv = if srv.public_host.trim().is_empty() {
                    eff_host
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
                results.push(json!({
                    "op_index": op_index,
                    "op": "upsert",
                    "server_id": srv_id,
                    "client_id": next.id,
                    "client": next,
                    "wg_conf": wg_conf,
                }));
            }
            "delete" | "remove" => {
                let cli_id = op_obj
                    .get("client_id")
                    .or_else(|| op_obj.get("id"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if cli_id.is_empty() {
                    return Err(BatchOpError {
                        status: 400,
                        op_index,
                        server_id: srv_id,
                        client_id: cli_id,
                        error: "client_id is required for delete".to_string(),
                    });
                }
                srv.clients_managed = true;
                let removed = srv
                    .clients
                    .iter()
                    .find(|c| c.id == cli_id)
                    .map(|c| c.name.clone());
                srv.clients.retain(|c| c.id != cli_id);
                if let Some(name) = removed
                    && !name.trim().is_empty()
                {
                    revocations.push(BatchRevocationTarget {
                        inbound_tag: inbound_tag.clone(),
                        user: name,
                    });
                }
                results.push(json!({
                    "op_index": op_index,
                    "op": "delete",
                    "server_id": srv_id,
                    "client_id": cli_id,
                    "remaining": srv.clients.len(),
                }));
            }
            "toggle" => {
                let cli_id = op_obj
                    .get("client_id")
                    .or_else(|| op_obj.get("id"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                srv.clients_managed = true;
                let Some(cli) = srv.clients.iter_mut().find(|c| c.id == cli_id) else {
                    return Err(BatchOpError {
                        status: 404,
                        op_index,
                        server_id: srv_id,
                        client_id: cli_id,
                        error: "client not found".to_string(),
                    });
                };
                let next_enabled = op_obj
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(!cli.enabled);
                if cli.enabled && !next_enabled && !cli.name.trim().is_empty() {
                    revocations.push(BatchRevocationTarget {
                        inbound_tag: inbound_tag.clone(),
                        user: cli.name.clone(),
                    });
                }
                cli.enabled = next_enabled;
                results.push(json!({
                    "op_index": op_index,
                    "op": "toggle",
                    "server_id": srv_id,
                    "client_id": cli_id,
                    "enabled": next_enabled,
                }));
            }
            other => {
                return Err(BatchOpError {
                    status: 400,
                    op_index,
                    server_id: srv_id,
                    client_id: String::new(),
                    error: format!(
                        "unsupported operation '{other}' (expected upsert, delete, toggle)"
                    ),
                });
            }
        }
    }
    Ok((results, revocations))
}

#[cfg(feature = "server-inbounds")]
pub(super) async fn execute_server_clients_batch_json(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    body: &[u8],
    host_hdr: Option<&str>,
) -> (u16, Value) {
    let Ok(val) = serde_json::from_slice::<Value>(body) else {
        return (400, json!({"ok": false, "error": "invalid json"}));
    };
    let Some(ops) = val.get("operations").and_then(Value::as_array) else {
        return (
            400,
            json!({"ok": false, "error": "missing 'operations' array"}),
        );
    };
    if ops.is_empty() {
        return (
            400,
            json!({"ok": false, "error": "'operations' must not be empty"}),
        );
    }
    if ops.len() > 512 {
        return (
            400,
            json!({"ok": false, "error": "'operations' exceeds maximum size of 512"}),
        );
    }
    let dry_run = val.get("dry_run").and_then(Value::as_bool).unwrap_or(false);
    let expected_generation = val.get("expected_generation").and_then(Value::as_u64);
    let revoke_active = val
        .get("revoke_active_sessions")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let idempotency_key = val
        .get("idempotency_key")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let now_unix = crate::store::unix_now_secs().max(0) as u64;
    let body_hash =
        crypto_gen::sha256_bytes_hex(serde_json::to_vec(&val).unwrap_or_default().as_slice());

    if !idempotency_key.is_empty()
        && let Some(prev) = lookup_batch_idempotency(&idempotency_key, now_unix)
    {
        if prev.body_sha256 != body_hash {
            return (
                409,
                json!({
                    "ok": false,
                    "error": "idempotency_key_conflict",
                    "idempotency_key": idempotency_key,
                }),
            );
        }
        let mut resp = prev.response;
        if let Some(obj) = resp.as_object_mut() {
            obj.insert("replayed".to_string(), json!(true));
        }
        return (prev.status, resp);
    }

    if dry_run {
        let (cur_gen, mut candidate) = {
            let guard = state.data.read().await;
            (state.store_generation(), guard.clone())
        };
        if let Some(expected) = expected_generation
            && cur_gen != expected
        {
            return (
                409,
                json!({
                    "ok": false,
                    "error": "generation_conflict",
                    "expected_generation": expected,
                    "actual_generation": cur_gen,
                }),
            );
        }
        let eff_host = resolve_effective_sub_host(&candidate, host_hdr);
        let (results, _) =
            match apply_server_client_batch_operations(&mut candidate, ops, eff_host.as_deref()) {
                Ok(v) => v,
                Err(err) => {
                    return (
                        err.status,
                        json!({
                            "ok": false,
                            "op_index": err.op_index,
                            "server_id": err.server_id,
                            "client_id": err.client_id,
                            "error": err.error,
                        }),
                    );
                }
            };
        let reload_plan = Box::pin(core.preview_reload_plan_for_store(&candidate)).await;
        let resp = json!({
            "ok": true,
            "dry_run": true,
            "commit_status": "dry_run",
            "runtime_outcome": "dry_run",
            "runtime_error": Value::Null,
            "generation": cur_gen,
            "idempotency_key": idempotency_key,
            "replayed": false,
            "results": results,
            "reload_plan": reload_plan,
        });
        return (200, resp);
    }

    let ops_owned = ops.clone();
    let host_owned = host_hdr.map(str::to_string);
    let patch_res = transaction::commit_patched_transaction_with_expected_generation(
        state,
        "clients_batch",
        expected_generation,
        move |candidate| {
            let eff_host = resolve_effective_sub_host(candidate, host_owned.as_deref());
            match apply_server_client_batch_operations(candidate, &ops_owned, eff_host.as_deref()) {
                Ok(v) => transaction::StorePatchOutcome::Commit(Ok(v)),
                Err(e) => transaction::StorePatchOutcome::Abort(Err(e)),
            }
        },
    )
    .await;

    let (results, revocations, new_gen, plan) = match patch_res {
        Ok(transaction::StorePatchOutcome::Commit((Ok((results, revocations)), g, plan))) => {
            (results, revocations, g, plan)
        }
        Ok(transaction::StorePatchOutcome::Abort((Err(err), _, _))) => {
            return (
                err.status,
                json!({
                    "ok": false,
                    "op_index": err.op_index,
                    "server_id": err.server_id,
                    "client_id": err.client_id,
                    "error": err.error,
                }),
            );
        }
        Err(e) => {
            if let Some(conf) = e.downcast_ref::<transaction::GenerationConflictError>() {
                return (
                    409,
                    json!({
                        "ok": false,
                        "error": "generation_conflict",
                        "expected_generation": conf.expected_generation,
                        "actual_generation": conf.actual_generation,
                    }),
                );
            }
            return (400, json!({"ok": false, "error": e.to_string()}));
        }
        _ => {
            return (
                500,
                json!({"ok": false, "error": "unexpected batch outcome"}),
            );
        }
    };

    let committed = state.data.read().await.clone();
    ubus_bridge::sync_from_store_to_json_and_cache(&committed);

    let (runtime_outcome, runtime_error) = match core.apply_or_reload().await {
        Ok(()) => ("applied", Value::Null),
        Err(e) => ("apply_failed", json!(e.to_string())),
    };

    let mut revoked_sessions = Vec::new();
    if revoke_active && runtime_outcome == "applied" {
        for r in revocations {
            let payload = json!({
                "inbound": r.inbound_tag,
                "user": r.user,
            })
            .to_string();
            let kicked = core
                .clash_request("POST", "/tachyon/kick", Some(&payload))
                .await
                .is_ok();
            revoked_sessions.push(json!({
                "inbound": r.inbound_tag,
                "user": r.user,
                "kicked": kicked,
            }));
        }
    }

    let resp = json!({
        "ok": true,
        "dry_run": false,
        "commit_status": "committed",
        "runtime_outcome": runtime_outcome,
        "runtime_error": runtime_error,
        "generation": new_gen,
        "idempotency_key": idempotency_key,
        "replayed": false,
        "results": results,
        "plan": plan,
        "revoked_sessions": revoked_sessions,
    });
    if !idempotency_key.is_empty() {
        save_batch_idempotency(&idempotency_key, body_hash, 200, resp.clone(), now_unix);
    }
    (200, resp)
}

#[cfg(feature = "server-inbounds")]
pub(super) async fn handle_server_clients_batch(
    stream: &mut TcpStream,
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    body: &[u8],
    host_hdr: Option<&str>,
) -> anyhow::Result<()> {
    let (status, resp) = Box::pin(execute_server_clients_batch_json(
        state, core, body, host_hdr,
    ))
    .await;
    send_json(stream, status, &resp).await
}
