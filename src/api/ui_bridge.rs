use std::path::{Component, Path, PathBuf};

use super::http::send_json;
use super::*;

const MAX_UI_FS_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum UiFsAccess {
    Read,
    Write,
    Remove,
}

fn is_safe_relative_tail(tail: &str) -> bool {
    if tail.contains('\0') || tail.contains('\\') {
        return false;
    }
    let p = Path::new(tail);
    for comp in p.components() {
        if matches!(
            comp,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        ) {
            return false;
        }
    }
    true
}

fn runtime_dir_for_state(state: &AppState) -> PathBuf {
    if let Ok(env_dir) = std::env::var("TACHYON_DATA_DIR") {
        let trimmed = env_dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed).join("run");
        }
    }
    state
        .path
        .parent()
        .map(|p| p.join("run"))
        .unwrap_or_else(crate::store::runtime_state_dir)
}

fn data_dir_for_state(state: &AppState) -> PathBuf {
    if let Ok(env_dir) = std::env::var("TACHYON_DATA_DIR") {
        let trimmed = env_dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    state
        .path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| crate::platform::paths().data_dir.clone())
}

/// Resolve an allowlisted logical UI path to candidate host paths (primary Linux path + portable
/// data/runtime fallback so standalone Windows/Entware deployments resolve cleanly).
pub(super) fn resolve_allowed_ui_paths(
    raw: &str,
    access: UiFsAccess,
    state: &AppState,
) -> Option<Vec<PathBuf>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') || trimmed.contains('\\') {
        return None;
    }
    if trimmed.split('/').any(|seg| seg == "..") {
        return None;
    }

    let runtime_dir = runtime_dir_for_state(state);
    let data_dir = data_dir_for_state(state);
    let tmp_dir = std::env::temp_dir();

    if let Some(tail) = trimmed
        .strip_prefix("/var/run/tachyon/")
        .or_else(|| trimmed.strip_prefix("/tmp/run/tachyon/"))
        .or_else(|| trimmed.strip_prefix("/opt/var/run/tachyon/"))
    {
        if !is_safe_relative_tail(tail) {
            return None;
        }
        let allowed = match access {
            UiFsAccess::Read => true,
            UiFsAccess::Write => tail.starts_with("ui-state/"),
            UiFsAccess::Remove => {
                tail.starts_with("section-cache/") || tail.starts_with("ui-state/")
            }
        };
        if !allowed {
            return None;
        }
        let mut out = vec![PathBuf::from(trimmed), runtime_dir.join(tail)];
        let sys_rt = crate::store::runtime_state_dir().join(tail);
        if !out.contains(&sys_rt) {
            out.push(sys_rt);
        }
        return Some(out);
    }

    if trimmed == "/var/run/tachyon" || trimmed == "/tmp/run/tachyon" {
        if access != UiFsAccess::Read {
            return None;
        }
        return Some(vec![PathBuf::from(trimmed), runtime_dir]);
    }

    if let Some(tail) = trimmed
        .strip_prefix("/etc/tachyon/subscription-cache/")
        .or_else(|| trimmed.strip_prefix("/opt/etc/tachyon/subscription-cache/"))
    {
        if !is_safe_relative_tail(tail) || access == UiFsAccess::Write {
            return None;
        }
        return Some(vec![
            PathBuf::from(trimmed),
            data_dir.join("subscription-cache").join(tail),
        ]);
    }

    if trimmed == "/etc/tachyon/subscription-cache"
        || trimmed == "/opt/etc/tachyon/subscription-cache"
    {
        if access != UiFsAccess::Read {
            return None;
        }
        return Some(vec![
            PathBuf::from(trimmed),
            data_dir.join("subscription-cache"),
        ]);
    }

    if let Some(tail) = trimmed
        .strip_prefix("/etc/tachyon/rulesets/")
        .or_else(|| trimmed.strip_prefix("/opt/etc/tachyon/rulesets/"))
        .or_else(|| trimmed.strip_prefix("/tmp/tachyon-core/rulesets/"))
    {
        if !is_safe_relative_tail(tail) || access != UiFsAccess::Read {
            return None;
        }
        return Some(vec![
            PathBuf::from(trimmed),
            data_dir.join("rulesets").join(tail),
        ]);
    }

    if let Some(tail) = trimmed.strip_prefix("/tmp/tachyon-") {
        if tail.is_empty() || !is_safe_relative_tail(tail) {
            return None;
        }
        return Some(vec![
            PathBuf::from(trimmed),
            tmp_dir.join(format!("tachyon-{tail}")),
        ]);
    }

    if let Some(tail) = trimmed
        .strip_prefix("/tmp/tachyon-core/")
        .or_else(|| trimmed.strip_prefix("/var/log/tachyon"))
    {
        if access != UiFsAccess::Read
            || (!tail.is_empty() && !is_safe_relative_tail(tail.trim_start_matches('/')))
        {
            return None;
        }
        return Some(vec![PathBuf::from(trimmed)]);
    }

    None
}

fn pick_existing_path(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates.iter().find(|p| p.exists()).cloned()
}

fn pick_writable_path(candidates: &[PathBuf]) -> Option<PathBuf> {
    #[cfg(unix)]
    {
        candidates.first().cloned()
    }
    #[cfg(not(unix))]
    {
        candidates.last().cloned()
    }
}

fn metadata_json(name: &str, meta: &std::fs::Metadata) -> Value {
    let ftype = if meta.is_dir() {
        "directory"
    } else if meta.is_file() {
        "file"
    } else {
        "other"
    };
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    json!({
        "name": name,
        "type": ftype,
        "size": meta.len(),
        "mtime": mtime,
    })
}

fn read_allowed_file_string(
    raw_path: &str,
    state: &AppState,
) -> Result<String, (u16, &'static str)> {
    if raw_path.trim() == "/proc/sys/kernel/hostname" {
        #[cfg(target_os = "linux")]
        if let Ok(text) = std::fs::read_to_string("/proc/sys/kernel/hostname") {
            return Ok(text);
        }
        let info = sys_info::collect_host_info();
        return Ok(format!("{}\n", info.hostname));
    }
    let candidates = resolve_allowed_ui_paths(raw_path, UiFsAccess::Read, state)
        .ok_or((403, "path not allowed"))?;
    let Some(path) = pick_existing_path(&candidates) else {
        return Err((404, "NotFound"));
    };
    let meta = std::fs::metadata(&path).map_err(|_| (404, "NotFound"))?;
    if !meta.is_file() {
        return Err((400, "not a file"));
    }
    if meta.len() as usize > MAX_UI_FS_BYTES {
        return Err((413, "file too large"));
    }
    let bytes = std::fs::read(&path).map_err(|_| (500, "read failed"))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[inline(never)]
pub(super) async fn handle_ui_sections_get(
    stream: &mut TcpStream,
    state: &Arc<AppState>,
) -> anyhow::Result<()> {
    let store_snap = Box::new(state.data.read().await.clone());
    let sections = tokio::task::spawn_blocking(move || {
        let existing = Value::Object(ubus_bridge::get_json_sections_snapshot());
        crate::store::sync_store_to_json_sections(&store_snap, Some(&existing))
    })
    .await
    .unwrap_or_else(|_| json!({}));
    send_json(
        stream,
        200,
        &json!({
            "ok": true,
            "sections": sections,
        }),
    )
    .await
}

#[inline(never)]
pub(super) async fn handle_ui_sections_apply(
    stream: &mut TcpStream,
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    body: &[u8],
) -> anyhow::Result<()> {
    let val = if body.is_empty() {
        json!({})
    } else {
        match serde_json::from_slice::<Value>(body) {
            Ok(v) => v,
            Err(_) => {
                return send_json(
                    stream,
                    400,
                    &json!({ "ok": false, "success": false, "error": "invalid JSON body" }),
                )
                .await;
            }
        }
    };

    let trigger_reload = val.get("apply").and_then(Value::as_bool).unwrap_or(true);
    if let Some(sections_obj) = val.get("sections").and_then(Value::as_object) {
        ubus_bridge::set_json_sections_snapshot(sections_obj.clone());
    }

    match Box::pin(ubus_bridge::sync_uci_to_rust_store_with_reload(
        state,
        core,
        trigger_reload,
    ))
    .await
    {
        Ok(()) => {
            let store_snap = Box::new(state.data.read().await.clone());
            let snapshot = tokio::task::spawn_blocking(move || {
                ubus_bridge::sync_from_store_to_json_and_cache(&store_snap);
                Value::Object(ubus_bridge::get_json_sections_snapshot())
            })
            .await
            .unwrap_or_else(|_| json!({}));
            send_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "success": true,
                    "sections": snapshot,
                }),
            )
            .await
        }
        Err(err) => {
            send_json(
                stream,
                400,
                &json!({
                    "ok": false,
                    "success": false,
                    "error": err,
                }),
            )
            .await
        }
    }
}

fn is_valid_hostname_arg(host: &str) -> bool {
    let h = host.trim();
    !h.is_empty()
        && h.len() <= 253
        && h.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

#[inline(never)]
pub(super) async fn handle_ui_exec(
    stream: &mut TcpStream,
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    body: &[u8],
) -> anyhow::Result<()> {
    let val: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(_) => {
            return send_json(
                stream,
                400,
                &json!({ "ok": false, "code": 1, "stdout": "", "stderr": "invalid JSON body" }),
            )
            .await;
        }
    };

    let command = val
        .get("command")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let args: Vec<String> = val
        .get("args")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| match v {
                    Value::String(s) => Some(s.clone()),
                    Value::Number(n) => Some(n.to_string()),
                    Value::Bool(b) => Some(if *b { "1".to_string() } else { "0".to_string() }),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();

    match command {
        "/usr/bin/tachyon" | "/usr/bin/tachyon-read" | "/opt/bin/tachyon" | "tachyon" => {
            let (code, stdout, stderr) =
                Box::pin(ubus_bridge::execute_tachyon_cli(&args, state, core)).await;
            send_json(
                stream,
                200,
                &json!({
                    "ok": code == 0,
                    "code": code,
                    "stdout": stdout,
                    "stderr": stderr,
                }),
            )
            .await
        }
        "/bin/cat" | "cat" => {
            let Some(raw_path) = args.first() else {
                return send_json(
                    stream,
                    200,
                    &json!({ "ok": false, "code": 1, "stdout": "", "stderr": "missing path" }),
                )
                .await;
            };
            match read_allowed_file_string(raw_path, state) {
                Ok(content) => {
                    send_json(
                        stream,
                        200,
                        &json!({ "ok": true, "code": 0, "stdout": content, "stderr": "" }),
                    )
                    .await
                }
                Err((_, msg)) => {
                    send_json(
                        stream,
                        200,
                        &json!({ "ok": false, "code": 1, "stdout": "", "stderr": msg }),
                    )
                    .await
                }
            }
        }
        "/bin/rm" | "rm" => {
            for arg in &args {
                if arg == "-f" || arg == "--" {
                    continue;
                }
                if let Some(candidates) = resolve_allowed_ui_paths(arg, UiFsAccess::Remove, state) {
                    for p in candidates {
                        if p.is_file() {
                            let _ = std::fs::remove_file(&p);
                        }
                    }
                }
            }
            send_json(
                stream,
                200,
                &json!({ "ok": true, "code": 0, "stdout": "", "stderr": "" }),
            )
            .await
        }
        "/sbin/logread" | "logread" => {
            let stdout = ubus_bridge::read_syslog_tachyon_lines().await;
            send_json(
                stream,
                200,
                &json!({ "ok": true, "code": 0, "stdout": stdout, "stderr": "" }),
            )
            .await
        }
        "/usr/bin/nslookup" | "nslookup" => {
            let Some(host) = args.first().map(|s| s.trim()) else {
                return send_json(
                    stream,
                    200,
                    &json!({ "ok": false, "code": 1, "stdout": "", "stderr": "missing domain" }),
                )
                .await;
            };
            if !is_valid_hostname_arg(host) {
                return send_json(
                    stream,
                    200,
                    &json!({ "ok": false, "code": 1, "stdout": "", "stderr": "invalid domain" }),
                )
                .await;
            }
            let target = format!("{host}:80");
            match tokio::time::timeout(Duration::from_secs(3), tokio::net::lookup_host(target))
                .await
            {
                Ok(Ok(addrs)) => {
                    let mut seen = std::collections::BTreeSet::new();
                    let mut out = format!("Name: {host}\n");
                    for addr in addrs {
                        let ip = addr.ip().to_string();
                        if seen.insert(ip.clone()) {
                            out.push_str(&format!("Address: {ip}\n"));
                        }
                    }
                    send_json(
                        stream,
                        200,
                        &json!({ "ok": true, "code": 0, "stdout": out, "stderr": "" }),
                    )
                    .await
                }
                _ => {
                    send_json(
                        stream,
                        200,
                        &json!({ "ok": false, "code": 1, "stdout": "", "stderr": "lookup failed" }),
                    )
                    .await
                }
            }
        }
        "/usr/bin/tachyon-core" | "/usr/sbin/tachyon-core" | "/opt/bin/tachyon-core" => {
            let allowed_subcmd = matches!(
                args.first().map(String::as_str),
                Some("rule-set" | "version")
            );
            if !allowed_subcmd {
                return send_json(
                    stream,
                    403,
                    &json!({ "ok": false, "code": 126, "stdout": "", "stderr": "subcommand not allowed" }),
                )
                .await;
            }
            let bin = Path::new(command);
            if !bin.is_file() {
                return send_json(
                    stream,
                    200,
                    &json!({ "ok": false, "code": 127, "stdout": "", "stderr": "tachyon-core not installed" }),
                )
                .await;
            }
            let mut cmd = tokio::process::Command::new(bin);
            cmd.args(&args);
            match tokio::time::timeout(Duration::from_secs(8), cmd.output()).await {
                Ok(Ok(out)) => {
                    let code = out.status.code().unwrap_or(1);
                    send_json(
                        stream,
                        200,
                        &json!({
                            "ok": code == 0,
                            "code": code,
                            "stdout": String::from_utf8_lossy(&out.stdout),
                            "stderr": String::from_utf8_lossy(&out.stderr),
                        }),
                    )
                    .await
                }
                _ => {
                    send_json(
                        stream,
                        200,
                        &json!({ "ok": false, "code": 124, "stdout": "", "stderr": "timeout" }),
                    )
                    .await
                }
            }
        }
        _ => {
            send_json(
                stream,
                403,
                &json!({ "ok": false, "code": 126, "stdout": "", "stderr": "command not allowed" }),
            )
            .await
        }
    }
}

#[inline(never)]
pub(super) async fn handle_ui_fs(
    stream: &mut TcpStream,
    state: &Arc<AppState>,
    body: &[u8],
) -> anyhow::Result<()> {
    let val: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(_) => {
            return send_json(
                stream,
                400,
                &json!({ "ok": false, "error": "invalid JSON" }),
            )
            .await;
        }
    };
    let op = val.get("op").and_then(Value::as_str).unwrap_or("").trim();
    let raw_path = val.get("path").and_then(Value::as_str).unwrap_or("").trim();

    match op {
        "read" => match read_allowed_file_string(raw_path, state) {
            Ok(content) => send_json(stream, 200, &json!({ "ok": true, "content": content })).await,
            Err((status, msg)) => {
                send_json(stream, status, &json!({ "ok": false, "error": msg })).await
            }
        },
        "stat" => {
            let Some(candidates) = resolve_allowed_ui_paths(raw_path, UiFsAccess::Read, state)
            else {
                return send_json(
                    stream,
                    403,
                    &json!({ "ok": false, "error": "path not allowed" }),
                )
                .await;
            };
            let Some(path) = pick_existing_path(&candidates) else {
                return send_json(stream, 404, &json!({ "ok": false, "error": "NotFound" })).await;
            };
            match std::fs::metadata(&path) {
                Ok(meta) => {
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(raw_path);
                    send_json(
                        stream,
                        200,
                        &json!({ "ok": true, "stat": metadata_json(name, &meta) }),
                    )
                    .await
                }
                Err(_) => {
                    send_json(stream, 404, &json!({ "ok": false, "error": "NotFound" })).await
                }
            }
        }
        "list" => {
            let Some(candidates) = resolve_allowed_ui_paths(raw_path, UiFsAccess::Read, state)
            else {
                return send_json(
                    stream,
                    403,
                    &json!({ "ok": false, "error": "path not allowed" }),
                )
                .await;
            };
            let Some(dir) = pick_existing_path(&candidates) else {
                return send_json(stream, 200, &json!({ "ok": true, "entries": [] })).await;
            };
            let mut entries = Vec::new();
            if let Ok(rd) = std::fs::read_dir(&dir) {
                for item in rd.flatten() {
                    if let Ok(meta) = item.metadata() {
                        let name = item.file_name().to_string_lossy().into_owned();
                        entries.push(metadata_json(&name, &meta));
                    }
                }
            }
            send_json(stream, 200, &json!({ "ok": true, "entries": entries })).await
        }
        "write" => {
            let Some(candidates) = resolve_allowed_ui_paths(raw_path, UiFsAccess::Write, state)
            else {
                return send_json(
                    stream,
                    403,
                    &json!({ "ok": false, "error": "path not allowed" }),
                )
                .await;
            };
            let content = val.get("content").and_then(Value::as_str).unwrap_or("");
            if content.len() > MAX_UI_FS_BYTES {
                return send_json(
                    stream,
                    413,
                    &json!({ "ok": false, "error": "content too large" }),
                )
                .await;
            }
            let Some(target) = pick_writable_path(&candidates) else {
                return send_json(stream, 500, &json!({ "ok": false, "error": "no target" })).await;
            };
            if let Some(parent) = target.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            match std::fs::write(&target, content.as_bytes()) {
                Ok(()) => send_json(stream, 200, &json!({ "ok": true })).await,
                Err(_) => {
                    send_json(
                        stream,
                        500,
                        &json!({ "ok": false, "error": "write failed" }),
                    )
                    .await
                }
            }
        }
        "remove" => {
            let Some(candidates) = resolve_allowed_ui_paths(raw_path, UiFsAccess::Remove, state)
            else {
                return send_json(
                    stream,
                    403,
                    &json!({ "ok": false, "error": "path not allowed" }),
                )
                .await;
            };
            for p in candidates {
                if p.is_file() {
                    let _ = std::fs::remove_file(&p);
                }
            }
            send_json(stream, 200, &json!({ "ok": true })).await
        }
        _ => {
            send_json(
                stream,
                400,
                &json!({ "ok": false, "error": "unsupported fs op" }),
            )
            .await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_state() -> Arc<AppState> {
        let dir =
            std::env::temp_dir().join(format!("tachyon-ui-bridge-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        AppState::load_or_create(dir.join("tachyon.json")).unwrap()
    }

    #[test]
    fn allowlist_blocks_traversal_and_sensitive_paths() {
        let state = test_state();
        assert!(resolve_allowed_ui_paths("/etc/shadow", UiFsAccess::Read, &state).is_none());
        assert!(
            resolve_allowed_ui_paths(
                "/var/run/tachyon/../../etc/passwd",
                UiFsAccess::Read,
                &state
            )
            .is_none()
        );
        assert!(
            resolve_allowed_ui_paths(
                "/etc/tachyon/subscription-cache/a.json",
                UiFsAccess::Write,
                &state
            )
            .is_none()
        );
        assert!(
            resolve_allowed_ui_paths(
                "/var/run/tachyon/section-cache/s1.json",
                UiFsAccess::Read,
                &state
            )
            .is_some()
        );
        assert!(
            resolve_allowed_ui_paths(
                "/var/run/tachyon/section-cache/s1.json",
                UiFsAccess::Remove,
                &state
            )
            .is_some()
        );
        assert!(
            resolve_allowed_ui_paths("/tmp/tachyon-import-123.json", UiFsAccess::Write, &state)
                .is_some()
        );
    }

    #[test]
    fn hostname_validation_rejects_shell_chars() {
        assert!(is_valid_hostname_arg("example.com"));
        assert!(is_valid_hostname_arg("sub-1.example.org"));
        assert!(!is_valid_hostname_arg(""));
        assert!(!is_valid_hostname_arg("example.com; id"));
        assert!(!is_valid_hostname_arg("$(whoami)"));
    }
}
