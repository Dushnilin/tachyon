//! Full-only management helpers for the companion `tachyon-stream` daemon.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::store::AppState;

const PROBE_TIMEOUT: Duration = Duration::from_millis(1200);
const ACTION_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_PROBE_RESPONSE_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, Default)]
pub struct StreamDaemonProbe {
    pub running: bool,
    pub version: String,
    pub active_torrents: usize,
    pub active_peers: usize,
    pub cached_bytes: u64,
}

fn first_existing_executable(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates.iter().find(|p| p.is_file()).cloned()
}

/// Locate an installed `tachyon-stream` binary if present on the router.
pub fn detect_stream_binary() -> Option<PathBuf> {
    let mut candidates = vec![
        PathBuf::from("/usr/bin/tachyon-stream"),
        PathBuf::from("/opt/bin/tachyon-stream"),
    ];
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let bin_name = if cfg!(windows) {
            "tachyon-stream.exe"
        } else {
            "tachyon-stream"
        };
        candidates.push(dir.join(bin_name));
    }
    first_existing_executable(&candidates)
}

/// Locate the OpenWrt or Entware init script for `tachyon-stream`.
pub fn detect_stream_init_script() -> Option<PathBuf> {
    let candidates = [
        PathBuf::from("/etc/init.d/tachyon-stream"),
        PathBuf::from("/opt/etc/init.d/S98tachyon-stream"),
    ];
    candidates.iter().find(|p| p.is_file()).cloned()
}

fn parse_http_status_and_body(raw: &[u8]) -> Option<(u16, &[u8])> {
    let text = std::str::from_utf8(raw).ok()?;
    let sep = if let Some(pos) = text.find("\r\n\r\n") {
        pos + 4
    } else {
        text.find("\n\n")? + 2
    };
    let head = &text[..sep];
    let status_line = head.lines().next()?;
    let code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())?;
    Some((code, &raw[sep..]))
}

async fn send_local_http_request(host: &str, port: u16, req: &[u8]) -> Option<(u16, Vec<u8>)> {
    if port == 0 {
        return None;
    }
    let addr = format!("{host}:{port}");
    let mut stream = tokio::time::timeout(PROBE_TIMEOUT, TcpStream::connect(&addr))
        .await
        .ok()?
        .ok()?;
    tokio::time::timeout(PROBE_TIMEOUT, stream.write_all(req))
        .await
        .ok()?
        .ok()?;
    let _ = stream.shutdown().await;

    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let read_res = tokio::time::timeout(PROBE_TIMEOUT, async {
        loop {
            let n = stream.read(&mut chunk).await?;
            if n == 0 {
                break;
            }
            let remaining = MAX_PROBE_RESPONSE_BYTES.saturating_sub(buf.len());
            if remaining == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n.min(remaining)]);
        }
        Ok::<(), std::io::Error>(())
    })
    .await;

    if read_res.is_err() {
        return None;
    }
    let (status, body) = parse_http_status_and_body(&buf)?;
    Some((status, body.to_vec()))
}

/// Probe a running `tachyon-stream` HTTP daemon on `host:port` using `/echo` and `/torrents`.
pub async fn probe_stream_daemon_at(host: &str, port: u16) -> StreamDaemonProbe {
    let echo_req =
        format!("GET /echo HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\n\r\n");
    let Some((status, echo_body)) = send_local_http_request(host, port, echo_req.as_bytes()).await
    else {
        return StreamDaemonProbe::default();
    };
    if status != 200 {
        return StreamDaemonProbe::default();
    }
    let echo_text = String::from_utf8_lossy(&echo_body).trim().to_string();
    let version = echo_text
        .strip_prefix("tachyon-stream")
        .map(|s| s.trim().to_string())
        .unwrap_or_default();

    let mut probe = StreamDaemonProbe {
        running: true,
        version,
        ..StreamDaemonProbe::default()
    };

    let list_body = r#"{"action":"list"}"#;
    let list_req = format!(
        "POST /torrents HTTP/1.1\r\nHost: {host}:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{list_body}",
        list_body.len()
    );
    if let Some((200, json_bytes)) = send_local_http_request(host, port, list_req.as_bytes()).await
        && let Ok(Value::Array(items)) = serde_json::from_slice::<Value>(&json_bytes)
    {
        probe.active_torrents = items.len();
        probe.active_peers = items
            .iter()
            .map(|item| {
                item.get("active_peers")
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as usize
            })
            .sum();
        probe.cached_bytes = items
            .iter()
            .map(|item| {
                item.get("cached_bytes")
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
            })
            .sum();
    }

    probe
}

fn build_stream_status_payload(
    port: u16,
    bin_path: Option<&Path>,
    init_path: Option<&Path>,
    probe: &StreamDaemonProbe,
) -> Value {
    let binary_installed = bin_path.is_some();
    let init_installed = init_path.is_some();
    let installed = binary_installed && init_installed;

    json!({
        "available": true,
        "installed": installed,
        "binary_installed": binary_installed,
        "init_installed": init_installed,
        "binary_path": bin_path.map(|p| p.to_string_lossy().into_owned()),
        "init_script": init_path.map(|p| p.to_string_lossy().into_owned()),
        "running": probe.running,
        "port": port,
        "version": probe.version,
        "active_torrents": probe.active_torrents,
        "active_peers": probe.active_peers,
        "cached_bytes": probe.cached_bytes,
    })
}

/// Inspect local binary installation and live HTTP status of `tachyon-stream`.
pub async fn get_stream_status(state: &AppState) -> Value {
    let port = {
        let d = state.data.read().await;
        if d.settings.stream_port == 0 {
            8090
        } else {
            d.settings.stream_port
        }
    };
    let bin_path = detect_stream_binary();
    let init_path = detect_stream_init_script();
    let probe = probe_stream_daemon_at("127.0.0.1", port).await;
    build_stream_status_payload(port, bin_path.as_deref(), init_path.as_deref(), &probe)
}

fn validate_stream_action(action: &str) -> Result<&'static str, String> {
    match action.trim().to_ascii_lowercase().as_str() {
        "start" => Ok("start"),
        "stop" => Ok("stop"),
        "restart" => Ok("restart"),
        other => Err(format!(
            "Unsupported stream action '{other}'. Expected start, stop, or restart."
        )),
    }
}

async fn run_init_script(script: &Path, verb: &'static str) -> Result<(), String> {
    let mut cmd = tokio::process::Command::new("/bin/sh");
    cmd.arg(script).arg(verb);
    let output = tokio::time::timeout(ACTION_TIMEOUT, cmd.output())
        .await
        .map_err(|_| format!("Timed out running `{verb}` for tachyon-stream"))?
        .map_err(|e| format!("Failed to execute {}: {e}", script.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let detail = if !stderr.trim().is_empty() {
            stderr.trim()
        } else {
            stdout.trim()
        };
        return Err(format!(
            "tachyon-stream `{verb}` exited with {}: {detail}",
            output.status
        ));
    }
    Ok(())
}

/// Control the companion `tachyon-stream` service via its validated OpenWrt/Entware init script.
pub async fn run_stream_service_action(state: &AppState, action: &str) -> Result<Value, String> {
    let verb = validate_stream_action(action)?;
    let Some(script) = detect_stream_init_script() else {
        return Err(
            "tachyon-stream service script is not installed (/etc/init.d/tachyon-stream or /opt/etc/init.d/S98tachyon-stream)."
                .to_string(),
        );
    };
    run_init_script(&script, verb).await?;
    if matches!(verb, "start" | "restart") {
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let mut status = get_stream_status(state).await;
    if let Some(obj) = status.as_object_mut() {
        obj.insert("ok".to_string(), Value::Bool(true));
        obj.insert("action".to_string(), Value::String(verb.to_string()));
    }
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn test_probe_stream_daemon_at_parses_echo_and_torrents() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = listener.local_addr().expect("addr").port();

        let server = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut sock, _) = listener.accept().await.expect("accept");
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.expect("read");
                let req = String::from_utf8_lossy(&buf[..n]);
                let resp = if req.starts_with("GET /echo ") {
                    let body = "tachyon-stream 0.1.0\n";
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    )
                } else {
                    let body = r#"[{"hash":"abc","active_peers":5,"cached_bytes":1048576},{"hash":"def","active_peers":2,"cached_bytes":524288}]"#;
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    )
                };
                sock.write_all(resp.as_bytes()).await.expect("write");
                let _ = sock.shutdown().await;
            }
        });

        let probe = probe_stream_daemon_at("127.0.0.1", port).await;
        server.await.expect("server");
        assert!(probe.running);
        assert_eq!(probe.version, "0.1.0");
        assert_eq!(probe.active_torrents, 2);
        assert_eq!(probe.active_peers, 7);
        assert_eq!(probe.cached_bytes, 1_572_864);
    }

    #[tokio::test]
    async fn test_probe_stream_daemon_at_handles_unreachable_port() {
        let probe = probe_stream_daemon_at("127.0.0.1", 0).await;
        assert!(!probe.running);
        assert_eq!(probe.active_torrents, 0);
    }

    #[test]
    fn test_validate_stream_action_allowlist() {
        assert_eq!(validate_stream_action("Start").unwrap(), "start");
        assert_eq!(validate_stream_action("stop").unwrap(), "stop");
        assert_eq!(validate_stream_action("restart").unwrap(), "restart");
        assert!(validate_stream_action("restart; rm -rf /").is_err());
    }

    #[test]
    fn test_stream_status_requires_binary_and_init_script() {
        let probe = StreamDaemonProbe::default();
        let only_bin = build_stream_status_payload(
            8090,
            Some(Path::new("/usr/bin/tachyon-stream")),
            None,
            &probe,
        );
        assert_eq!(only_bin["installed"], false);
        assert_eq!(only_bin["binary_installed"], true);
        assert_eq!(only_bin["init_installed"], false);

        let complete = build_stream_status_payload(
            8090,
            Some(Path::new("/usr/bin/tachyon-stream")),
            Some(Path::new("/etc/init.d/tachyon-stream")),
            &probe,
        );
        assert_eq!(complete["installed"], true);
        assert_eq!(complete["binary_installed"], true);
        assert_eq!(complete["init_installed"], true);
    }
}
