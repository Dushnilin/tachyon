use super::*;

pub(super) fn extract_bearer_token(head: &str) -> &str {
    if let Some(auth) = parse_header(head, "authorization")
        && let Some(tok) = auth.strip_prefix("Bearer ")
    {
        return tok.trim();
    }
    ""
}

pub(super) fn extract_token(head: &str) -> &str {
    let bearer = extract_bearer_token(head);
    if !bearer.is_empty() {
        return bearer;
    }
    if let Some(cookie) = parse_header(head, "cookie") {
        for part in cookie.split(';') {
            if let Some(v) = part.trim().strip_prefix("tachyon_session=") {
                return v.trim();
            }
        }
    }
    ""
}

pub(super) fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4)
}

pub(super) fn decode_chunked_body(
    raw: &[u8],
    max_bytes: usize,
) -> Result<Option<Vec<u8>>, &'static str> {
    let mut pos = 0usize;
    let mut out = Vec::new();
    loop {
        let Some(rel_crlf) = raw[pos..].windows(2).position(|w| w == b"\r\n") else {
            return Ok(None);
        };
        let line_end = pos + rel_crlf;
        let line_str =
            std::str::from_utf8(&raw[pos..line_end]).map_err(|_| "invalid chunked encoding")?;
        let size_hex = line_str.split(';').next().unwrap_or("").trim();
        if size_hex.is_empty() {
            return Err("invalid chunked encoding");
        }
        let chunk_size =
            usize::from_str_radix(size_hex, 16).map_err(|_| "invalid chunked encoding")?;
        pos = line_end + 2;
        if chunk_size == 0 {
            if raw[pos..].starts_with(b"\r\n") {
                return Ok(Some(out));
            }
            if let Some(rel_end) = raw[pos..].windows(4).position(|w| w == b"\r\n\r\n") {
                let _ = rel_end;
                return Ok(Some(out));
            }
            return Ok(None);
        }
        if out.len().saturating_add(chunk_size) > max_bytes {
            return Err("payload too large");
        }
        let data_end = pos.checked_add(chunk_size).ok_or("payload too large")?;
        let frame_end = data_end.checked_add(2).ok_or("payload too large")?;
        if raw.len() < frame_end {
            return Ok(None);
        }
        if &raw[data_end..frame_end] != b"\r\n" {
            return Err("invalid chunked encoding");
        }
        out.extend_from_slice(&raw[pos..data_end]);
        pos = frame_end;
    }
}

pub(super) async fn read_chunked_request_body(
    stream: &mut TcpStream,
    initial: &[u8],
    max_bytes: usize,
) -> Result<Vec<u8>, &'static str> {
    let max_wire_bytes = max_bytes.saturating_mul(2).saturating_add(16384);
    let mut raw = initial.to_vec();
    let mut scratch = [0u8; 8192];
    loop {
        if let Some(decoded) = decode_chunked_body(&raw, max_bytes)? {
            return Ok(decoded);
        }
        if raw.len() >= max_wire_bytes {
            return Err("payload too large");
        }
        let n = stream
            .read(&mut scratch)
            .await
            .map_err(|_| "invalid chunked encoding")?;
        if n == 0 {
            return Err("invalid chunked encoding");
        }
        raw.extend_from_slice(&scratch[..n]);
    }
}

pub(super) fn parse_request_line(head: &str) -> (&str, &str, &str) {
    let first_line = head.lines().next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let uri = parts.next().unwrap_or("/");
    let (path, query) = uri.split_once('?').unwrap_or((uri, ""));
    (method, path, query)
}

pub(super) fn parse_header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    for line in head.lines().skip(1) {
        if let Some((hdr_name, hdr_val)) = line.split_once(':')
            && hdr_name.eq_ignore_ascii_case(name)
        {
            return Some(hdr_val.trim());
        }
    }
    None
}

#[inline(never)]
pub(super) async fn send_json(
    stream: &mut TcpStream,
    status: u16,
    val: &Value,
) -> anyhow::Result<()> {
    let body = serde_json::to_vec(val)?;
    send_json_bytes(stream, status, &body).await
}

#[inline(never)]
pub(super) async fn send_json_bytes(
    stream: &mut TcpStream,
    status: u16,
    body: &[u8],
) -> anyhow::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        413 => "Payload Too Large",
        _ => "Internal Server Error",
    };
    let cors_hdr = current_response_cors_headers();
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\n{cors_hdr}Content-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body).await?;
    Ok(())
}

#[inline(never)]
pub(super) async fn send_ok(stream: &mut TcpStream) -> anyhow::Result<()> {
    send_json_bytes(stream, 200, br#"{"ok":true}"#).await
}

#[inline(never)]
pub(super) async fn send_err(stream: &mut TcpStream, status: u16, msg: &str) -> anyhow::Result<()> {
    send_json(stream, status, &json!({ "ok": false, "error": msg })).await
}

#[inline(never)]
pub(super) async fn send_only_err(
    stream: &mut TcpStream,
    status: u16,
    msg: &str,
) -> anyhow::Result<()> {
    send_json(stream, status, &json!({ "error": msg })).await
}

#[inline(never)]
pub(super) async fn send_plan_ok(
    stream: &mut TcpStream,
    plan: &transaction::ConfigPlanReport,
) -> anyhow::Result<()> {
    let plan_val = crate::store::to_json_value_via_compact(plan).unwrap_or_else(|_| json!({}));
    send_json(stream, 200, &json!({ "ok": true, "plan": plan_val })).await
}

#[cfg(feature = "parental")]
pub(super) async fn send_html_forbidden(stream: &mut TcpStream, lang: &str) -> anyhow::Result<()> {
    let en = lang.trim().eq_ignore_ascii_case("en");
    let (title, body_msg) = if en {
        (
            "Access Denied",
            "Access to the router management panel is blocked by Guest Mode policy.",
        )
    } else {
        (
            "Доступ запрещён",
            "Доступ к панели управления роутером ограничен политикой гостевого режима.",
        )
    };
    let html = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>{title}</title></head>\
         <body style=\"font-family:system-ui,sans-serif;background:#111317;color:#e5e7eb;display:flex;align-items:center;justify-content:center;min-height:100vh;margin:0;\">\
         <div style=\"max-width:420px;padding:24px;border:1px solid #2b303a;border-radius:10px;background:#181b21;\">\
         <h2 style=\"margin:0 0 8px 0;font-size:18px;\">{title}</h2>\
         <p style=\"margin:0;font-size:14px;color:#9ca3af;\">{body_msg}</p>\
         </div></body></html>"
    );
    let bytes = html.as_bytes();
    let head = format!(
        "HTTP/1.1 403 Forbidden\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        bytes.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(bytes).await?;
    Ok(())
}

pub(super) async fn send_redirect(stream: &mut TcpStream, location: &str) -> anyhow::Result<()> {
    let head = format!(
        "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nCache-Control: no-store, no-cache, must-revalidate\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).await?;
    Ok(())
}

#[cfg(feature = "server-inbounds")]
pub(super) async fn send_plain(stream: &mut TcpStream, text: &str) -> anyhow::Result<()> {
    let bytes = text.as_bytes();
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nProfile-Update-Interval: 6\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n",
        bytes.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(bytes).await?;
    Ok(())
}

#[cfg(feature = "server-inbounds")]
pub(super) fn router_sub_fail_window() -> &'static std::sync::Mutex<(u64, u32)> {
    static WIN: std::sync::OnceLock<std::sync::Mutex<(u64, u32)>> = std::sync::OnceLock::new();
    WIN.get_or_init(|| std::sync::Mutex::new((0, 0)))
}

#[cfg(feature = "server-inbounds")]
pub(super) fn is_router_sub_rate_limited() -> bool {
    let now = crate::store::unix_now_secs().max(0) as u64;
    let Ok(mut guard) = router_sub_fail_window().lock() else {
        return false;
    };
    if now.saturating_sub(guard.0) >= 60 {
        *guard = (now, 0);
        return false;
    }
    guard.1 >= 20
}

#[cfg(feature = "server-inbounds")]
pub(super) fn record_router_sub_auth_failure() {
    let now = crate::store::unix_now_secs().max(0) as u64;
    if let Ok(mut guard) = router_sub_fail_window().lock() {
        if now.saturating_sub(guard.0) >= 60 {
            *guard = (now, 1);
        } else {
            guard.1 = guard.1.saturating_add(1);
        }
    }
}

tokio::task_local! {
    pub(super) static RESPONSE_CORS_ORIGIN: Option<String>;
}

pub(super) fn current_response_cors_headers() -> String {
    let origin = RESPONSE_CORS_ORIGIN
        .try_with(|opt| opt.clone())
        .ok()
        .flatten();
    let Some(origin) = origin else {
        return String::new();
    };
    let safe_origin: String = origin
        .chars()
        .filter(|c| *c != '\r' && *c != '\n')
        .collect();
    if safe_origin.is_empty() {
        String::new()
    } else {
        format!(
            "Access-Control-Allow-Origin: {safe_origin}\r\nAccess-Control-Allow-Private-Network: true\r\nVary: Origin\r\n"
        )
    }
}

pub(super) async fn send_empty_cors(
    stream: &mut TcpStream,
    cors_origin: Option<&str>,
) -> anyhow::Result<()> {
    let safe_origin: String = cors_origin
        .unwrap_or("")
        .chars()
        .filter(|c| *c != '\r' && *c != '\n')
        .collect();
    let cors_hdr = if safe_origin.is_empty() {
        String::new()
    } else {
        format!(
            "Access-Control-Allow-Origin: {safe_origin}\r\nAccess-Control-Allow-Private-Network: true\r\nVary: Origin\r\n"
        )
    };
    let head = format!(
        "HTTP/1.1 204 No Content\r\n{cors_hdr}Access-Control-Allow-Methods: GET, POST, PUT, DELETE, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type, Authorization\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).await?;
    Ok(())
}

pub(super) fn format_response_head(
    status: u16,
    reason: &str,
    content_type: &str,
    body_len: usize,
) -> String {
    let cors_hdr = current_response_cors_headers();
    if matches!(status, 204 | 304) {
        return format!(
            "HTTP/1.1 {status} {reason}\r\n{cors_hdr}Cache-Control: no-store, no-cache, must-revalidate\r\nConnection: close\r\n\r\n"
        );
    }
    format!(
        "HTTP/1.1 {status} {reason}\r\n{cors_hdr}Content-Type: {content_type}\r\nContent-Length: {body_len}\r\nCache-Control: no-store, no-cache, must-revalidate\r\nConnection: close\r\n\r\n"
    )
}

pub(super) async fn send_yaml_attachment(
    stream: &mut TcpStream,
    yaml: &str,
    filename: &str,
) -> anyhow::Result<()> {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/yaml; charset=utf-8\r\nContent-Disposition: attachment; filename=\"{filename}\"\r\nContent-Length: {}\r\nCache-Control: no-store, no-cache, must-revalidate\r\nConnection: close\r\n\r\n",
        yaml.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(yaml.as_bytes()).await?;
    Ok(())
}

pub(super) async fn send_bytes(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    bytes: &[u8],
) -> anyhow::Result<()> {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        304 => "Not Modified",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        503 => "Service Unavailable",
        _ => "Internal Server Error",
    };
    let head = format_response_head(status, reason, content_type, bytes.len());
    stream.write_all(head.as_bytes()).await?;
    if !matches!(status, 204 | 304) && !bytes.is_empty() {
        stream.write_all(bytes).await?;
    }
    Ok(())
}

pub(super) async fn send_not_modified(
    stream: &mut TcpStream,
    etag: &str,
    cache_control: &str,
) -> anyhow::Result<()> {
    let head = format!(
        "HTTP/1.1 304 Not Modified\r\nETag: {etag}\r\nVary: Accept-Encoding\r\nCache-Control: {cache_control}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).await?;
    Ok(())
}

pub(super) async fn send_cached_bytes_opt(
    stream: &mut TcpStream,
    content_type: &str,
    bytes: &[u8],
    etag: &str,
    cache_control: &str,
    head_only: bool,
) -> anyhow::Result<()> {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nETag: {etag}\r\nCache-Control: {cache_control}\r\nConnection: close\r\n\r\n",
        bytes.len()
    );
    stream.write_all(head.as_bytes()).await?;
    if !head_only && !bytes.is_empty() {
        stream.write_all(bytes).await?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn stream_static_file_encoded_opt(
    stream: &mut TcpStream,
    path: &std::path::Path,
    content_type: &str,
    size: u64,
    etag: &str,
    cache_control: &str,
    is_gzip: bool,
    head_only: bool,
) -> anyhow::Result<()> {
    let enc_hdr = if is_gzip {
        "Content-Encoding: gzip\r\nVary: Accept-Encoding\r\n"
    } else {
        "Vary: Accept-Encoding\r\n"
    };
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\n{enc_hdr}Content-Length: {size}\r\nETag: {etag}\r\nCache-Control: {cache_control}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).await?;
    if head_only {
        return Ok(());
    }
    let mut file = tokio::fs::File::open(path).await?;
    let mut chunk = [0u8; 8192];
    loop {
        let n = file.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        stream.write_all(&chunk[..n]).await?;
    }
    Ok(())
}

const MAX_GZIP_DECOMPRESS_BYTES: usize = 8 * 1024 * 1024;
const MAX_CONCURRENT_GZIP_DECOMPRESS: usize = 4;

enum GzipDecompressError {
    Busy,
    Failed,
}

fn gzip_decompress_semaphore() -> &'static tokio::sync::Semaphore {
    static SEM: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
    SEM.get_or_init(|| tokio::sync::Semaphore::new(MAX_CONCURRENT_GZIP_DECOMPRESS))
}

async fn read_gzip_decompressed_capped(
    path: &std::path::Path,
) -> Result<Vec<u8>, GzipDecompressError> {
    let _permit = gzip_decompress_semaphore()
        .try_acquire()
        .map_err(|_| GzipDecompressError::Busy)?;
    let mut cmd = tokio::process::Command::new("gzip");
    cmd.arg("-dc")
        .arg("--")
        .arg(path)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|_| GzipDecompressError::Failed)?;
    let stdout = child.stdout.take().ok_or(GzipDecompressError::Failed)?;
    let read_fut = async {
        let mut limited = stdout.take((MAX_GZIP_DECOMPRESS_BYTES + 1) as u64);
        let mut buf = Vec::new();
        if limited.read_to_end(&mut buf).await.is_err() || buf.len() > MAX_GZIP_DECOMPRESS_BYTES {
            let _ = child.kill().await;
            return None;
        }
        let status = child.wait().await.ok()?;
        if !status.success() {
            return None;
        }
        Some(buf)
    };
    tokio::time::timeout(std::time::Duration::from_secs(10), read_fut)
        .await
        .ok()
        .flatten()
        .ok_or(GzipDecompressError::Failed)
}

pub(super) async fn stream_decompressed_gzip_asset(
    stream: &mut TcpStream,
    path: &std::path::Path,
    content_type: &str,
    etag: &str,
    cache_control: &str,
    head_only: bool,
) -> anyhow::Result<()> {
    let body = match read_gzip_decompressed_capped(path).await {
        Ok(b) => b,
        Err(GzipDecompressError::Busy) => {
            let err_body = br#"{"error":"decompression busy, retry shortly"}"#;
            let head = format!(
                "HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json; charset=utf-8\r\nVary: Accept-Encoding\r\nRetry-After: 1\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                err_body.len()
            );
            stream.write_all(head.as_bytes()).await?;
            if !head_only {
                stream.write_all(err_body).await?;
            }
            return Ok(());
        }
        Err(GzipDecompressError::Failed) => {
            let err_body = br#"{"error":"gzip encoding required for this asset"}"#;
            let head = format!(
                "HTTP/1.1 406 Not Acceptable\r\nContent-Type: application/json; charset=utf-8\r\nVary: Accept-Encoding\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                err_body.len()
            );
            stream.write_all(head.as_bytes()).await?;
            if !head_only {
                stream.write_all(err_body).await?;
            }
            return Ok(());
        }
    };
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nVary: Accept-Encoding\r\nContent-Length: {}\r\nETag: {etag}\r\nCache-Control: {cache_control}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    if !head_only && !body.is_empty() {
        stream.write_all(&body).await?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn stream_static_file_encoded(
    stream: &mut TcpStream,
    path: &std::path::Path,
    content_type: &str,
    size: u64,
    etag: &str,
    cache_control: &str,
    is_gzip: bool,
) -> anyhow::Result<()> {
    stream_static_file_encoded_opt(
        stream,
        path,
        content_type,
        size,
        etag,
        cache_control,
        is_gzip,
        false,
    )
    .await
}

pub(super) async fn stream_static_file(
    stream: &mut TcpStream,
    path: &std::path::Path,
    content_type: &str,
    size: u64,
    etag: &str,
    cache_control: &str,
) -> anyhow::Result<()> {
    stream_static_file_encoded(stream, path, content_type, size, etag, cache_control, false).await
}

pub(super) async fn proxy_clash_websocket(
    mut client: TcpStream,
    core: &Arc<CoreManager>,
    client_head: &str,
    upstream_path: &str,
    raw_query: &str,
    client_trailing: &[u8],
) -> anyhow::Result<()> {
    let ws_key = parse_header(client_head, "sec-websocket-key").unwrap_or("");
    let ws_ver = parse_header(client_head, "sec-websocket-version").unwrap_or("13");
    if ws_key.is_empty() {
        return send_json(
            &mut client,
            400,
            &json!({"ok": false, "error": "missing Sec-WebSocket-Key"}),
        )
        .await;
    }
    let (clash_addr, clash_secret) = core.resolve_clash_endpoint().await;
    let Ok(Ok(mut upstream)) =
        tokio::time::timeout(Duration::from_secs(2), TcpStream::connect(&clash_addr)).await
    else {
        return send_json(
            &mut client,
            503,
            &json!({"ok": false, "error": "tachyon-core websocket endpoint unavailable"}),
        )
        .await;
    };
    let _ = upstream.set_nodelay(true);
    let _ = client.set_nodelay(true);

    let mut q_parts: Vec<String> = raw_query
        .split('&')
        .filter(|kv| {
            let k = kv.split_once('=').map(|(k, _)| k).unwrap_or(kv);
            !k.is_empty() && k != "token"
        })
        .map(String::from)
        .collect();
    if !clash_secret.is_empty() {
        q_parts.push(format!(
            "token={}",
            crate::store::url_encode_component(&clash_secret)
        ));
    }
    let up_uri = if q_parts.is_empty() {
        upstream_path.to_string()
    } else {
        format!("{upstream_path}?{}", q_parts.join("&"))
    };
    let auth_hdr = if clash_secret.is_empty() {
        String::new()
    } else {
        format!("Authorization: Bearer {clash_secret}\r\n")
    };
    let upgrade_req = format!(
        "GET {up_uri} HTTP/1.1\r\nHost: {clash_addr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {ws_key}\r\nSec-WebSocket-Version: {ws_ver}\r\n{auth_hdr}\r\n"
    );
    upstream.write_all(upgrade_req.as_bytes()).await?;

    let mut up_buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    let up_hdr_end = loop {
        let n = tokio::time::timeout(Duration::from_secs(3), upstream.read(&mut chunk))
            .await
            .map_err(|_| anyhow::anyhow!("upstream websocket handshake timed out"))??;
        if n == 0 {
            return send_json(
                &mut client,
                503,
                &json!({"ok": false, "error": "upstream closed websocket handshake"}),
            )
            .await;
        }
        up_buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = find_header_end(&up_buf) {
            break pos;
        }
        if up_buf.len() > 8192 {
            return send_json(
                &mut client,
                503,
                &json!({"ok": false, "error": "upstream websocket headers too large"}),
            )
            .await;
        }
    };
    let up_head = String::from_utf8_lossy(&up_buf[..up_hdr_end]);
    let status_ok = up_head
        .lines()
        .next()
        .is_some_and(|line| line.contains(" 101 "));
    if !status_ok {
        return send_json(
            &mut client,
            503,
            &json!({"ok": false, "error": "upstream refused websocket upgrade"}),
        )
        .await;
    }

    client.write_all(&up_buf).await?;
    if !client_trailing.is_empty() {
        upstream.write_all(client_trailing).await?;
    }
    let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
    Ok(())
}
