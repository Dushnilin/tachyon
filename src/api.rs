//! Lightweight pure-Rust HTTP/1.1 API server for `tachyon` (Router Control Panel & REST/MCP).
//!
//! Built directly on `tokio::net::TcpListener` with zero web framework dependencies and
//! bounded concurrency semaphore (`256`).

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[cfg(feature = "ai-doctor")]
use crate::ai_doctor;
use crate::config_gen;
#[cfg(feature = "config-history")]
use crate::config_history;
use crate::core_mgr::CoreManager;
use crate::crypto_gen;
use crate::device_enroll;
use crate::diagnostics;
#[cfg(feature = "mcp")]
use crate::mcp;
use crate::net_stack;
use crate::snapshots;
#[cfg(feature = "server-inbounds")]
use crate::store::InboundServer;
#[cfg(feature = "tg-bot")]
use crate::store::TgBotConfig;
use crate::store::{
    AppState, BalancerConfig, MAX_SESSIONS, OutboundGroup, OutboundSource, RouterStoreData,
    RoutingSection, TrafficCondition, unix_now_secs,
};
#[cfg(feature = "parental")]
use crate::store::{GuestModeConfig, ParentalProfile, ScheduleRule};
use crate::sys_info;
#[cfg(feature = "tg-bot")]
use crate::tg_bot;
use crate::transaction;
use crate::ubus_bridge;
use crate::ui_static;
use crate::watchdog;

#[allow(dead_code)]
async fn send_requires_full(stream: &mut TcpStream) -> anyhow::Result<()> {
    send_json(
        stream,
        501,
        &json!({
            "ok": false,
            "success": false,
            "error": "Feature requires tachyon full edition",
            "requires_full": true,
            "edition": crate::store::TACHYON_EDITION,
        }),
    )
    .await
}

const MAX_REQ_BYTES: usize = 2 * 1024 * 1024;
const SESSION_TTL_SECS: i64 = 86400;

fn should_use_dual_stack_v6_bind(listen_addr: &str, bindv6only_content: Option<&str>) -> bool {
    listen_addr.trim() == "0.0.0.0" && bindv6only_content.map(str::trim) == Some("0")
}

/// Extract LuCI SPA subview path for GET requests targeting the router control panel.
/// Returns `Some(None)` for the root SPA view, `Some(Some(sub))` for a subview
/// (`/tachyon/settings`, `/admin/services/tachyon/section`, etc.), and `None` for other routes.
fn extract_luci_shell_subview(path: &str) -> Option<Option<&str>> {
    if matches!(
        path,
        "/" | "/index.html" | "/cgi-bin/luci" | "/cgi-bin/luci/"
    ) {
        return Some(None);
    }
    for prefix in [
        "/cgi-bin/luci/admin/services/tachyon",
        "/admin/services/tachyon",
        "/tachyon",
    ] {
        if path == prefix {
            return Some(None);
        }
        if let Some(rest) = path.strip_prefix(prefix)
            && rest.starts_with('/')
        {
            let trimmed = rest.trim_matches('/');
            return Some((!trimmed.is_empty()).then_some(trimmed));
        }
    }
    None
}

fn percent_decode_query_val(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Ok(s), Some(Ok(v))) = (
                    std::str::from_utf8(&bytes[i + 1..i + 3]),
                    std::str::from_utf8(&bytes[i + 1..i + 3])
                        .ok()
                        .map(|h| u8::from_str_radix(h, 16)),
                ) {
                    let _ = s;
                    out.push(v);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_exit_country_query(query: &str) -> (bool, Option<String>) {
    let mut refresh = false;
    let mut node: Option<String> = None;
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        match k {
            "refresh" => {
                let lv = v.trim().to_ascii_lowercase();
                refresh = matches!(lv.as_str(), "1" | "true" | "yes" | "on");
            }
            "node" | "active_node" => {
                let decoded = percent_decode_query_val(v);
                let trimmed = decoded.trim();
                if !trimmed.is_empty() {
                    node = Some(trimmed.to_string());
                }
            }
            _ => {}
        }
    }
    (refresh, node)
}

pub(crate) fn panel_prefers_dual_stack(listen_addr: &str) -> bool {
    #[cfg(target_os = "linux")]
    let bindv6only = std::fs::read_to_string("/proc/sys/net/ipv6/bindv6only").ok();
    #[cfg(not(target_os = "linux"))]
    let bindv6only: Option<String> = None;
    should_use_dual_stack_v6_bind(listen_addr, bindv6only.as_deref())
}

async fn bind_panel_listener(
    listen_addr: &str,
    port: u16,
) -> anyhow::Result<(TcpListener, String)> {
    if panel_prefers_dual_stack(listen_addr) {
        let v6_addr = format!("[::]:{port}");
        if let Ok(listener) = TcpListener::bind(&v6_addr).await {
            return Ok((listener, v6_addr));
        }
    }

    let addr = format!("{listen_addr}:{port}");
    let listener = TcpListener::bind(&addr).await?;
    Ok((listener, addr))
}

const PANEL_BIND_MAX_ATTEMPTS: usize = 30;
const PANEL_BIND_RETRY_DELAY: Duration = Duration::from_millis(500);

pub async fn bind_panel_listener_with_retry(
    listen_addr: &str,
    port: u16,
) -> anyhow::Result<(TcpListener, String)> {
    bind_panel_listener_with_retry_config(
        listen_addr,
        port,
        PANEL_BIND_MAX_ATTEMPTS,
        PANEL_BIND_RETRY_DELAY,
    )
    .await
}

async fn bind_panel_listener_with_retry_config(
    listen_addr: &str,
    port: u16,
    max_attempts: usize,
    retry_delay: Duration,
) -> anyhow::Result<(TcpListener, String)> {
    let attempts = max_attempts.max(1);
    let mut last_err: Option<std::io::Error> = None;
    for attempt in 0..attempts {
        match bind_panel_listener(listen_addr, port).await {
            Ok(v) => return Ok(v),
            Err(e) => {
                let io_err = e
                    .downcast_ref::<std::io::Error>()
                    .map(|ie| (ie.kind(), ie.to_string()));
                let retryable = matches!(
                    io_err.as_ref().map(|(k, _)| k),
                    Some(std::io::ErrorKind::AddrNotAvailable | std::io::ErrorKind::AddrInUse)
                );
                if retryable && attempt + 1 < attempts {
                    if attempt == 0 || attempt == 9 {
                        eprintln!(
                            "[tachyon] waiting for panel socket {listen_addr}:{port} ({e:#}); retry {}/{attempts}",
                            attempt + 1
                        );
                    }
                    last_err = Some(std::io::Error::other(e.to_string()));
                    tokio::time::sleep(retry_delay).await;
                    continue;
                }
                if !matches!(listen_addr.trim(), "0.0.0.0" | "::" | "[::]" | "")
                    && matches!(
                        io_err.as_ref().map(|(k, _)| k),
                        Some(std::io::ErrorKind::AddrNotAvailable)
                    )
                {
                    eprintln!(
                        "[tachyon] listen_addr {listen_addr}:{port} unavailable ({e:#}); falling back to 0.0.0.0:{port}"
                    );
                    return bind_panel_listener("0.0.0.0", port).await;
                }
                if let Some(prev) = last_err {
                    return Err(prev.into());
                }
                return Err(e);
            }
        }
    }
    bind_panel_listener("0.0.0.0", port).await
}

pub async fn run_server_on_listener(
    listener: TcpListener,
    bound_addr: String,
    base_path: String,
    state: Arc<AppState>,
    core: Arc<CoreManager>,
) -> anyhow::Result<()> {
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(1680);
    if !crate::platform::is_entware() {
        let (launcher_url, launcher_auto_open) = {
            let d = state.data.read().await;
            (
                d.settings.luci_launcher_url.clone(),
                d.settings.luci_launcher_auto_open,
            )
        };
        ubus_bridge::sync_router_luci_launcher(port, &base_path, &launcher_url, launcher_auto_open)
            .await;
    }
    eprintln!("[tachyon] Router Panel listening on http://{bound_addr}{base_path}");
    let conn_sem = Arc::new(tokio::sync::Semaphore::new(256));
    let mut last_accept_err_log: Option<std::time::Instant> = None;

    loop {
        let (stream, peer) = match listener.accept().await {
            Ok(v) => v,
            Err(err) => {
                let should_log =
                    last_accept_err_log.is_none_or(|ts| ts.elapsed() >= Duration::from_secs(10));
                if should_log {
                    eprintln!("[tachyon] panel accept error: {err}");
                    last_accept_err_log = Some(std::time::Instant::now());
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };
        let Ok(permit) = Arc::clone(&conn_sem).acquire_owned().await else {
            continue;
        };
        let _ = stream.set_nodelay(true);
        let state = Arc::clone(&state);
        let core = Arc::clone(&core);
        let peer_ip = peer.ip().to_string();
        let local_ip = stream.local_addr().ok().map(|sa| sa.ip());
        tokio::spawn(async move {
            let _permit = permit;
            let _ = tokio::time::timeout(
                Duration::from_secs(120),
                handle_conn(stream, &state, &core, &peer_ip, local_ip),
            )
            .await;
        });
    }
}

#[allow(dead_code)]
pub async fn run_server(state: Arc<AppState>, core: Arc<CoreManager>) -> anyhow::Result<()> {
    let (listen_addr, port, base_path) = {
        let d = state.data.read().await;
        (
            d.settings.listen_addr.clone(),
            d.settings.listen_port,
            d.settings.web_base_path.clone(),
        )
    };
    let (listener, bound_addr) = bind_panel_listener_with_retry(&listen_addr, port).await?;
    run_server_on_listener(listener, bound_addr, base_path, state, core).await
}

fn discovery_router_name(d: &RouterStoreData) -> Option<String> {
    let custom = d.settings.router_name.trim();
    if !custom.is_empty() {
        return Some(custom.to_string());
    }
    let telegram_name = d.preserved_telegram_router_name();
    if !telegram_name.is_empty() {
        return Some(telegram_name);
    }
    let subscription_title = d.settings.server_subscription_title.trim();
    (!subscription_title.is_empty()).then(|| subscription_title.to_string())
}

async fn handle_conn(
    mut stream: TcpStream,
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    peer_ip: &str,
    local_ip: Option<std::net::IpAddr>,
) -> anyhow::Result<()> {
    let mut buf = vec![0u8; 16384];
    let mut total = 0usize;
    let header_end = loop {
        if total >= MAX_REQ_BYTES {
            return send_json(&mut stream, 413, &json!({"error": "request too large"})).await;
        }
        if total == buf.len() {
            buf.resize((buf.len() * 2).min(MAX_REQ_BYTES), 0);
        }
        let n = stream.read(&mut buf[total..]).await?;
        if n == 0 {
            return Ok(());
        }
        total += n;
        if let Some(pos) = find_header_end(&buf[..total]) {
            break pos;
        }
    };

    let head_str = String::from_utf8_lossy(&buf[..header_end]).into_owned();
    let (method, raw_path, query) = parse_request_line(&head_str);
    let host_hdr = parse_header(&head_str, "host");
    let origin_hdr = parse_header(&head_str, "origin");
    let referer_hdr = parse_header(&head_str, "referer");
    let content_len = parse_header(&head_str, "content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    let is_chunked = parse_header(&head_str, "transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
    let expects_continue = parse_header(&head_str, "expect")
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("100-continue"));

    if expects_continue && (is_chunked || content_len > 0) && total == header_end {
        stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").await?;
    }

    let chunked_body = if is_chunked {
        match read_chunked_request_body(&mut stream, &buf[header_end..total], MAX_REQ_BYTES).await {
            Ok(bytes) => Some(bytes),
            Err("payload too large") => {
                return send_json(&mut stream, 413, &json!({"error": "payload too large"})).await;
            }
            Err(_) => {
                return send_json(
                    &mut stream,
                    400,
                    &json!({"error": "invalid chunked encoding"}),
                )
                .await;
            }
        }
    } else {
        None
    };

    let body = if let Some(ref decoded) = chunked_body {
        decoded.as_slice()
    } else {
        let Some(body_end) = compute_request_body_end(header_end, content_len, MAX_REQ_BYTES)
        else {
            return send_json(&mut stream, 413, &json!({"error": "payload too large"})).await;
        };

        while total < body_end {
            if buf.len() < body_end {
                buf.resize(body_end, 0);
            }
            let n = stream.read(&mut buf[total..body_end]).await?;
            if n == 0 {
                break;
            }
            total += n;
        }
        &buf[header_end..total.min(body_end)]
    };

    if method == "OPTIONS" {
        let allowed_origin = {
            let d = state.data.read().await;
            origin_hdr
                .map(str::trim)
                .filter(|o| !o.is_empty() && host_matches_cors(o, &d.settings.cors_origins))
                .map(str::to_string)
        };
        return send_empty_cors(&mut stream, allowed_origin.as_deref()).await;
    }

    {
        let cors_origins = {
            let d = state.data.read().await;
            d.settings.cors_origins.clone()
        };
        let forwarded_host = if is_loopback_peer_ip(peer_ip) {
            parse_header(&head_str, "x-forwarded-host")
                .and_then(|v| v.split(',').next())
                .map(str::trim)
                .filter(|s| !s.is_empty() && is_valid_host_header(s))
        } else {
            None
        };
        if !is_request_origin_allowed_with_forwarded(
            method,
            host_hdr,
            forwarded_host,
            origin_hdr,
            referer_hdr,
            &cors_origins,
        ) {
            return send_json(
                &mut stream,
                403,
                &json!({"error": "cross-origin request rejected"}),
            )
            .await;
        }
    }

    // Normalize `/cgi-bin/tachyon-agent/*` alias to `/api/agent/v1/*`.
    // Keep the common path borrowed; allocate only when the alias is used.
    let normalized_path = raw_path
        .strip_prefix("/cgi-bin/tachyon-agent")
        .map(|rest| format!("/api/agent/v1{rest}"));
    let path = normalized_path.as_deref().unwrap_or(raw_path);

    #[cfg(feature = "parental")]
    {
        let (gm_snap, lang_snap, reg_snap, tailscale_enabled) = {
            let d = state.data.read().await;
            let need_reg = d.guest_mode.enabled && d.guest_mode.block_router_admin;
            (
                d.guest_mode.clone(),
                d.settings.lang.clone(),
                if need_reg {
                    Some(d.device_registry.clone())
                } else {
                    None
                },
                crate::net_stack::is_tailscale_enabled(&d),
            )
        };
        if let Some(registry) = reg_snap {
            let active_list = if is_guest_zero_trust_mode(&gm_snap) {
                &gm_snap.trusted_devices
            } else {
                &gm_snap.guest_devices
            };
            let peer_mac = resolve_peer_mac_if_needed(peer_ip, active_list, &registry).await;
            if is_peer_blocked_by_guest_mode(
                &gm_snap,
                peer_ip,
                peer_mac.as_deref(),
                tailscale_enabled,
            ) {
                let is_api_or_cgi = path.starts_with("/api/")
                    || path == "/ubus"
                    || path.starts_with("/ubus/")
                    || path.starts_with("/cgi-bin/luci/admin/ubus")
                    || path.starts_with("/cgi-bin/luci/admin/uci")
                    || path.starts_with("/cgi-bin/cgi-exec")
                    || path.starts_with("/cgi-bin/cgi-download");
                if is_api_or_cgi {
                    return send_json(
                        &mut stream,
                        403,
                        &json!({"ok": false, "error": "Access denied by Guest Mode policy"}),
                    )
                    .await;
                }
                return send_html_forbidden(&mut stream, &lang_snap).await;
            }
        }
    }

    let mut token = extract_token(&head_str);
    let is_ws_upgrade = method == "GET"
        && parse_header(&head_str, "upgrade")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("websocket"));
    let query_token = if token.is_empty() && is_ws_upgrade {
        query.split('&').find_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            if k == "token" && !v.trim().is_empty() {
                Some(percent_decode_query_val(v))
            } else {
                None
            }
        })
    } else {
        None
    };
    if let Some(ref qt) = query_token {
        token = qt.as_str();
    }
    let local_ipc_hdr = parse_header(&head_str, "x-tachyon-local-token").unwrap_or_default();

    // Serve standalone Preact UI (`/v2` and `/v2/*`) before legacy LuCI shell routes.
    if method == "GET" {
        if path == "/v2" {
            let resp = "HTTP/1.1 302 Found\r\nLocation: /v2/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            stream.write_all(resp.as_bytes()).await?;
            return Ok(());
        }
        if let Some(rel) = path.strip_prefix("/v2/") {
            let accept_gzip = parse_header(&head_str, "accept-encoding")
                .is_some_and(|v| v.to_ascii_lowercase().contains("gzip"));
            if let Some(asset) = ui_static::resolve_ui_asset(rel, accept_gzip) {
                let inm = parse_header(&head_str, "if-none-match");
                if inm == Some(asset.etag.as_str()) {
                    return send_not_modified(&mut stream, &asset.etag).await;
                }
                let cache_ctrl = if asset.is_immutable {
                    "public, max-age=31536000, immutable"
                } else {
                    "no-cache"
                };
                return stream_static_file_encoded(
                    &mut stream,
                    &asset.path,
                    asset.content_type,
                    asset.size,
                    &asset.etag,
                    cache_ctrl,
                    asset.is_gzip,
                )
                .await;
            }
            return send_json(
                &mut stream,
                404,
                &json!({"error": "standalone UI assets not installed"}),
            )
            .await;
        }
    }

    // Serve 1:1 TypeScript LuCI SPA (`fe-app-tachyon`) or login page at `/`, `/tachyon*`, and `/cgi-bin/luci/admin/services/tachyon*`
    if method == "GET" {
        if let Some(sub) = extract_luci_shell_subview(path) {
            let (ui_lang, auth_enabled, auth_mode, custom_router_name) = {
                let d = state.data.read().await;
                (
                    d.settings.lang.clone(),
                    d.settings.panel_auth_enabled,
                    crate::store::effective_panel_auth_mode(&d.settings.panel_auth_mode),
                    d.effective_custom_router_name(),
                )
            };
            if auth_enabled
                && !is_authenticated(state, token, local_ipc_hdr, peer_ip, local_ip).await
            {
                let html = ubus_bridge::serve_login_page_with_router_name(
                    &ui_lang,
                    &auth_mode,
                    &custom_router_name,
                );
                return send_html(&mut stream, &html).await;
            }
            let html =
                ubus_bridge::serve_luci_shell_with_router_name(sub, &ui_lang, &custom_router_name);
            return send_html(&mut stream, &html).await;
        }
        if path == "/favicon.svg" || path == "/favicon.ico" {
            let etag = "\"tachyon-favicon-v1\"";
            let inm = parse_header(&head_str, "if-none-match");
            if inm == Some(etag) {
                return send_not_modified(&mut stream, etag).await;
            }
            let cache_ctrl = if query.contains("v=") {
                "public, max-age=31536000, immutable"
            } else {
                "public, max-age=86400"
            };
            return send_cached_bytes(
                &mut stream,
                "image/svg+xml; charset=utf-8",
                ubus_bridge::TACHYON_FAVICON_SVG.as_bytes(),
                etag,
                cache_ctrl,
            )
            .await;
        }
        if let Some(lang) = path
            .strip_prefix("/cgi-bin/luci/admin/translations/")
            .or_else(|| path.strip_prefix("/admin/translations/"))
        {
            if lang.starts_with("ru")
                && let Some((file_path, mime, size, etag)) =
                    ubus_bridge::resolve_static_asset("resources/view/tachyon/i18n_ru.js")
            {
                let inm = parse_header(&head_str, "if-none-match");
                if inm == Some(etag.as_str()) {
                    return send_not_modified(&mut stream, &etag).await;
                }
                let cache_ctrl = if query.contains("v=") {
                    "public, max-age=31536000, immutable"
                } else {
                    "public, max-age=300"
                };
                return stream_static_file(&mut stream, &file_path, mime, size, &etag, cache_ctrl)
                    .await;
            }
            let etag = ubus_bridge::translations_etag(lang);
            let inm = parse_header(&head_str, "if-none-match");
            if inm == Some(etag) {
                return send_not_modified(&mut stream, etag).await;
            }
            let js = ubus_bridge::serve_translations_js(lang);
            let cache_ctrl = if query.contains("v=") {
                "public, max-age=31536000, immutable"
            } else {
                "public, max-age=300"
            };
            return send_cached_bytes(
                &mut stream,
                "application/javascript; charset=utf-8",
                js.as_bytes(),
                etag,
                cache_ctrl,
            )
            .await;
        }
        if path == "/yacd" || path.starts_with("/yacd/") {
            let auth_enabled = state.data.read().await.settings.panel_auth_enabled;
            if auth_enabled
                && !is_authenticated(state, token, local_ipc_hdr, peer_ip, local_ip).await
            {
                return send_redirect(&mut stream, "/").await;
            }
            let rel_raw = path
                .strip_prefix("/yacd")
                .unwrap_or("")
                .trim_start_matches('/');
            let rel = if rel_raw.is_empty() {
                "index.html"
            } else {
                rel_raw
            };
            if !rel.contains("..") {
                let p = crate::platform::paths();
                let yacd_roots = [
                    p.core_config_dir.join("ui"),
                    p.share_dir.join("ui"),
                    p.www_dir.join("yacd"),
                    std::path::PathBuf::from("/etc/tachyon-core/ui"),
                    std::path::PathBuf::from("/www/yacd"),
                    std::path::PathBuf::from("/usr/share/tachyon-core/ui"),
                ];
                for root in &yacd_roots {
                    let candidate = root.join(rel);
                    let target = if candidate.is_file() {
                        candidate
                    } else {
                        root.join("index.html")
                    };
                    if target.is_file()
                        && let Ok(meta) = std::fs::metadata(&target)
                    {
                        let size = meta.len();
                        let ext = target
                            .extension()
                            .and_then(|s| s.to_str())
                            .unwrap_or("")
                            .to_ascii_lowercase();
                        let mime = match ext.as_str() {
                            "html" | "htm" => "text/html; charset=utf-8",
                            "js" | "mjs" => "application/javascript; charset=utf-8",
                            "css" => "text/css; charset=utf-8",
                            "json" | "map" => "application/json; charset=utf-8",
                            "svg" => "image/svg+xml",
                            "png" => "image/png",
                            "jpg" | "jpeg" => "image/jpeg",
                            "ico" => "image/x-icon",
                            "woff2" => "font/woff2",
                            "woff" => "font/woff",
                            "wasm" => "application/wasm",
                            _ => "application/octet-stream",
                        };
                        let mtime = meta
                            .modified()
                            .ok()
                            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                            .map(|d| d.as_secs())
                            .unwrap_or(0);
                        let etag = format!("\"yacd-{size}-{mtime}\"");
                        let inm = parse_header(&head_str, "if-none-match");
                        if inm == Some(etag.as_str()) {
                            return send_not_modified(&mut stream, &etag).await;
                        }
                        return stream_static_file(
                            &mut stream,
                            &target,
                            mime,
                            size,
                            &etag,
                            "public, max-age=300",
                        )
                        .await;
                    }
                }
            }
            return send_json(
                &mut stream,
                404,
                &json!({"error": "yacd UI assets not found"}),
            )
            .await;
        }
        if let Some(rel) = path.strip_prefix("/luci-static/") {
            if let Some((file_path, mime, size, etag)) = ubus_bridge::resolve_static_asset(rel) {
                let inm = parse_header(&head_str, "if-none-match");
                if inm == Some(etag.as_str()) {
                    return send_not_modified(&mut stream, &etag).await;
                }
                let cache_ctrl = if query.contains("v=") {
                    "public, max-age=31536000, immutable"
                } else {
                    "public, max-age=60"
                };
                return stream_static_file(&mut stream, &file_path, mime, size, &etag, cache_ctrl)
                    .await;
            }
            return send_json(&mut stream, 404, &json!({"error": "asset not found"})).await;
        }
    }

    // Public Router Subscription Endpoint (`/sub/:token`, `/sub/:token/:client_sub_id`, `/cgi-bin/tachyon-sub/:token`, or `/cgi-bin/tachyon-sub?token=:token`)
    if method == "GET"
        && let Some((sub_tok, client_sub_opt)) = extract_router_sub_parts(path, query)
    {
        #[cfg(not(feature = "server-inbounds"))]
        {
            let _ = (sub_tok, client_sub_opt);
            return send_requires_full(&mut stream).await;
        }
        #[cfg(feature = "server-inbounds")]
        {
            if is_router_sub_rate_limited() {
                return send_json(
                    &mut stream,
                    429,
                    &json!({"error": "too many invalid subscription requests"}),
                )
                .await;
            }
            let d = state.data.read().await;
            if !d.settings.server_subscription_enabled {
                return send_json(
                    &mut stream,
                    404,
                    &json!({"error": "subscriptions disabled"}),
                )
                .await;
            }
            if !is_router_sub_authorized(sub_tok, &d.settings.server_subscription_token) {
                record_router_sub_auth_failure();
                return send_json(
                    &mut stream,
                    401,
                    &json!({"error": "invalid subscription token"}),
                )
                .await;
            }
            let app_param = query.split('&').find_map(|kv| {
                kv.strip_prefix("app=")
                    .or_else(|| kv.strip_prefix("format="))
            });
            let fmt = app_param.unwrap_or(&d.settings.server_subscription_format);
            let eff_host = resolve_effective_sub_host(&d, host_hdr);
            if let Some(client_sub_id) = client_sub_opt {
                if let Some(payload) = config_gen::build_client_subscription_payload(
                    &d,
                    client_sub_id,
                    eff_host.as_deref(),
                    fmt,
                ) {
                    return send_plain(&mut stream, &payload).await;
                }
                return send_json(
                    &mut stream,
                    404,
                    &json!({"error": "client subscription not found or inactive"}),
                )
                .await;
            }
            let payload =
                config_gen::build_router_subscription_payload(&d, eff_host.as_deref(), fmt);
            return send_plain(&mut stream, &payload).await;
        }
    }

    // Public discovery, auth status, login, and logout endpoints
    if method == "GET" && path == "/api/discovery" {
        let (router_name, fakeip_enabled, fakeip_inet4_range, fakeip_inet6_range, listen_port) = {
            let d = state.data.read().await;
            (
                discovery_router_name(&d),
                d.settings.fakeip_enabled,
                d.settings.fakeip_inet4_range.clone(),
                d.settings.fakeip_inet6_range.clone(),
                d.settings.listen_port,
            )
        };
        let (lan_ip, _) = crate::sys_info::detect_router_ips();
        let router_name = router_name.unwrap_or_else(crate::sys_info::read_router_model);
        return send_json(
            &mut stream,
            200,
            &json!({
                "service": "tachyon-router",
                "version": crate::store::TACHYON_VERSION,
                "edition": crate::store::TACHYON_EDITION,
                "router_name": router_name,
                "fakeip_enabled": fakeip_enabled,
                "fakeip_inet4_range": fakeip_inet4_range,
                "fakeip_inet6_range": fakeip_inet6_range,
                "lan_ip": lan_ip,
                "listen_port": listen_port,
                "ticket_endpoint": "/api/ticket/export",
            }),
        )
        .await;
    }
    if method == "GET" && path == "/api/auth/status" {
        return handle_auth_status(&mut stream, state, token, local_ipc_hdr, peer_ip, local_ip)
            .await;
    }
    if method == "POST" && (path == "/api/login" || path == "/login") {
        return handle_login(&mut stream, state, body, peer_ip).await;
    }
    if method == "POST" && (path == "/api/logout" || path == "/logout") {
        return handle_logout(&mut stream, state, token).await;
    }

    // Authenticate session token, local IPC token, Agent API Bearer token, or trusted LAN/Tailscale peer (when auth is disabled)
    if !is_authenticated(state, token, local_ipc_hdr, peer_ip, local_ip).await {
        return send_json(&mut stream, 401, &json!({"error": "unauthorized"})).await;
    }

    if method == "POST" && path == "/api/auth/credentials" {
        return handle_update_credentials(&mut stream, state, token, body).await;
    }

    // Model Context Protocol endpoint
    if method == "POST" && (path == "/mcp" || path == "/api/agent/v1/mcp") {
        #[cfg(not(feature = "mcp"))]
        {
            let _ = (body, core);
            return send_requires_full(&mut stream).await;
        }
        #[cfg(feature = "mcp")]
        {
            let Ok(req_val) = serde_json::from_slice::<Value>(body) else {
                return send_json(&mut stream, 400, &json!({"error": "invalid json"})).await;
            };
            let is_notification = req_val.get("id").is_none_or(Value::is_null)
                && req_val
                    .get("method")
                    .and_then(Value::as_str)
                    .is_some_and(|m| m.starts_with("notifications/"));
            let resp = mcp::handle_mcp_rpc(state, core, &req_val).await;
            if is_notification {
                return send_json(&mut stream, 202, &json!({})).await;
            }
            return send_json(&mut stream, 200, &resp).await;
        }
    }

    // LuCI / ubus JSON-RPC 2.0 endpoint (single or batch)
    if method == "POST"
        && (path == "/ubus"
            || path.starts_with("/ubus/")
            || path == "/cgi-bin/luci/admin/ubus"
            || path.starts_with("/cgi-bin/luci/admin/ubus/"))
    {
        let resp = ubus_bridge::handle_ubus_post(body, state, core).await;
        return send_json(&mut stream, 200, &resp).await;
    }

    // LuCI HTTP UCI apply/confirm/revert endpoints
    if method == "POST"
        && let Some(action) = path
            .strip_prefix("/cgi-bin/luci/admin/uci/")
            .or_else(|| path.strip_prefix("/admin/uci/"))
    {
        let (status, payload) = ubus_bridge::handle_uci_http_action(action, state, core).await;
        if let Some(val) = payload {
            return send_json(&mut stream, status, &val).await;
        }
        return send_bytes(&mut stream, status, "text/plain; charset=utf-8", b"").await;
    }

    // WebSocket reverse-proxy to local `tachyon-core` Clash API (`/traffic`, `/connections`, `/logs`)
    if is_ws_upgrade
        && let Some(upstream_ws_path) = match path {
            "/api/core/ws/traffic" => Some("/traffic"),
            "/api/core/ws/connections" => Some("/connections"),
            "/api/core/ws/logs" => Some("/logs"),
            _ => None,
        }
    {
        return proxy_clash_websocket(
            stream,
            core,
            &head_str,
            upstream_ws_path,
            query,
            &buf[header_end..total],
        )
        .await;
    }

    // Direct CGI helpers (`fs.exec_direct` / `fs.read_direct`)
    if method == "POST" && (path == "/cgi-bin/cgi-exec" || path == "/cgi-bin/cgi-download") {
        let (status, mime, out_bytes) =
            ubus_bridge::handle_cgi_direct(path, body, state, core).await;
        return send_bytes(&mut stream, status, mime, &out_bytes).await;
    }

    Box::pin(dispatch_api(
        &mut stream,
        state,
        core,
        method,
        path,
        query,
        body,
        host_hdr,
    ))
    .await
}

pub(crate) async fn commit_and_sync(
    state: &Arc<AppState>,
    candidate: RouterStoreData,
) -> anyhow::Result<transaction::ConfigPlanReport> {
    let plan = transaction::commit_transaction(state, candidate).await?;
    let committed = state.data.read().await.clone();
    ubus_bridge::sync_from_store_to_json_and_cache(&committed);
    Ok(plan)
}

async fn run_route_trace(state: &Arc<AppState>, core: &Arc<CoreManager>, body: &[u8]) -> Value {
    let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
    let client_ip = val
        .get("client_ip")
        .or_else(|| val.get("src_ip"))
        .or_else(|| val.get("source_ip"))
        .and_then(Value::as_str)
        .unwrap_or("192.168.1.100");
    let target = val
        .get("target")
        .or_else(|| val.get("host"))
        .or_else(|| val.get("domain"))
        .and_then(Value::as_str)
        .unwrap_or("www.youtube.com");
    let port = val
        .get("port")
        .or_else(|| val.get("dst_port"))
        .and_then(Value::as_u64)
        .unwrap_or(443) as u16;
    let proto = val.get("protocol").and_then(Value::as_str).unwrap_or("tcp");
    let d = state.data.read().await.clone();
    let mut res =
        diagnostics::explain_route_with_engine(core, &d, client_ip, target, port, proto).await;
    if let Some(obj) = res.as_object_mut() {
        let sec = obj
            .get("matched_section")
            .or_else(|| obj.get("section"))
            .and_then(Value::as_str)
            .unwrap_or("direct")
            .to_string();
        obj.entry("matched_section".to_string())
            .or_insert_with(|| json!(sec));
        obj.entry("section".to_string())
            .or_insert_with(|| json!(sec));

        let out = obj
            .get("outbound")
            .or_else(|| obj.get("action"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        obj.entry("outbound".to_string())
            .or_insert_with(|| json!(out));
        obj.entry("action".to_string())
            .or_insert_with(|| json!(out));

        let reason = obj
            .get("reason")
            .or_else(|| obj.get("matched_rule"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        obj.entry("reason".to_string())
            .or_insert_with(|| json!(reason));
        obj.entry("matched_rule".to_string())
            .or_insert_with(|| json!(reason));

        if !obj.get("steps").is_some_and(Value::is_array) {
            obj.insert("steps".to_string(), json!([]));
        }
    }
    res
}

fn fuzzer_response(results: &[diagnostics::FuzzerStrategyResult]) -> Value {
    let best = results
        .iter()
        .filter(|result| result.success)
        .min_by_key(|result| result.latency_ms);
    json!({
        "recommended_preset": best.map(|result| result.preset.as_str()),
        "best_latency_ms": best.map(|result| result.latency_ms),
        "strategies": results,
        "results": results,
    })
}

#[cfg(feature = "monitoring-full")]
fn parse_config_plan_candidate(
    method: &str,
    body: &[u8],
) -> Result<Option<crate::store::RouterStoreData>, ()> {
    if method != "POST" || body.is_empty() {
        return Ok(None);
    }
    if let Ok(candidate) = serde_json::from_slice::<crate::store::RouterStoreData>(body) {
        return Ok(Some(candidate));
    }
    let mut value: Value = serde_json::from_slice(body).map_err(|_| ())?;
    if value.as_object().is_some_and(|object| object.is_empty()) {
        return Ok(None);
    }
    let candidate = value.get_mut("candidate").map(Value::take).ok_or(())?;
    serde_json::from_value(candidate).map(Some).map_err(|_| ())
}

async fn handle_config_plan(
    stream: &mut TcpStream,
    state: &Arc<AppState>,
    method: &str,
    body: &[u8],
) -> anyhow::Result<()> {
    #[cfg(feature = "monitoring-full")]
    let candidate_opt = match parse_config_plan_candidate(method, body) {
        Ok(candidate) => candidate,
        Err(()) => {
            return send_json(
                stream,
                400,
                &json!({"error": "invalid configuration candidate"}),
            )
            .await;
        }
    };
    #[cfg(not(feature = "monitoring-full"))]
    let _ = (method, body);
    let (mut plan, compiled_core, mut snapshot) = {
        let d = state.data.read().await;
        let current = || {
            let (p, c) = transaction::analyze_config_plan_with_compiled(&d);
            (p, c, Box::new(d.clone()))
        };
        #[cfg(feature = "monitoring-full")]
        if let Some(cand) = candidate_opt {
            let (p, c) = transaction::analyze_config_plan_with_diff(&d, &cand);
            (p, c, Box::new(cand))
        } else {
            current()
        }
        #[cfg(not(feature = "monitoring-full"))]
        {
            current()
        }
    };
    let nft_txt = if snapshot.settings.selected_policies() {
        String::new()
    } else {
        net_stack::compile_nftables_ruleset(&snapshot)
    };
    let iptables = if let Some(scope) = crate::keenetic_policy::plan(&snapshot, &mut plan).await {
        snapshot.settings.keenetic_scope = Some(scope);
        Some(crate::net_stack_iptables::compile_iptables_preview(
            &snapshot,
        ))
    } else {
        None
    };
    let core_cfg = compiled_core.unwrap_or_else(|| json!({}));
    send_json(
        stream,
        200,
        &json!({
            "plan": plan,
            "compiled_core_config": crypto_gen::redact_json_value(&core_cfg),
            "compiled_nftables": nft_txt,
            "compiled_iptables": iptables,
        }),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
async fn dispatch_api(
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
            let redacted_store = {
                let store = state.data.read().await;
                redact_store_for_bootstrap(&store)
            };
            let live = {
                let live = state.live.read().await;
                json!(&*live)
            };
            let (sys_res, doctor, updates) = tokio::join!(
                tokio::task::spawn_blocking(sys_info::collect_host_info),
                Box::pin(diagnostics::run_local_doctor_with_core(state, core)),
                Box::pin(core.check_updates()),
            );
            let sys = sys_res.unwrap_or_else(|_| sys_info::collect_host_info());
            send_json(
                stream,
                200,
                &json!({
                    "system": sys,
                    "store": redacted_store,
                    "live": live,
                    "doctor": doctor,
                    "updates": updates,
                }),
            )
            .await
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
                        return send_json(stream, 200, &json!({"ok": false, "error": "malformed"}))
                            .await;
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
                        send_json(stream, 200, &json!({"ok": false, "error": e.as_code()})).await
                    }
                }
            }
        }
        ("POST", "/api/core/start") => match core.start().await {
            Ok(()) => send_json(stream, 200, &json!({"ok": true})).await,
            Err(e) => send_json(stream, 500, &json!({"ok": false, "error": e.to_string()})).await,
        },
        ("POST", "/api/core/stop") => match core.stop().await {
            Ok(()) => send_json(stream, 200, &json!({"ok": true})).await,
            Err(e) => send_json(stream, 500, &json!({"ok": false, "error": e.to_string()})).await,
        },
        ("POST", "/api/core/reload") | ("POST", "/api/agent/v1/reload") => {
            match core.apply_or_reload().await {
                Ok(()) => send_json(stream, 200, &json!({"ok": true})).await,
                Err(e) => {
                    send_json(stream, 500, &json!({"ok": false, "error": e.to_string()})).await
                }
            }
        }
        ("POST", "/api/core/restart") | ("POST", "/api/agent/v1/restart") => {
            match core.restart().await {
                Ok(()) => send_json(stream, 200, &json!({"ok": true})).await,
                Err(e) => {
                    send_json(stream, 500, &json!({"ok": false, "error": e.to_string()})).await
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
                    send_json(stream, 503, &json!({"ok": false, "error": e.to_string()})).await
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
                    send_json(stream, 503, &json!({"ok": false, "error": e.to_string()})).await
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
                    send_json(stream, 503, &json!({"ok": false, "error": e.to_string()})).await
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
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                }
            }
        }
        ("GET", "/api/ebpf/dscp") => {
            match core.clash_request("GET", "/tachyon/ebpf/dscp", None).await {
                Ok(v) => send_json(stream, 200, &v).await,
                Err(e) => {
                    send_json(stream, 503, &json!({"ok": false, "error": e.to_string()})).await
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
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                }
            }
        }
        ("POST", "/api/core/mode") | ("PATCH", "/api/core/mode") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let mode = val.get("mode").and_then(Value::as_str).unwrap_or("");
            match core.set_clash_mode(mode).await {
                Ok(res) => send_json(stream, 200, &res).await,
                Err(e) => {
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                return send_json(stream, 400, &json!({"ok": false, "error": "invalid json"}))
                    .await;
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
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                Err(e) => send_json(stream, 400, &json!({"ok": false, "error": e})).await,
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
                        send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                    send_json(stream, 500, &json!({"ok": false, "error": e.to_string()})).await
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
            Err(e) => send_json(stream, 503, &json!({"ok": false, "error": e.to_string()})).await,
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
                    send_json(stream, 404, &json!({"ok": false, "error": e.to_string()})).await
                }
            }
        }
        ("POST", "/api/core/memory-trim") => {
            let _ = core
                .clash_request("POST", "/tachyon/memory/trim", Some("{}"))
                .await;
            send_json(stream, 200, &json!({"ok": true})).await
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
                return send_json(stream, 400, &json!({"error": "invalid connection id"})).await;
            } else {
                format!("/connections/{trimmed}")
            };
            let _ = core.clash_request("DELETE", &target, None).await;
            send_json(stream, 200, &json!({"ok": true})).await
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
            let ip_trimmed = ip_raw.trim();
            if ip_trimmed.parse::<std::net::IpAddr>().is_err() {
                return send_json(
                    stream,
                    400,
                    &json!({"ok": false, "error": "Invalid or missing 'ip' query parameter"}),
                )
                .await;
            }
            let data_snap = state.data.read().await.clone();
            let stored_meta = data_snap.device_registry.get(ip_trimmed).cloned();
            let need_lan_lookup = stored_meta
                .as_ref()
                .is_none_or(|m| m.mac.trim().is_empty() || m.custom_name.trim().is_empty());
            let lan_dev = if need_lan_lookup {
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
                    .filter_map(|ev| serde_json::to_value(ev).ok())
                    .collect();
                if matched_ev.is_empty() {
                    matched_ev = live
                        .events
                        .iter()
                        .rev()
                        .take(10)
                        .filter_map(|ev| serde_json::to_value(ev).ok())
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
            let (include_secrets, save_path_opt) = if method == "GET" {
                let inc = matches!(
                    extract_single_query_param(query, "include_secrets")
                        .unwrap_or_default()
                        .trim()
                        .to_ascii_lowercase()
                        .as_str(),
                    "1" | "true" | "yes" | "on"
                );
                (inc, None)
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
                (inc, sp)
            };
            let bundle = {
                let d = state.data.read().await;
                build_recovery_bundle_payload(&d, &state.path, include_secrets)
            };
            if let Some(raw_save) = save_path_opt {
                let validated = match validate_recovery_save_path(&raw_save) {
                    Ok(p) => p,
                    Err(e) => {
                        return send_json(stream, 400, &json!({"ok": false, "error": e})).await;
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
                let encoded = match serde_json::to_string_pretty(&bundle) {
                    Ok(s) => s,
                    Err(e) => {
                        return send_json(
                            stream,
                            500,
                            &json!({"ok": false, "error": format!("Failed to encode bundle: {e}")}),
                        )
                        .await;
                    }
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
                        "bundle": bundle,
                    }),
                )
                .await;
            }
            send_json(stream, 200, &json!({"ok": true, "bundle": bundle})).await
        }
        ("POST", "/api/recovery/verify") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_json(stream, 400, &json!({"ok": false, "error": "invalid json"}))
                    .await;
            };
            let res = verify_recovery_bundle_payload(&val);
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/core/route-domain") | ("POST", "/api/agent/v1/domain/add") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_json(stream, 400, &json!({"error": "invalid json"})).await;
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
                return send_json(stream, 400, &json!({"error": "domain is required"})).await;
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
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                }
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
                        return send_json(stream, 400, &json!({"ok": false, "error": err})).await;
                    }
                    send_json(stream, 200, &json!({"ok": true})).await
                }
                Err(e) => {
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                    return send_json(stream, 400, &json!({"ok": false, "error": e.to_string()}))
                        .await;
                }
            };
            let _ =
                crate::store::normalize_loaded_store_data(&mut candidate, &raw_yaml, &state.path);
            let bin = core.resolve_bin_path().await;
            if std::path::Path::new(&bin).exists()
                && let Ok(ir) = crate::config_gen::compile_core_config(&candidate)
                && let Err(err) =
                    crate::core_mgr::CoreManager::run_core_check_on_yaml_value(&bin, &ir).await
            {
                return send_json(stream, 400, &json!({"ok": false, "error": err})).await;
            }
            if crate::store::is_yaml_store_path(&state.path) {
                // Preserve comments written directly into the submitted YAML
                let _ = crate::crypto_gen::write_bytes_with_mode_if_changed(
                    &state.path,
                    raw_yaml.as_bytes(),
                    0o600,
                );
            }
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    let _ = core.apply_or_reload().await;
                    send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                }
                Err(e) => {
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                }
            }
        }
        ("PUT", "/api/store") | ("POST", "/api/wizard/apply") => {
            let Ok(mut candidate) = serde_json::from_slice::<RouterStoreData>(body) else {
                return send_json(stream, 400, &json!({"error": "invalid store schema"})).await;
            };
            let prev_sources: std::collections::HashMap<String, OutboundSource> = {
                let cur = state.data.read().await;
                cur.outbound_sources
                    .iter()
                    .map(|s| (s.id.clone(), s.clone()))
                    .collect()
            };
            let mut subs_to_refresh = Vec::new();
            let mut inline_links_to_parse: Vec<(usize, Vec<String>)> = Vec::new();
            for (src_idx, src) in candidate.outbound_sources.iter_mut().enumerate() {
                #[cfg(feature = "warp-auto")]
                if src.source_type == "warp_auto" {
                    let raw_custom = src.warp_auto_check_custom_url.trim();
                    if !raw_custom.is_empty()
                        && let Err(err) = crate::warp_auto::validate_custom_probe_url(raw_custom)
                    {
                        return send_json(stream, 400, &json!({"ok": false, "error": err})).await;
                    }
                    if let Err(err) = crate::warp_auto::validate_warp_auto_overrides(src) {
                        return send_json(stream, 400, &json!({"ok": false, "error": err})).await;
                    }
                }
                if src.source_type == "amnezia_premium" {
                    let prev_opt = prev_sources.get(&src.id);
                    preserve_redacted_amnezia_fields(src, prev_opt);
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
                        return send_json(stream, 400, &json!({"ok": false, "error": err})).await;
                    }
                    if src.cached_nodes.is_empty() {
                        inline_links_to_parse.push((src_idx, src.proxy_links.clone()));
                    }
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
                    for mut node in core
                        .parse_subscription_payload_via_core_or_fallback(link_or_b64)
                        .await
                    {
                        crate::config_gen::assign_unique_node_tag(&mut node, &mut taken_tags);
                        candidate.outbound_sources[src_idx].cached_nodes.push(node);
                    }
                }
                candidate.outbound_sources[src_idx].last_updated_unix = unix_now_secs();
            }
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
                    send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                }
                Err(e) => {
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                }
            }
        }
        ("POST", "/api/settings/save") | ("POST", "/api/agent/v1/config/set") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_json(stream, 400, &json!({"error": "invalid json"})).await;
            };
            let mut candidate = state.data.read().await.clone();
            let prev_update_channel = crate::updater::normalize_update_channel(
                &candidate.settings.component_update_channel,
            );
            match apply_settings_save_payload(&candidate.settings, &val) {
                Ok(updated) => candidate.settings = updated,
                Err(err) => {
                    return send_json(stream, 400, &json!({"ok": false, "error": err})).await;
                }
            }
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
                    send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                }
                Err(e) => {
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                    return send_json(stream, 400, &json!({"ok": false, "error": err})).await;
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
                    send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                }
                Err(e) => {
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                }
            }
        }
        ("POST", "/api/sections/delete") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_json(stream, 400, &json!({"error": "invalid json"})).await;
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
                    send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                }
                Err(e) => {
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                }
            }
        }
        ("POST", "/api/sections/select-node") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_json(stream, 400, &json!({"error": "invalid json"})).await;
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
                    send_json(stream, 200, &json!({"ok": true})).await
                }
                Err(e) => {
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                return send_json(stream, 400, &json!({"ok": false, "error": "invalid json"}))
                    .await;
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
                    return send_json(stream, 400, &json!({"ok": false, "error": err})).await;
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
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                }
            }
        }
        #[cfg(feature = "monitoring-full")]
        ("POST", "/api/routing/temp-overrides/clear") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_json(stream, 400, &json!({"ok": false, "error": "invalid json"}))
                    .await;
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
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                }
            }
        }
        ("POST", "/api/sections/reorder") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_json(stream, 400, &json!({"error": "invalid json"})).await;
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
                    let _ = core.apply_or_reload().await;
                    send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                }
                Err(e) => {
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                }
            }
        }
        ("POST", "/api/agent/v1/section/toggle") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_json(stream, 400, &json!({"error": "invalid json"})).await;
            };
            let id = val.get("id").and_then(Value::as_str).unwrap_or("");
            let mut candidate = state.data.read().await.clone();
            if let Some(sec) = candidate.sections.iter_mut().find(|s| s.id == id) {
                sec.enabled = val
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(!sec.enabled);
            }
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
                    send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                }
                Err(e) => {
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                }
            }
        }
        ("POST", "/api/conditions/save") => {
            let Ok(cond) = serde_json::from_slice::<TrafficCondition>(body) else {
                return send_json(stream, 400, &json!({"error": "invalid condition"})).await;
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
                    send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                }
                Err(e) => {
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                }
            }
        }
        ("POST", "/api/conditions/delete") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_json(stream, 400, &json!({"error": "invalid json"})).await;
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
                    send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                }
                Err(e) => {
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                }
            }
        }
        ("POST", "/api/sources/save") => {
            let Ok(mut src) = serde_json::from_slice::<OutboundSource>(body) else {
                return send_json(stream, 400, &json!({"error": "invalid source"})).await;
            };
            #[cfg(feature = "warp-auto")]
            if src.source_type == "warp_auto" {
                let raw_custom = src.warp_auto_check_custom_url.trim();
                if !raw_custom.is_empty()
                    && let Err(err) = crate::warp_auto::validate_custom_probe_url(raw_custom)
                {
                    return send_json(stream, 400, &json!({"ok": false, "error": err})).await;
                }
                if let Err(err) = crate::warp_auto::validate_warp_auto_overrides(&src) {
                    return send_json(stream, 400, &json!({"ok": false, "error": err})).await;
                }
            }
            if !src.proxy_links.is_empty() {
                if let Err(err) = validate_source_proxy_links(&src.proxy_links) {
                    return send_json(stream, 400, &json!({"ok": false, "error": err})).await;
                }
                src.cached_nodes.clear();
                let mut taken_tags = std::collections::HashSet::new();
                for link_or_b64 in &src.proxy_links {
                    for mut node in core
                        .parse_subscription_payload_via_core_or_fallback(link_or_b64)
                        .await
                    {
                        crate::config_gen::assign_unique_node_tag(&mut node, &mut taken_tags);
                        src.cached_nodes.push(node);
                    }
                }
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
                    amnezia_needs_sync = !src.amnezia_premium_key.trim().is_empty()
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
                if src.cached_nodes.is_empty() && !existing.cached_nodes.is_empty() {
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
                    amnezia_needs_sync =
                        !src.amnezia_premium_key.trim().is_empty() && src.cached_nodes.is_empty();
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
                    send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                }
                Err(e) => {
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                }
            }
        }
        ("POST", "/api/sources/delete") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_json(stream, 400, &json!({"error": "invalid json"})).await;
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
                    send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                }
                Err(e) => {
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                }
            }
        }
        ("POST", "/api/sources/warp-register") => match core.register_warp_source().await {
            Ok(val) => {
                let cur = state.data.read().await.clone();
                ubus_bridge::sync_from_store_to_json_and_cache(&cur);
                send_json(stream, 200, &val).await
            }
            Err(e) => send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await,
        },
        ("POST", "/api/outbounds/amnezia-premium/inspect") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_json(stream, 400, &json!({"ok": false, "error": "invalid json"}))
                    .await;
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
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                    return send_json(stream, 400, &json!({"ok": false, "error": e.to_string()}))
                        .await;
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
                    return send_json(stream, 400, &json!({"error": "invalid json"})).await;
                };
                let id = val.get("id").and_then(Value::as_str).unwrap_or("").trim();
                let slot_raw = val.get("slot").and_then(Value::as_u64).unwrap_or(0);
                let pinned = val.get("pinned").and_then(Value::as_bool).unwrap_or(true);
                let Ok(slot) = u8::try_from(slot_raw) else {
                    return send_json(stream, 400, &json!({"error": "invalid slot"})).await;
                };
                if id.is_empty() || slot == 0 {
                    return send_json(stream, 400, &json!({"error": "id and slot required"})).await;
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
                        send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                    return send_json(stream, 400, &json!({"ok": false, "error": "invalid json"}))
                        .await;
                };
                match Box::pin(crate::warp_auto::deploy_warp_auto_slots(core, &val)).await {
                    Ok(res) => send_json(stream, 200, &res).await,
                    Err(e) => {
                        send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                        send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                    Err(e) => send_json(stream, 400, &json!({"ok": false, "error": e})).await,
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
                    Err(e) => send_json(stream, 400, &json!({"ok": false, "error": e})).await,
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
                    Err(e) => send_json(stream, 400, &json!({"ok": false, "error": e})).await,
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
                    Err(e) => send_json(stream, 400, &json!({"ok": false, "error": e})).await,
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
                    Err(e) => send_json(stream, 400, &json!({"ok": false, "error": e})).await,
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
                    Err(e) => send_json(stream, 400, &json!({"ok": false, "error": e})).await,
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
                    Err(e) => send_json(stream, 400, &json!({"ok": false, "error": e})).await,
                }
            }
        }
        ("POST", "/api/balancers/save") => {
            let Ok(bal) = serde_json::from_slice::<BalancerConfig>(body) else {
                return send_json(stream, 400, &json!({"error": "invalid balancer"})).await;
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
                    send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                }
                Err(e) => {
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                }
            }
        }
        ("POST", "/api/balancers/delete") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_json(stream, 400, &json!({"error": "invalid json"})).await;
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
                    send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                }
                Err(e) => {
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                }
            }
        }
        ("POST", "/api/groups/save") => {
            let Ok(grp) = serde_json::from_slice::<OutboundGroup>(body) else {
                return send_json(stream, 400, &json!({"error": "invalid outbound group"})).await;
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
                    send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                }
                Err(e) => {
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                }
            }
        }
        ("POST", "/api/groups/delete") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_json(stream, 400, &json!({"error": "invalid json"})).await;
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
                    send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                }
                Err(e) => {
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                let Ok(mut srv) = serde_json::from_slice::<InboundServer>(body) else {
                    return send_json(stream, 400, &json!({"error": "invalid inbound server"}))
                        .await;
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
                        send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                    }
                    Err(e) => {
                        send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                    return send_json(stream, 400, &json!({"error": "invalid json"})).await;
                };
                let id = val.get("id").and_then(Value::as_str).unwrap_or("");
                let mut candidate = state.data.read().await.clone();
                candidate.servers.retain(|s| s.id != id);
                match commit_and_sync(state, candidate).await {
                    Ok(plan) => {
                        let _ = core.apply_or_reload().await;
                        send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                    }
                    Err(e) => {
                        send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                let d = state.data.read().await;
                let Some(srv) = d.servers.iter().find(|s| s.id == srv_id) else {
                    return send_json(stream, 404, &json!({"error": "server not found"})).await;
                };
                let eff_host = resolve_effective_sub_host(&d, host_hdr);
                let host_for_srv = if srv.public_host.trim().is_empty() {
                    eff_host.as_deref()
                } else {
                    None
                };
                let uri = config_gen::build_server_share_uri(srv, host_for_srv);
                let wg_conf = if srv.protocol == "awg" || srv.protocol == "wireguard" {
                    config_gen::build_server_wg_conf(srv, host_for_srv)
                } else {
                    String::new()
                };
                send_json(
                    stream,
                    200,
                    &json!({
                        "ok": true,
                        "id": srv.id,
                        "label": srv.label,
                        "protocol": srv.protocol,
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
                    return send_json(stream, 404, &json!({"error": "server not found"})).await;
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
                    return send_json(stream, 400, &json!({"error": "invalid json"})).await;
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
                    return send_json(stream, 404, &json!({"error": "server not found"})).await;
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
                                return send_json(stream, 400, &json!({"ok": false, "error": msg}))
                                    .await;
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
                                return send_json(stream, 400, &json!({"ok": false, "error": msg}))
                                    .await;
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
                        send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                    return send_json(stream, 400, &json!({"error": "invalid json"})).await;
                };
                let srv_id = val.get("server_id").and_then(Value::as_str).unwrap_or("");
                let cli_id = val.get("client_id").and_then(Value::as_str).unwrap_or("");
                let mut candidate = state.data.read().await.clone();
                let Some(srv) = candidate.servers.iter_mut().find(|s| s.id == srv_id) else {
                    return send_json(stream, 404, &json!({"error": "server not found"})).await;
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
                        send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                    return send_json(stream, 400, &json!({"error": "invalid json"})).await;
                };
                let srv_id = val.get("server_id").and_then(Value::as_str).unwrap_or("");
                let cli_id = val.get("client_id").and_then(Value::as_str).unwrap_or("");
                let mut candidate = state.data.read().await.clone();
                let Some(srv) = candidate.servers.iter_mut().find(|s| s.id == srv_id) else {
                    return send_json(stream, 404, &json!({"error": "server not found"})).await;
                };
                srv.clients_managed = true;
                let Some(cli) = srv.clients.iter_mut().find(|c| c.id == cli_id) else {
                    return send_json(stream, 404, &json!({"error": "client not found"})).await;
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
                        send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                    return send_json(stream, 400, &json!({"error": "invalid json"})).await;
                };
                let srv_id = val.get("server_id").and_then(Value::as_str).unwrap_or("");
                let cli_id = val.get("client_id").and_then(Value::as_str).unwrap_or("");
                core.sync_inbound_client_traffic_from_core(false).await;
                let mut candidate = state.data.read().await.clone();
                let Some(srv) = candidate.servers.iter_mut().find(|s| s.id == srv_id) else {
                    return send_json(stream, 404, &json!({"error": "server not found"})).await;
                };
                let Some(cli) = srv.clients.iter_mut().find(|c| c.id == cli_id) else {
                    return send_json(stream, 404, &json!({"error": "client not found"})).await;
                };
                cli.up = 0;
                cli.down = 0;
                match commit_and_sync(state, candidate).await {
                    Ok(plan) => {
                        let _ = core.apply_or_reload().await;
                        send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                    }
                    Err(e) => {
                        send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                    return send_json(stream, 400, &json!({"ok": false, "error": "invalid json"}))
                        .await;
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
                            return send_json(stream, 500, &json!({"ok": false, "error": err}))
                                .await;
                        }
                        crate::net_stack::sync_openwrt_firewall_rules(&snap).await;
                        let report = crate::sub_wan::check_sub_wan_preflight(
                            &snap,
                            cfg!(target_os = "linux"),
                        );
                        send_json(stream, 200, &json!({"ok": true, "sub_wan": report})).await
                    }
                    Err(e) => {
                        send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                let Ok(prof) = serde_json::from_slice::<ParentalProfile>(body) else {
                    return send_json(stream, 400, &json!({"error": "invalid profile"})).await;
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
                        send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                    }
                    Err(e) => {
                        send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                    return send_json(stream, 400, &json!({"error": "invalid json"})).await;
                };
                let id = val.get("id").and_then(Value::as_str).unwrap_or("");
                let mut candidate = state.data.read().await.clone();
                candidate.profiles.retain(|p| p.id != id);
                match commit_and_sync(state, candidate).await {
                    Ok(plan) => {
                        let _ = core.apply_or_reload().await;
                        send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                    }
                    Err(e) => {
                        send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                let Ok(sched) = serde_json::from_slice::<ScheduleRule>(body) else {
                    return send_json(stream, 400, &json!({"error": "invalid schedule"})).await;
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
                        send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                    }
                    Err(e) => {
                        send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                    return send_json(stream, 400, &json!({"error": "invalid json"})).await;
                };
                let id = val.get("id").and_then(Value::as_str).unwrap_or("");
                let mut candidate = state.data.read().await.clone();
                candidate.schedules.retain(|s| s.id != id);
                match commit_and_sync(state, candidate).await {
                    Ok(plan) => {
                        let _ = core.apply_or_reload().await;
                        send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                    }
                    Err(e) => {
                        send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                        return send_json(stream, 400, &json!({"ok": false, "error": err})).await;
                    }
                }
                match commit_and_sync(state, candidate).await {
                    Ok(plan) => {
                        let _ = core.apply_or_reload().await;
                        send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                    }
                    Err(e) => {
                        send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                        return send_json(stream, 400, &json!({"ok": false, "error": msg})).await;
                    }
                };
                let proxy_changed =
                    candidate.telegram.bot_proxy_section.trim() != tg.bot_proxy_section.trim();
                candidate.telegram = tg;
                let saved_tg = candidate.telegram.clone();
                match commit_and_sync(state, candidate).await {
                    Ok(plan) => {
                        ubus_bridge::sync_telegram_section_to_json(&saved_tg);
                        if proxy_changed {
                            let _ = core.apply_or_reload().await;
                        }
                        tg_bot::set_runtime_override(None);
                        tg_bot::notify_bot_wakeup();
                        send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                    }
                    Err(e) => {
                        send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                    send_json(stream, 400, &json!({ "ok": false, "error": e.to_string() })).await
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
            let live = state.live.read().await.clone();
            let now = crate::store::unix_now_secs();
            let active_backoffs: Vec<Value> = {
                let wd = core.watchdog.lock().await;
                wd.self_heal.active_backoffs_json(now)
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
                        send_json(stream, 400, &json!({ "ok": false, "error": e.to_string() }))
                            .await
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
                        send_json(stream, 400, &json!({ "ok": false, "error": e.to_string() }))
                            .await
                    }
                }
            }
        }
        ("POST", "/api/diagnostics/route-explain")
        | ("GET", "/api/agent/v1/route/explain")
        | ("POST", "/api/conditions/trace") => {
            let res = run_route_trace(state, core, body).await;
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/diagnostics/dns-speed-test")
        | ("POST", "/api/diagnostics/dns-bench")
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
            let ms = core.probe_single_node_rtt(tag).await;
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
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
        ("POST", "/api/diagnostics/fuzzer") | ("POST", "/api/diagnostics/desync-fuzzer") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let target = val
                .get("target")
                .or_else(|| val.get("domain"))
                .and_then(Value::as_str)
                .unwrap_or("www.youtube.com");
            let res = diagnostics::run_desync_fuzzer(target).await;
            send_json(stream, 200, &fuzzer_response(&res)).await
        }
        ("POST", "/api/diagnostics/sni-scan") | ("POST", "/api/diagnostics/sni-scanner") => {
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
                serde_json::from_slice::<Vec<transaction::SectionMove>>(body)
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
        ("GET", "/api/diagnostics/bugreport") | ("GET", "/api/diagnostics/bug-report") => {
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
                    send_json(stream, 200, &json!({"ok": true})).await
                }
                Err(e) => {
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                }
            }
        }
        ("POST", "/api/diagnostics/known-good/rollback") | ("POST", "/api/lkg/rollback") => {
            match diagnostics::apply_quick_fix(state, core, "rollback_known_good").await {
                Ok(msg) => {
                    let cur = state.data.read().await.clone();
                    ubus_bridge::sync_from_store_to_json_and_cache(&cur);
                    send_json(stream, 200, &json!({"ok": true, "message": msg})).await
                }
                Err(e) => {
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                }
            }
        }
        ("GET", "/api/updates/check")
        | ("GET", "/api/components/status")
        | ("GET", "/api/releases") => {
            let info = Box::pin(core.check_updates()).await;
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
            let component = val
                .get("component")
                .or_else(|| val.get("id"))
                .and_then(Value::as_str)
                .unwrap_or("tachyon-core");
            let action = val
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("update");
            let variant = val.get("variant").and_then(Value::as_str);
            let res = Box::pin(core.component_action(component, action, variant)).await;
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
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                }
            }
        }
        ("GET", "/api/backup") => {
            let cur_secs = ubus_bridge::get_json_sections_snapshot();
            let scope = if query.contains("scope=routes") {
                "routes"
            } else {
                "full"
            };
            let prof = snapshots::build_active_profile(state, &cur_secs, "backup", scope).await;
            send_json(stream, 200, &json!(prof)).await
        }
        ("POST", "/api/restore") => {
            let cur_secs = ubus_bridge::get_json_sections_snapshot();
            let _ = snapshots::snapshot_save(state, &cur_secs, "pre-restore").await;

            if let Ok(prof) = serde_json::from_slice::<snapshots::TachyonProfileV1>(body)
                && prof.format == snapshots::PROFILE_FORMAT
            {
                let mut candidate = *prof.store_data;
                if !prof.config_sections.is_empty() {
                    candidate.import_from_json_sections(&prof.config_sections);
                    ubus_bridge::set_json_sections_snapshot(prof.config_sections);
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
                        send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                    }
                };
            }

            let Ok(candidate) = serde_json::from_slice::<RouterStoreData>(body) else {
                return send_json(stream, 400, &json!({"error": "invalid backup JSON"})).await;
            };
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    let _ = core.apply_or_reload().await;
                    send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                }
                Err(e) => {
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
            let cur_secs = ubus_bridge::get_json_sections_snapshot();
            let res = snapshots::snapshot_save(state, &cur_secs, name).await;
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/snapshots/diff") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let file_arg = val.get("file").and_then(Value::as_str).unwrap_or("");
            let cur_secs = ubus_bridge::get_json_sections_snapshot();
            let res = snapshots::snapshot_diff(state, &cur_secs, file_arg).await;
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/snapshots/restore") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let file_arg = val.get("file").and_then(Value::as_str).unwrap_or("");
            match snapshots::snapshot_restore(state, file_arg).await {
                Ok((prof, restored_secs)) => {
                    ubus_bridge::set_json_sections_snapshot(restored_secs);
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
            let cur_secs = ubus_bridge::get_json_sections_snapshot();
            let res = snapshots::snapshot_export(state, &cur_secs, effective_target).await;
            send_json(stream, 200, &res).await
        }
        ("POST", "/api/snapshots/import") => {
            let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
            let spec = val
                .get("spec")
                .or_else(|| val.get("code"))
                .and_then(Value::as_str);
            let preserve_subscriptions = val.get("preserve_subscriptions").and_then(Value::as_bool);
            let cur_secs = ubus_bridge::get_json_sections_snapshot();
            match snapshots::snapshot_import_with_options(
                state,
                &cur_secs,
                spec,
                preserve_subscriptions,
            )
            .await
            {
                snapshots::ImportOutcome::ResponseOnly(v) => send_json(stream, 200, &v).await,
                snapshots::ImportOutcome::AppliedState {
                    response,
                    new_sections,
                } => {
                    ubus_bridge::set_json_sections_snapshot(new_sections);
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
            let cur_secs = ubus_bridge::get_json_sections_snapshot();
            match snapshots::import_client_transfer_ticket(state, &cur_secs, raw_ticket).await {
                snapshots::ImportOutcome::ResponseOnly(v) => send_json(stream, 200, &v).await,
                snapshots::ImportOutcome::AppliedState {
                    response,
                    new_sections,
                } => {
                    ubus_bridge::set_json_sections_snapshot(new_sections);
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
                    return send_json(stream, 500, &json!({"ok": false, "error": e.to_string()}))
                        .await;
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
            let cur_secs = ubus_bridge::get_json_sections_snapshot();
            match snapshots::reset_settings_to_defaults(state, &cur_secs).await {
                Ok((resp, default_secs)) => {
                    ubus_bridge::set_json_sections_snapshot(default_secs);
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
                return send_json(stream, 400, &json!({"error": "invalid json"})).await;
            };
            let mac = val.get("mac").and_then(Value::as_str).unwrap_or("");
            let iface = val
                .get("interface")
                .and_then(Value::as_str)
                .unwrap_or("br-lan");
            match core.send_wake_on_lan(mac, iface).await {
                Ok(()) => send_json(stream, 200, &json!({"ok": true})).await,
                Err(e) => {
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                }
            }
        }
        ("POST", "/api/devices/limit") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_json(stream, 400, &json!({"error": "invalid json"})).await;
            };
            let ip = val.get("ip").and_then(Value::as_str).unwrap_or("");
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
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                }
            }
        }
        ("POST", "/api/devices/meta") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_json(stream, 400, &json!({"error": "invalid json"})).await;
            };
            let ip = val
                .get("ip")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if ip.is_empty() {
                return send_json(stream, 400, &json!({"error": "missing ip"})).await;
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
                Ok(plan) => send_json(stream, 200, &json!({"ok": true, "plan": plan})).await,
                Err(e) => {
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                return send_json(stream, 400, &json!({"ok": false, "error": "invalid json"}))
                    .await;
            };
            let ip = val
                .get("ip")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if ip.parse::<std::net::IpAddr>().is_err() {
                return send_json(stream, 400, &json!({"ok": false, "error": "invalid ip"})).await;
            }
            let raw_profile = val
                .get("profile")
                .or_else(|| val.get("qos_profile"))
                .and_then(Value::as_str)
                .unwrap_or("normal");
            let profile = match validate_qos_profile(raw_profile) {
                Ok(p) => p,
                Err(e) => {
                    return send_json(stream, 400, &json!({"ok": false, "error": e})).await;
                }
            };
            let raw_duration = val
                .get("duration_minutes")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let duration_mins = match parse_qos_duration_minutes(profile, raw_duration) {
                Ok(m) => m,
                Err(e) => {
                    return send_json(stream, 400, &json!({"ok": false, "error": e})).await;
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
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                }
            }
        }
        ("POST", "/api/ui/prefs") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_json(stream, 400, &json!({"error": "invalid json"})).await;
            };
            let mut candidate = state.data.read().await.clone();
            if let Some(mode) = val.get("ui_mode").and_then(Value::as_str) {
                candidate.settings.ui_mode = crate::store::normalize_ui_mode(mode);
            }
            if let Some(pos) = val.get("sidebar_pos").and_then(Value::as_str)
                && (pos == "left" || pos == "top" || pos == "right")
            {
                candidate.settings.sidebar_pos = pos.to_string();
            }
            if let Some(acc) = val
                .get("accent_theme")
                .or_else(|| val.get("theme_accent"))
                .and_then(Value::as_str)
            {
                candidate.settings.accent_theme = acc.trim().to_string();
            }
            let ui_mode = candidate.settings.ui_mode.clone();
            match commit_and_sync(state, candidate).await {
                Ok(_) => send_json(stream, 200, &json!({"ok": true, "ui_mode": ui_mode})).await,
                Err(e) => {
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                    return send_json(stream, 400, &json!({"error": "invalid json"})).await;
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
                    Ok(plan) => send_json(stream, 200, &json!({"ok": true, "plan": plan})).await,
                    Err(e) => {
                        send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
                    }
                }
            }
        }
        ("POST", "/api/devices/assign") => {
            let Ok(val) = serde_json::from_slice::<Value>(body) else {
                return send_json(stream, 400, &json!({"error": "invalid json"})).await;
            };
            let ip = val
                .get("ip")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let target_type = val
                .get("target_type")
                .and_then(Value::as_str)
                .unwrap_or("section");
            let target_id = val.get("target_id").and_then(Value::as_str).unwrap_or("");
            let mut candidate = state.data.read().await.clone();
            #[cfg(feature = "parental")]
            if target_type == "profile" {
                for p in &mut candidate.profiles {
                    p.device_ips.retain(|x| x != &ip);
                    if p.id == target_id && !ip.is_empty() {
                        p.device_ips.push(ip.clone());
                    }
                }
            } else {
                for s in &mut candidate.sections {
                    s.fully_routed_ips.retain(|x| x != &ip);
                    if s.id == target_id && !ip.is_empty() {
                        s.fully_routed_ips.push(ip.clone());
                    }
                }
            }
            #[cfg(not(feature = "parental"))]
            if target_type != "profile" {
                for s in &mut candidate.sections {
                    s.fully_routed_ips.retain(|x| x != &ip);
                    if s.id == target_id && !ip.is_empty() {
                        s.fully_routed_ips.push(ip.clone());
                    }
                }
            }
            match commit_and_sync(state, candidate).await {
                Ok(plan) => {
                    let _ = core.apply_or_reload().await;
                    send_json(stream, 200, &json!({"ok": true, "plan": plan})).await
                }
                Err(e) => {
                    send_json(stream, 400, &json!({"ok": false, "error": e.to_string()})).await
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
                            serde_json::to_value(&stats).unwrap_or_else(|_| json!({ "ok": false }));
                        send_json(stream, 200, &body).await
                    }
                    Err(e) => {
                        send_json(stream, 400, &json!({ "ok": false, "error": e.to_string() }))
                            .await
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
                Ok(()) => send_json(stream, 200, &json!({ "ok": true })).await,
                Err(e) => {
                    send_json(stream, 500, &json!({ "ok": false, "error": e.to_string() })).await
                }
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
                    send_json(stream, 500, &json!({ "ok": false, "error": e.to_string() })).await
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
            let v = serde_json::to_value(&*d).unwrap_or_else(|_| json!({}));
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
        ("GET", p) if p.starts_with("/api/diagnostics/blackbox/") => {
            let id = p.trim_start_matches("/api/diagnostics/blackbox/");
            match watchdog::read_blackbox(id) {
                Ok(doc) => send_json(stream, 200, &doc).await,
                Err(e) => {
                    send_json(stream, 404, &json!({"ok": false, "error": e.to_string()})).await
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
        _ => send_json(stream, 404, &json!({"error": "not found"})).await,
    }
}

async fn execute_remediation_plan(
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
    let mut all_ok = true;
    for step in steps.into_iter().take(8) {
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
        if risk == "config_change" && !dry_run && !confirm_high_risk {
            all_ok = false;
            results.push(json!({
                "ok": false,
                "fix_id": fix_id,
                "risk_tier": risk,
                "requires_confirmation": true,
                "message": "Требуется подтверждение confirm_high_risk: true для шага изменения конфигурации",
            }));
            continue;
        }
        match Box::pin(diagnostics::apply_quick_fix_verified_with_trigger(
            state, core, &fix_id, dry_run, false, "api",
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
    })
}

fn compute_request_body_end(
    header_end: usize,
    content_len: usize,
    max_bytes: usize,
) -> Option<usize> {
    if content_len > max_bytes {
        return None;
    }
    let body_end = header_end.checked_add(content_len)?;
    (body_end <= max_bytes).then_some(body_end)
}

fn extract_url_host_port(raw: &str) -> Option<&str> {
    let s = raw.trim();
    let rest = s
        .strip_prefix("http://")
        .or_else(|| s.strip_prefix("https://"))
        .unwrap_or(s);
    let host_port = rest.split(['/', '?', '#']).next()?.trim();
    (!host_port.is_empty()).then_some(host_port)
}

fn is_valid_host_header(host: &str) -> bool {
    let t = host.trim();
    !t.is_empty() && !t.contains('/') && !t.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn host_matches_cors(candidate: &str, cors_origins: &[String]) -> bool {
    let cand_trim = candidate.trim();
    let cand_hp = extract_url_host_port(cand_trim);
    cors_origins.iter().any(|allowed| {
        let a = allowed.trim();
        !a.is_empty()
            && (a.eq_ignore_ascii_case(cand_trim)
                || cand_hp.is_some_and(|hp| {
                    extract_url_host_port(a).is_some_and(|ahp| ahp.eq_ignore_ascii_case(hp))
                }))
    })
}

fn is_loopback_peer_ip(peer_ip: &str) -> bool {
    let clean = peer_ip.trim();
    if matches!(clean, "127.0.0.1" | "::1" | "::ffff:127.0.0.1") {
        return true;
    }
    clean.parse::<std::net::IpAddr>().is_ok_and(|ip| match ip {
        std::net::IpAddr::V6(v6) => {
            v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
        std::net::IpAddr::V4(v4) => v4.is_loopback(),
    })
}

fn is_request_origin_allowed_with_forwarded(
    method: &str,
    host_hdr: Option<&str>,
    forwarded_host: Option<&str>,
    origin_hdr: Option<&str>,
    referer_hdr: Option<&str>,
    cors_origins: &[String],
) -> bool {
    if let Some(h) = host_hdr
        && !is_valid_host_header(h)
    {
        return false;
    }
    if !matches!(method, "POST" | "PUT" | "PATCH" | "DELETE") {
        return true;
    }
    let host_trimmed = host_hdr.map(str::trim).filter(|h| !h.is_empty());
    let fwd_trimmed = forwarded_host
        .map(str::trim)
        .filter(|h| !h.is_empty() && is_valid_host_header(h));
    let matches_allowed_host = |candidate: &str| {
        host_trimmed.is_some_and(|h| candidate.eq_ignore_ascii_case(h))
            || fwd_trimmed.is_some_and(|fh| candidate.eq_ignore_ascii_case(fh))
    };
    if let Some(origin) = origin_hdr.map(str::trim).filter(|o| !o.is_empty()) {
        if host_matches_cors(origin, cors_origins) {
            return true;
        }
        if let Some(oh) = extract_url_host_port(origin) {
            return matches_allowed_host(oh);
        }
        return false;
    }
    if let Some(referer) = referer_hdr.map(str::trim).filter(|r| !r.is_empty()) {
        if host_matches_cors(referer, cors_origins) {
            return true;
        }
        if let Some(rh) = extract_url_host_port(referer) {
            return matches_allowed_host(rh);
        }
        return false;
    }
    true
}

#[cfg(test)]
fn is_request_origin_allowed(
    method: &str,
    host_hdr: Option<&str>,
    origin_hdr: Option<&str>,
    referer_hdr: Option<&str>,
    cors_origins: &[String],
) -> bool {
    is_request_origin_allowed_with_forwarded(
        method,
        host_hdr,
        None,
        origin_hdr,
        referer_hdr,
        cors_origins,
    )
}

fn mask_if_non_empty(obj: &mut serde_json::Map<String, Value>, key: &str) {
    if let Some(val) = obj.get_mut(key)
        && let Some(s) = val.as_str()
        && !s.trim().is_empty()
    {
        *val = json!("[REDACTED]");
    }
}

fn redact_store_for_bootstrap(store: &RouterStoreData) -> Value {
    let mut val = serde_json::to_value(store).unwrap_or_else(|_| json!({}));
    if let Some(settings) = val.get_mut("settings").and_then(Value::as_object_mut) {
        settings.remove("admin_pass_hash");
        settings.remove("admin_pass_salt");
        settings.remove("session_secret");
        for secret_key in [
            "clash_api_secret",
            "agent_api_token",
            "ai_doctor_api_key",
            "server_subscription_token",
        ] {
            mask_if_non_empty(settings, secret_key);
        }
    }
    if let Some(tg) = val.get_mut("telegram").and_then(Value::as_object_mut) {
        mask_if_non_empty(tg, "bot_token");
        mask_if_non_empty(tg, "webhook_secret");
        if let Some(routers) = tg.get_mut("managed_routers").and_then(Value::as_array_mut) {
            for router in routers {
                if let Some(r_obj) = router.as_object_mut() {
                    mask_if_non_empty(r_obj, "api_token");
                }
            }
        }
    }
    val
}

fn login_rate_limit_map() -> &'static std::sync::Mutex<std::collections::HashMap<String, (u32, i64)>>
{
    static LOGIN_FAILURES: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, (u32, i64)>>,
    > = std::sync::OnceLock::new();
    LOGIN_FAILURES.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn check_login_rate_limit(
    map: &std::sync::Mutex<std::collections::HashMap<String, (u32, i64)>>,
    peer_ip: &str,
    now: i64,
) -> bool {
    const WINDOW_SECS: i64 = 60;
    const MAX_FAILURES: u32 = 5;
    let Ok(mut guard) = map.lock() else {
        return true;
    };
    let key = peer_ip.trim();
    if let Some(&(count, first_ts)) = guard.get(key) {
        if now.saturating_sub(first_ts) < WINDOW_SECS {
            return count < MAX_FAILURES;
        }
        guard.remove(key);
    }
    true
}

fn record_login_attempt(
    map: &std::sync::Mutex<std::collections::HashMap<String, (u32, i64)>>,
    peer_ip: &str,
    now: i64,
    failed: bool,
) {
    const WINDOW_SECS: i64 = 60;
    const MAX_ENTRIES: usize = 512;
    let Ok(mut guard) = map.lock() else {
        return;
    };
    let key = peer_ip.trim().to_string();
    if !failed {
        guard.remove(&key);
        return;
    }
    guard.retain(|_, &mut (_, ts)| now.saturating_sub(ts) < WINDOW_SECS);
    if guard.len() >= MAX_ENTRIES
        && !guard.contains_key(&key)
        && let Some(oldest_k) = guard
            .iter()
            .min_by_key(|(_, (_, ts))| *ts)
            .map(|(k, _)| k.clone())
    {
        guard.remove(&oldest_k);
    }
    let entry = guard.entry(key).or_insert((0, now));
    if now.saturating_sub(entry.1) >= WINDOW_SECS {
        *entry = (1, now);
    } else {
        entry.0 = entry.0.saturating_add(1);
    }
}

async fn verify_luci_ubus_session(username: &str, password: &str) -> Result<bool, std::io::Error> {
    let payload = json!({
        "username": username,
        "password": password,
    })
    .to_string();
    let mut cmd = tokio::process::Command::new("ubus");
    cmd.args(["call", "session", "login", &payload]);
    let out = tokio::time::timeout(Duration::from_secs(3), cmd.output())
        .await
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "ubus timed out"))??;
    if !out.status.success() {
        return Ok(false);
    }
    let Ok(val) = serde_json::from_slice::<Value>(&out.stdout) else {
        return Ok(false);
    };
    let sid = val
        .get("ubus_rpc_session")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if sid.is_empty() || sid == "00000000000000000000000000000000" {
        return Ok(false);
    }
    let destroy_payload = json!({ "ubus_rpc_session": sid }).to_string();
    let _ = tokio::process::Command::new("ubus")
        .args(["call", "session", "destroy", &destroy_payload])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    Ok(true)
}

async fn verify_panel_credentials(state: &Arc<AppState>, username: &str, password: &str) -> bool {
    if username.trim().is_empty() {
        return false;
    }
    let (mode, expected_user, pass_hash, pass_salt) = {
        let d = state.data.read().await;
        (
            crate::store::effective_panel_auth_mode(&d.settings.panel_auth_mode),
            d.settings.admin_user.clone(),
            d.settings.admin_pass_hash.clone(),
            d.settings.admin_pass_salt.clone(),
        )
    };
    if mode == "luci" && !crate::platform::is_entware() {
        match verify_luci_ubus_session(username.trim(), password).await {
            Ok(matched) => return matched,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // Non-OpenWrt dev/test environment without `ubus`: use stored admin credentials.
            }
            Err(_) => return false,
        }
    }
    if pass_hash.trim().is_empty() || pass_salt.trim().is_empty() {
        return false;
    }
    crypto_gen::constant_time_eq(username.trim(), &expected_user)
        && crypto_gen::verify_password(password, &pass_salt, &pass_hash)
}

async fn handle_auth_status(
    stream: &mut TcpStream,
    state: &Arc<AppState>,
    token: &str,
    local_ipc_hdr: &str,
    peer_ip: &str,
    local_ip: Option<std::net::IpAddr>,
) -> anyhow::Result<()> {
    let authed = is_authenticated(state, token, local_ipc_hdr, peer_ip, local_ip).await;
    let (auth_enabled, auth_mode, stored_admin) = {
        let d = state.data.read().await;
        (
            d.settings.panel_auth_enabled,
            crate::store::effective_panel_auth_mode(&d.settings.panel_auth_mode),
            d.settings.admin_user.clone(),
        )
    };
    let username = if authed {
        let from_session = if !token.is_empty() {
            state.session_users.read().await.get(token).cloned()
        } else {
            None
        };
        Some(from_session.unwrap_or_else(|| {
            if auth_mode == "custom" {
                stored_admin
            } else {
                "root".to_string()
            }
        }))
    } else {
        None
    };
    send_json(
        stream,
        200,
        &json!({
            "ok": true,
            "authenticated": authed,
            "auth_enabled": auth_enabled,
            "auth_mode": auth_mode,
            "username": username,
        }),
    )
    .await
}

async fn handle_logout(
    stream: &mut TcpStream,
    state: &Arc<AppState>,
    token: &str,
) -> anyhow::Result<()> {
    if !token.is_empty() {
        state.sessions.write().await.remove(token);
        state.session_users.write().await.remove(token);
        state.persist_sessions().await;
    }
    let body_bytes = serde_json::to_vec(&json!({"ok": true}))?;
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nSet-Cookie: tachyon_session=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body_bytes.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(&body_bytes).await?;
    Ok(())
}

async fn handle_update_credentials(
    stream: &mut TcpStream,
    state: &Arc<AppState>,
    token: &str,
    body: &[u8],
) -> anyhow::Result<()> {
    let Ok(val) = serde_json::from_slice::<Value>(body) else {
        return send_json(stream, 400, &json!({"ok": false, "error": "invalid json"})).await;
    };
    let requested_mode = val
        .get("mode")
        .or_else(|| val.get("auth_mode"))
        .and_then(Value::as_str)
        .map(crate::store::normalize_panel_auth_mode);
    let requested_enabled = val.get("auth_enabled").and_then(Value::as_bool);
    let requested_user = val
        .get("username")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let requested_new_pass = val
        .get("new_password")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());

    let (cur_enabled, cur_mode, stored_user) = {
        let d = state.data.read().await;
        (
            d.settings.panel_auth_enabled,
            crate::store::effective_panel_auth_mode(&d.settings.panel_auth_mode),
            d.settings.admin_user.clone(),
        )
    };
    let cur_login_user = if cur_mode == "custom" {
        stored_user.clone()
    } else {
        state
            .session_users
            .read()
            .await
            .get(token)
            .cloned()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "root".to_string())
    };

    let disables_auth = cur_enabled && requested_enabled == Some(false);
    let switches_mode = requested_mode.as_ref().is_some_and(|m| *m != cur_mode);
    let changes_creds = requested_user.is_some() || requested_new_pass.is_some();
    if cur_enabled && (disables_auth || switches_mode || changes_creds) {
        let Some(cur_pw) = val.get("current_password").and_then(Value::as_str) else {
            return send_json(
                stream,
                403,
                &json!({"ok": false, "error": "Current password is required"}),
            )
            .await;
        };
        if !verify_panel_credentials(state, &cur_login_user, cur_pw).await {
            return send_json(
                stream,
                403,
                &json!({"ok": false, "error": "Invalid current password"}),
            )
            .await;
        }
    }

    if crate::platform::is_entware() && requested_mode.as_deref() == Some("luci") {
        return send_json(
            stream,
            400,
            &json!({"ok": false, "error": "LuCI authentication is not available on Entware"}),
        )
        .await;
    }

    let target_mode = requested_mode.unwrap_or(cur_mode.clone());
    if target_mode == "custom" {
        if let Some(ref u) = requested_user
            && (u.len() > 64 || u.chars().any(char::is_control))
        {
            return send_json(
                stream,
                400,
                &json!({"ok": false, "error": "Invalid username"}),
            )
            .await;
        }
        if let Some(pw) = requested_new_pass
            && (pw.trim().is_empty() || pw.chars().count() < 4)
        {
            return send_json(
                stream,
                400,
                &json!({"ok": false, "error": "Password must be at least 4 characters"}),
            )
            .await;
        }
        let empty_stored_hash = state
            .data
            .read()
            .await
            .settings
            .admin_pass_hash
            .trim()
            .is_empty();
        if (cur_mode != "custom" && (requested_user.is_none() || requested_new_pass.is_none()))
            || (empty_stored_hash && requested_new_pass.is_none())
        {
            return send_json(
                stream,
                400,
                &json!({"ok": false, "error": "Username and password are required for custom mode"}),
            )
            .await;
        }
    }

    let (eff_enabled, eff_mode, eff_user) = {
        let mut d = state.data.write().await;
        if target_mode == "custom" {
            if let Some(u) = requested_user {
                d.settings.admin_user = u;
            }
            if let Some(pw) = requested_new_pass {
                let salt = crypto_gen::generate_hex(8);
                let hash = crypto_gen::hash_password(pw, &salt);
                d.settings.admin_pass_salt = salt;
                d.settings.admin_pass_hash = hash;
            }
        }
        d.settings.panel_auth_mode = target_mode.clone();
        if let Some(en) = requested_enabled {
            d.settings.panel_auth_enabled = en;
        }
        (
            d.settings.panel_auth_enabled,
            d.settings.panel_auth_mode.clone(),
            if d.settings.panel_auth_mode == "custom" {
                d.settings.admin_user.clone()
            } else {
                cur_login_user.clone()
            },
        )
    };
    state.save().await?;

    {
        let mut sessions = state.sessions.write().await;
        sessions.retain(|k, _| !token.is_empty() && k == token);
    }
    {
        let mut users = state.session_users.write().await;
        users.retain(|k, _| !token.is_empty() && k == token);
        if !token.is_empty() {
            users.insert(token.to_string(), eff_user.clone());
        }
    }
    state.persist_sessions().await;

    send_json(
        stream,
        200,
        &json!({
            "ok": true,
            "auth_enabled": eff_enabled,
            "auth_mode": eff_mode,
            "username": eff_user,
        }),
    )
    .await
}

async fn handle_login(
    stream: &mut TcpStream,
    state: &Arc<AppState>,
    body: &[u8],
    peer_ip: &str,
) -> anyhow::Result<()> {
    let now = unix_now_secs();
    if !check_login_rate_limit(login_rate_limit_map(), peer_ip, now) {
        return send_json(stream, 429, &json!({"error": "too many login attempts"})).await;
    }
    let Ok(val) = serde_json::from_slice::<Value>(body) else {
        return send_json(stream, 400, &json!({"error": "invalid json"})).await;
    };
    let user = val
        .get("username")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let pass = val.get("password").and_then(Value::as_str).unwrap_or("");

    let session_ttl = {
        let d = state.data.read().await;
        if d.settings.session_ttl_secs > 0 {
            d.settings.session_ttl_secs as i64
        } else {
            SESSION_TTL_SECS
        }
    };

    if !verify_panel_credentials(state, user, pass).await {
        record_login_attempt(login_rate_limit_map(), peer_ip, now, true);
        state
            .live
            .write()
            .await
            .record_honeypot_hit(peer_ip, "/api/login", "failed_auth");
        return send_json(stream, 401, &json!({"error": "invalid credentials"})).await;
    }
    record_login_attempt(login_rate_limit_map(), peer_ip, now, false);

    let token = crypto_gen::generate_alnum(40);
    {
        // Canonical lock order (`sessions` -> `session_users`) prevents AB-BA deadlocks under concurrent logins.
        let mut sessions = state.sessions.write().await;
        sessions.retain(|_, exp| *exp > now);
        if sessions.len() >= MAX_SESSIONS
            && let Some(oldest) = sessions
                .iter()
                .min_by_key(|(_, exp)| *exp)
                .map(|(k, _)| k.clone())
        {
            sessions.remove(&oldest);
        }
        sessions.insert(token.clone(), now + session_ttl);
        let mut users = state.session_users.write().await;
        users.retain(|k, _| sessions.contains_key(k));
        users.insert(token.clone(), user.to_string());
    }
    state.persist_sessions().await;

    let body_bytes = serde_json::to_vec(&json!({"ok": true, "token": token}))?;
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nSet-Cookie: tachyon_session={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={session_ttl}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body_bytes.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(&body_bytes).await?;
    Ok(())
}

fn parse_peer_ip(ip: &str) -> Option<std::net::IpAddr> {
    let trimmed = ip.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(sa) = trimmed.parse::<std::net::SocketAddr>() {
        return Some(sa.ip());
    }
    let no_brackets = trimmed
        .strip_prefix('[')
        .and_then(|s| s.split(']').next())
        .unwrap_or(trimmed);
    let no_zone = no_brackets.split('%').next().unwrap_or(no_brackets);
    no_zone.parse::<std::net::IpAddr>().ok()
}

fn is_cgnat_v4(v4: std::net::Ipv4Addr) -> bool {
    (u32::from(v4) & 0xffc0_0000) == 0x6440_0000
}

fn is_tailscale_ula_v6(v6: std::net::Ipv6Addr) -> bool {
    let seg = v6.segments();
    seg[0] == 0xfd7a && seg[1] == 0x115c && seg[2] == 0xa1e0
}

fn is_tailscale_ip_addr(addr: std::net::IpAddr) -> bool {
    match addr {
        std::net::IpAddr::V4(v4) => is_cgnat_v4(v4),
        std::net::IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_cgnat_v4(v4);
            }
            is_tailscale_ula_v6(v6)
        }
    }
}

fn is_trusted_lan_addr(addr: std::net::IpAddr) -> bool {
    let check_v4 =
        |v4: std::net::Ipv4Addr| v4.is_loopback() || v4.is_private() || v4.is_link_local();
    match addr {
        std::net::IpAddr::V4(v4) => check_v4(v4),
        std::net::IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return check_v4(v4);
            }
            if v6.is_loopback() {
                return true;
            }
            let seg0 = v6.segments()[0];
            // RFC 4193 ULA (fc00::/7) and RFC 4291 link-local unicast (fe80::/10)
            (seg0 & 0xfe00) == 0xfc00 || (seg0 & 0xffc0) == 0xfe80
        }
    }
}

#[cfg(feature = "parental")]
fn normalize_ip_addr(addr: std::net::IpAddr) -> std::net::IpAddr {
    match addr {
        std::net::IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .map(std::net::IpAddr::V4)
            .unwrap_or(std::net::IpAddr::V6(v6)),
        other => other,
    }
}

#[cfg(feature = "parental")]
fn is_guest_zero_trust_mode(gm: &crate::store::GuestModeConfig) -> bool {
    matches!(
        gm.mode.trim().to_ascii_lowercase().as_str(),
        "inverted" | "all"
    )
}

#[cfg(feature = "parental")]
fn peer_matches_device_list(
    list: &[String],
    peer_addr: Option<std::net::IpAddr>,
    peer_mac: Option<&str>,
) -> bool {
    let mac_lower = peer_mac.and_then(crate::store::normalize_lladdr);
    let norm_peer = peer_addr.map(normalize_ip_addr);
    let peer_ip_str = norm_peer.map(|ip| ip.to_string());

    for raw in list {
        let entry = raw.trim();
        if entry.is_empty() {
            continue;
        }
        if let Some(entry_mac) = crate::store::normalize_lladdr(entry) {
            if mac_lower.as_deref() == Some(entry_mac.as_str()) {
                return true;
            }
        } else if entry.contains('/') {
            if let Some(ref ip_s) = peer_ip_str
                && crate::store::ip_in_cidr(ip_s, entry)
            {
                return true;
            }
        } else if let Ok(entry_ip) = entry.parse::<std::net::IpAddr>()
            && norm_peer == Some(normalize_ip_addr(entry_ip))
        {
            return true;
        }
    }
    false
}

#[cfg(feature = "server-inbounds")]
fn is_router_sub_authorized(sub_tok: &str, configured_token: &str) -> bool {
    !configured_token.is_empty() && crypto_gen::constant_time_eq(sub_tok, configured_token)
}

fn is_safe_clash_connection_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !id.contains("..")
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '@' | '-'))
}

#[cfg(feature = "parental")]
fn is_peer_blocked_by_guest_mode(
    gm: &crate::store::GuestModeConfig,
    peer_ip: &str,
    peer_mac: Option<&str>,
    tailscale_enabled: bool,
) -> bool {
    if !gm.enabled || !gm.block_router_admin {
        return false;
    }
    if peer_ip.trim().eq_ignore_ascii_case("localhost") {
        return false;
    }
    let peer_addr = parse_peer_ip(peer_ip).map(normalize_ip_addr);
    if peer_addr.is_some_and(|ip| ip.is_loopback()) {
        return false;
    }
    if is_guest_zero_trust_mode(gm) {
        if !gm.trusted_devices.iter().any(|s| !s.trim().is_empty()) {
            return false;
        }
        if tailscale_enabled && peer_addr.is_some_and(is_tailscale_ip_addr) {
            return false;
        }
        !peer_matches_device_list(&gm.trusted_devices, peer_addr, peer_mac)
    } else {
        peer_matches_device_list(&gm.guest_devices, peer_addr, peer_mac)
    }
}

#[cfg(feature = "parental")]
fn resolve_peer_mac_from_tables(
    peer_ip: &str,
    arp_raw: &str,
    leases_raw: &str,
    device_registry: &std::collections::HashMap<String, crate::store::DeviceMeta>,
) -> Option<String> {
    let target_ip = parse_peer_ip(peer_ip).map(normalize_ip_addr)?;

    for line in arp_raw.lines().skip(1) {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 4
            && parts[2] != "0x0"
            && let Some(mac) = crate::store::normalize_lladdr(parts[3])
            && mac != "00:00:00:00:00:00"
            && parse_peer_ip(parts[0]).map(normalize_ip_addr) == Some(target_ip)
        {
            return Some(mac);
        }
    }

    for line in leases_raw.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 3
            && let Some(mac) = crate::store::normalize_lladdr(parts[1])
            && parse_peer_ip(parts[2]).map(normalize_ip_addr) == Some(target_ip)
        {
            return Some(mac);
        }
    }

    for (key_ip, meta) in device_registry {
        let Some(mac) = crate::store::normalize_lladdr(&meta.mac) else {
            continue;
        };
        let matches = parse_peer_ip(key_ip).map(normalize_ip_addr) == Some(target_ip)
            || parse_peer_ip(&meta.ip).map(normalize_ip_addr) == Some(target_ip);
        if matches {
            return Some(mac);
        }
    }

    None
}

#[cfg(feature = "parental")]
async fn resolve_peer_mac_if_needed(
    peer_ip: &str,
    list: &[String],
    device_registry: &std::collections::HashMap<String, crate::store::DeviceMeta>,
) -> Option<String> {
    if !list.iter().any(|x| crate::store::is_mac_address(x.trim())) {
        return None;
    }

    let arp_raw = tokio::fs::read_to_string("/proc/net/arp")
        .await
        .unwrap_or_default();
    let leases_raw = tokio::fs::read_to_string("/tmp/dhcp.leases")
        .await
        .unwrap_or_default();
    if let Some(mac) = resolve_peer_mac_from_tables(peer_ip, &arp_raw, &leases_raw, device_registry)
    {
        return Some(mac);
    }

    #[cfg(target_os = "linux")]
    if let Some(std::net::IpAddr::V6(v6)) = parse_peer_ip(peer_ip).map(normalize_ip_addr)
        && let Ok(Ok(out)) = tokio::time::timeout(
            Duration::from_millis(400),
            crate::net_stack::tokio_ip_command()
                .args(["-6", "neigh", "show", &v6.to_string()])
                .output(),
        )
        .await
        && out.status.success()
    {
        let stdout = String::from_utf8_lossy(&out.stdout);
        for line in stdout.lines() {
            let tokens: Vec<&str> = line.split_whitespace().collect();
            for win in tokens.windows(2) {
                if win[0] == "lladdr"
                    && let Some(mac) = crate::store::normalize_lladdr(win[1])
                {
                    return Some(mac);
                }
            }
        }
    }

    None
}

#[cfg(test)]
fn is_trusted_lan_ip(ip: &str) -> bool {
    let trimmed = ip.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.eq_ignore_ascii_case("localhost") {
        return true;
    }
    parse_peer_ip(trimmed).is_some_and(is_trusted_lan_addr)
}

fn net_iface_is_up(iface: &str) -> bool {
    let clean = iface.trim();
    if clean.is_empty() || clean.contains('/') || clean == "." || clean == ".." {
        return false;
    }
    let flags_path = format!("/sys/class/net/{clean}/flags");
    if let Ok(raw_flags) = std::fs::read_to_string(&flags_path)
        && let Ok(val) = u32::from_str_radix(raw_flags.trim().trim_start_matches("0x"), 16)
    {
        return (val & 0x1) != 0;
    }
    let oper_path = format!("/sys/class/net/{clean}/operstate");
    if let Ok(oper) = std::fs::read_to_string(&oper_path) {
        return !oper.trim().eq_ignore_ascii_case("down");
    }
    false
}

fn has_active_tailscale_interface(store: &crate::store::RouterStoreData) -> bool {
    if let Ok(entries) = std::fs::read_dir("/sys/class/net") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.to_ascii_lowercase().starts_with("tailscale") && net_iface_is_up(&name) {
                return true;
            }
        }
    }
    let check_custom = |enabled: bool, sys_iface: bool, raw_name: &str| {
        enabled && sys_iface && !raw_name.trim().is_empty() && net_iface_is_up(raw_name.trim())
    };
    #[cfg(feature = "server-inbounds")]
    let has_server_ts = store.servers.iter().any(|s| {
        check_custom(
            s.enabled && s.is_embedded_tailscale(),
            s.tailscale_system_interface,
            &s.tailscale_system_interface_name,
        )
    });
    #[cfg(not(feature = "server-inbounds"))]
    let has_server_ts = false;
    has_server_ts
        || store.sections.iter().any(|s| {
            check_custom(
                s.enabled && s.is_embedded_tailscale(),
                s.tailscale_system_interface,
                &s.tailscale_system_interface_name,
            )
        })
        || store.outbound_sources.iter().any(|s| {
            check_custom(
                s.enabled && s.is_embedded_tailscale(),
                s.tailscale_system_interface,
                &s.tailscale_system_interface_name,
            )
        })
}

fn has_tailscale_firewall_zone_in(firewall_cfg: Option<&str>) -> bool {
    let Some(raw) = firewall_cfg else {
        return false;
    };
    let mut in_zone = false;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("config ") {
            let sec_type = rest.split_whitespace().next().unwrap_or("");
            in_zone = sec_type == "zone";
            continue;
        }
        if !in_zone {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        let mentions_ts = |val: &str| {
            val.split(['\'', '"', ' ', '\t'])
                .filter(|tok| !tok.is_empty())
                .any(|tok| tok == "tailscale" || tok.starts_with("tailscale"))
        };
        if (lower.starts_with("option name")
            || lower.starts_with("list network")
            || lower.starts_with("list device"))
            && mentions_ts(&lower)
        {
            return true;
        }
    }
    false
}

fn has_tailscale_firewall_zone() -> bool {
    if crate::platform::is_entware() {
        return false;
    }
    let raw = std::fs::read_to_string("/etc/config/firewall").ok();
    has_tailscale_firewall_zone_in(raw.as_deref())
}

fn is_tailscale_peer_trusted(
    peer_addr: std::net::IpAddr,
    local_ip: Option<std::net::IpAddr>,
    mode: &str,
    active_ts_iface: bool,
    ts_store_enabled: bool,
    ts_firewall_zone: bool,
) -> bool {
    if !is_tailscale_ip_addr(peer_addr) {
        return false;
    }
    match crate::store::normalize_auto_mode(mode).as_str() {
        "0" => false,
        "1" => true,
        _ => {
            if !(active_ts_iface || ts_store_enabled || ts_firewall_zone) {
                return false;
            }
            local_ip.is_none_or(|lip| is_tailscale_ip_addr(lip) || is_trusted_lan_addr(lip))
        }
    }
}

async fn is_authenticated(
    state: &Arc<AppState>,
    token: &str,
    local_ipc_hdr: &str,
    peer_ip: &str,
    local_ip: Option<std::net::IpAddr>,
) -> bool {
    if !local_ipc_hdr.is_empty()
        && !state.local_ipc_token.is_empty()
        && crypto_gen::constant_time_eq(local_ipc_hdr, &state.local_ipc_token)
    {
        return true;
    }
    let (panel_auth_enabled, ts_mode, active_ts_iface, ts_store_enabled, agent_tok) = {
        let d = state.data.read().await;
        (
            d.settings.panel_auth_enabled,
            crate::store::normalize_auto_mode(&d.settings.tailscale_web_access),
            has_active_tailscale_interface(&d),
            crate::net_stack::is_tailscale_enabled(&d),
            d.settings.agent_api_token.clone(),
        )
    };
    if !token.is_empty() {
        let now = unix_now_secs();
        let valid_session = {
            let sessions = state.sessions.read().await;
            sessions.get(token).is_some_and(|&exp| exp > now)
        };
        if valid_session {
            return true;
        }
        if !agent_tok.is_empty() && crypto_gen::constant_time_eq(token, &agent_tok) {
            return true;
        }
    }
    if !panel_auth_enabled {
        if let Some(peer_addr) = parse_peer_ip(peer_ip) {
            if is_tailscale_ip_addr(peer_addr) {
                let ts_zone = has_tailscale_firewall_zone();
                if is_tailscale_peer_trusted(
                    peer_addr,
                    local_ip,
                    &ts_mode,
                    active_ts_iface,
                    ts_store_enabled,
                    ts_zone,
                ) {
                    return true;
                }
            } else if is_trusted_lan_addr(peer_addr) {
                return true;
            }
        } else if peer_ip.trim().eq_ignore_ascii_case("localhost") {
            return true;
        }
    }
    false
}

fn extract_token(head: &str) -> &str {
    if let Some(auth) = parse_header(head, "authorization")
        && let Some(tok) = auth.strip_prefix("Bearer ")
    {
        return tok.trim();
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

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4)
}

fn decode_chunked_body(raw: &[u8], max_bytes: usize) -> Result<Option<Vec<u8>>, &'static str> {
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

async fn read_chunked_request_body(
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

fn parse_request_line(head: &str) -> (&str, &str, &str) {
    let first_line = head.lines().next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let uri = parts.next().unwrap_or("/");
    let (path, query) = uri.split_once('?').unwrap_or((uri, ""));
    (method, path, query)
}

fn parse_header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    for line in head.lines().skip(1) {
        if let Some((hdr_name, hdr_val)) = line.split_once(':')
            && hdr_name.eq_ignore_ascii_case(name)
        {
            return Some(hdr_val.trim());
        }
    }
    None
}

async fn send_json(stream: &mut TcpStream, status: u16, val: &Value) -> anyhow::Result<()> {
    let body = serde_json::to_vec(val)?;
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        413 => "Payload Too Large",
        _ => "Internal Server Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(&body).await?;
    Ok(())
}

#[cfg(feature = "parental")]
async fn send_html_forbidden(stream: &mut TcpStream, lang: &str) -> anyhow::Result<()> {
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

async fn send_redirect(stream: &mut TcpStream, location: &str) -> anyhow::Result<()> {
    let head = format!(
        "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nCache-Control: no-store, no-cache, must-revalidate\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).await?;
    Ok(())
}

async fn send_html(stream: &mut TcpStream, html: &str) -> anyhow::Result<()> {
    let bytes = html.as_bytes();
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store, no-cache, must-revalidate\r\nConnection: close\r\n\r\n",
        bytes.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(bytes).await?;
    Ok(())
}

#[cfg(feature = "server-inbounds")]
async fn send_plain(stream: &mut TcpStream, text: &str) -> anyhow::Result<()> {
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
fn router_sub_fail_window() -> &'static std::sync::Mutex<(u64, u32)> {
    static WIN: std::sync::OnceLock<std::sync::Mutex<(u64, u32)>> = std::sync::OnceLock::new();
    WIN.get_or_init(|| std::sync::Mutex::new((0, 0)))
}

#[cfg(feature = "server-inbounds")]
fn is_router_sub_rate_limited() -> bool {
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
fn record_router_sub_auth_failure() {
    let now = crate::store::unix_now_secs().max(0) as u64;
    if let Ok(mut guard) = router_sub_fail_window().lock() {
        if now.saturating_sub(guard.0) >= 60 {
            *guard = (now, 1);
        } else {
            guard.1 = guard.1.saturating_add(1);
        }
    }
}

async fn send_empty_cors(stream: &mut TcpStream, cors_origin: Option<&str>) -> anyhow::Result<()> {
    let safe_origin: String = cors_origin
        .unwrap_or("")
        .chars()
        .filter(|c| *c != '\r' && *c != '\n')
        .collect();
    let cors_hdr = if safe_origin.is_empty() {
        String::new()
    } else {
        format!("Access-Control-Allow-Origin: {safe_origin}\r\nVary: Origin\r\n")
    };
    let head = format!(
        "HTTP/1.1 204 No Content\r\n{cors_hdr}Access-Control-Allow-Methods: GET, POST, PUT, DELETE, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type, Authorization\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).await?;
    Ok(())
}

fn format_response_head(status: u16, reason: &str, content_type: &str, body_len: usize) -> String {
    if matches!(status, 204 | 304) {
        return format!(
            "HTTP/1.1 {status} {reason}\r\nCache-Control: no-store, no-cache, must-revalidate\r\nConnection: close\r\n\r\n"
        );
    }
    format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {body_len}\r\nCache-Control: no-store, no-cache, must-revalidate\r\nConnection: close\r\n\r\n"
    )
}

async fn send_yaml_attachment(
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

async fn send_bytes(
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

async fn send_not_modified(stream: &mut TcpStream, etag: &str) -> anyhow::Result<()> {
    let head = format!(
        "HTTP/1.1 304 Not Modified\r\nETag: {etag}\r\nCache-Control: public, max-age=31536000, immutable\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).await?;
    Ok(())
}

async fn send_cached_bytes(
    stream: &mut TcpStream,
    content_type: &str,
    bytes: &[u8],
    etag: &str,
    cache_control: &str,
) -> anyhow::Result<()> {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nETag: {etag}\r\nCache-Control: {cache_control}\r\nConnection: close\r\n\r\n",
        bytes.len()
    );
    stream.write_all(head.as_bytes()).await?;
    if !bytes.is_empty() {
        stream.write_all(bytes).await?;
    }
    Ok(())
}

async fn stream_static_file_encoded(
    stream: &mut TcpStream,
    path: &std::path::Path,
    content_type: &str,
    size: u64,
    etag: &str,
    cache_control: &str,
    is_gzip: bool,
) -> anyhow::Result<()> {
    let mut file = tokio::fs::File::open(path).await?;
    let enc_hdr = if is_gzip {
        "Content-Encoding: gzip\r\nVary: Accept-Encoding\r\n"
    } else {
        "Vary: Accept-Encoding\r\n"
    };
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\n{enc_hdr}Content-Length: {size}\r\nETag: {etag}\r\nCache-Control: {cache_control}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).await?;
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

async fn stream_static_file(
    stream: &mut TcpStream,
    path: &std::path::Path,
    content_type: &str,
    size: u64,
    etag: &str,
    cache_control: &str,
) -> anyhow::Result<()> {
    stream_static_file_encoded(stream, path, content_type, size, etag, cache_control, false).await
}

#[cfg(feature = "server-inbounds")]
fn is_usable_external_host(raw: &str) -> bool {
    let bare = config_gen::extract_host_only(raw.trim()).to_ascii_lowercase();
    !bare.is_empty()
        && !matches!(
            bare.as_str(),
            "0.0.0.0" | "127.0.0.1" | "localhost" | "::" | "::1"
        )
}

fn extract_router_sub_parts<'a>(
    path: &'a str,
    query: &'a str,
) -> Option<(&'a str, Option<&'a str>)> {
    if let Some(sub_rest) = path.strip_prefix("/sub/") {
        let mut it = sub_rest.split('/');
        let tok = it.next().unwrap_or(sub_rest);
        let cli = it.next().map(str::trim).filter(|s| !s.is_empty());
        return Some((tok, cli));
    }
    if let Some(cgi_rest) = path.strip_prefix("/cgi-bin/tachyon-sub/") {
        let mut it = cgi_rest.split('/');
        let tok = it.next().unwrap_or(cgi_rest);
        let cli = it.next().map(str::trim).filter(|s| !s.is_empty());
        return Some((tok, cli));
    }
    if path == "/cgi-bin/tachyon-sub" {
        let tok = query
            .split('&')
            .find_map(|kv| kv.strip_prefix("token="))
            .unwrap_or("");
        let cli = query
            .split('&')
            .find_map(|kv| kv.strip_prefix("client="))
            .map(str::trim)
            .filter(|s| !s.is_empty());
        return Some((tok, cli));
    }
    None
}

#[cfg(test)]
fn extract_router_sub_token<'a>(path: &'a str, query: &'a str) -> Option<&'a str> {
    extract_router_sub_parts(path, query).map(|(tok, _)| tok)
}

#[cfg(feature = "server-inbounds")]
fn extract_ipv4_host(cidr_or_ip: &str) -> Option<std::net::Ipv4Addr> {
    let first = cidr_or_ip.split(',').next()?.trim();
    let bare = first.split('/').next().unwrap_or("").trim();
    bare.parse::<std::net::Ipv4Addr>().ok()
}

#[cfg(feature = "server-inbounds")]
fn normalize_wg_client_ip(raw: &str) -> Result<String, String> {
    let entry = raw.split(',').next().unwrap_or("").trim();
    if entry.is_empty() {
        return Err("wg_client_ip cannot be empty".to_string());
    }
    if let Some((ip_part, prefix_part)) = entry.split_once('/') {
        let ip = ip_part
            .trim()
            .parse::<std::net::IpAddr>()
            .map_err(|_| format!("invalid wg_client_ip address: {entry}"))?;
        let prefix = prefix_part
            .trim()
            .parse::<u8>()
            .map_err(|_| format!("invalid wg_client_ip prefix: {entry}"))?;
        let max_prefix = match ip {
            std::net::IpAddr::V4(_) => 32,
            std::net::IpAddr::V6(_) => 128,
        };
        if prefix > max_prefix {
            return Err(format!("invalid wg_client_ip prefix length: {prefix}"));
        }
        Ok(format!("{ip}/{prefix}"))
    } else {
        let ip = entry
            .parse::<std::net::IpAddr>()
            .map_err(|_| format!("invalid wg_client_ip address: {entry}"))?;
        let prefix = match ip {
            std::net::IpAddr::V4(_) => 32,
            std::net::IpAddr::V6(_) => 128,
        };
        Ok(format!("{ip}/{prefix}"))
    }
}

#[cfg(feature = "server-inbounds")]
fn allocate_next_wg_client_ip(local_address: &str, used_ips: &[String]) -> Result<String, String> {
    let entry = local_address
        .split(',')
        .map(str::trim)
        .find(|s| !s.is_empty())
        .unwrap_or("10.8.0.1/24");
    let (ip_str, prefix_opt) = match entry.split_once('/') {
        Some((ip, pref)) => (ip.trim(), Some(pref.trim())),
        None => (entry.trim(), None),
    };
    let server_ip = ip_str
        .parse::<std::net::Ipv4Addr>()
        .unwrap_or(std::net::Ipv4Addr::new(10, 8, 0, 1));
    let raw_prefix = prefix_opt.and_then(|p| p.parse::<u8>().ok()).unwrap_or(24);
    let prefix = if (16..=30).contains(&raw_prefix) {
        raw_prefix
    } else {
        24
    };
    let mask: u32 = u32::MAX.checked_shl(32 - u32::from(prefix)).unwrap_or(0);
    let srv_u32 = u32::from(server_ip);
    let net_u32 = srv_u32 & mask;
    let bcast_u32 = net_u32 | !mask;

    let mut taken: std::collections::HashSet<u32> = used_ips
        .iter()
        .filter_map(|u| extract_ipv4_host(u).map(u32::from))
        .collect();
    taken.insert(srv_u32);

    for host_u32 in (net_u32.saturating_add(1))..bcast_u32 {
        if !taken.contains(&host_u32) {
            return Ok(format!("{}/32", std::net::Ipv4Addr::from(host_u32)));
        }
    }
    Err("No free IP addresses left in tunnel subnet".to_string())
}

#[cfg(feature = "server-inbounds")]
fn resolve_effective_sub_host(d: &RouterStoreData, host_hdr: Option<&str>) -> Option<String> {
    if is_usable_external_host(&d.settings.server_subscription_host) {
        return Some(d.settings.server_subscription_host.trim().to_string());
    }
    if let Some(hdr) = host_hdr.filter(|h| is_usable_external_host(h)) {
        return Some(hdr.trim().to_string());
    }
    let (lan_ip, _) = sys_info::detect_router_ips();
    if is_usable_external_host(&lan_ip) {
        return Some(lan_ip);
    }
    None
}

fn apply_settings_save_payload(
    current: &crate::store::GlobalSettings,
    val: &Value,
) -> Result<crate::store::GlobalSettings, String> {
    let Some(src) = val.as_object() else {
        return Err("settings payload must be a JSON object".to_string());
    };
    if let Some(raw_v6) = src.get("ipv6_mode").and_then(Value::as_str) {
        let lower = raw_v6.trim().to_ascii_lowercase();
        if !lower.is_empty()
            && !matches!(
                lower.as_str(),
                "off"
                    | "ipv4_only"
                    | "ipv4-only"
                    | "ipv4"
                    | "disabled"
                    | "none"
                    | "auto"
                    | "dual_stack"
                    | "dual-stack"
                    | "ipv4_ipv6"
                    | "ipv4-ipv6"
                    | "on"
                    | "full"
                    | "always"
                    | "tunnel_over_v4"
                    | "tunnel-over-v4"
                    | "v6_over_v4"
                    | "v6-over-v4"
                    | "tunnel"
            )
        {
            return Err(format!(
                "Unsupported ipv6_mode '{raw_v6}'. Expected off, auto, dual_stack, or tunnel_over_v4."
            ));
        }
    }
    if let Some(raw_dns) = src.get("dns_strategy").and_then(Value::as_str) {
        let lower = raw_dns.trim().to_ascii_lowercase();
        if !lower.is_empty()
            && !matches!(
                lower.as_str(),
                "prefer_ipv4" | "ipv4_only" | "prefer_ipv6" | "ipv6_only"
            )
        {
            return Err(format!(
                "Unsupported dns_strategy '{raw_dns}'. Expected prefer_ipv4, ipv4_only, prefer_ipv6, or ipv6_only."
            ));
        }
    }

    if let Some(raw_ts_web) = src.get("tailscale_web_access").and_then(Value::as_str) {
        let lower = raw_ts_web.trim().to_ascii_lowercase();
        if !lower.is_empty()
            && !matches!(
                lower.as_str(),
                "auto" | "1" | "0" | "true" | "false" | "on" | "off" | "yes" | "no"
            )
        {
            return Err(format!(
                "Unsupported tailscale_web_access '{raw_ts_web}'. Expected auto, 1, or 0."
            ));
        }
    }

    let validated_launcher_url = if let Some(url_val) = src.get("luci_launcher_url") {
        let raw_url = url_val.as_str().ok_or_else(|| {
            "Invalid luci_launcher_url: expected an http:// or https:// URL string.".to_string()
        })?;
        Some(crate::store::validate_luci_launcher_url(raw_url)?)
    } else {
        None
    };

    if let Some(raw_ent_mode) = src.get("entware_dns_mode").and_then(Value::as_str) {
        let lower = raw_ent_mode.trim().to_ascii_lowercase();
        if !lower.is_empty() && !matches!(lower.as_str(), "redirect" | "override") {
            return Err(format!(
                "Unsupported entware_dns_mode '{raw_ent_mode}'. Expected redirect or override."
            ));
        }
    }
    let parsed_entware_dns_port = if let Some(port_val) = src.get("entware_dns_port") {
        let parsed = match port_val {
            Value::Number(n) => n.as_u64().and_then(|v| u16::try_from(v).ok()),
            Value::String(s) => {
                let t = s.trim();
                if t.is_empty() {
                    Some(1053)
                } else {
                    t.parse::<u16>().ok()
                }
            }
            _ => None,
        };
        match parsed {
            Some(p) if p >= 1 => Some(p),
            _ => {
                return Err(
                    "Invalid entware_dns_port: expected an integer in range 1..=65535.".to_string(),
                );
            }
        }
    } else {
        None
    };

    let parsed_stream_port = if let Some(port_val) = src.get("stream_port") {
        let parsed = match port_val {
            Value::Number(n) => n.as_u64().and_then(|v| u16::try_from(v).ok()),
            Value::String(s) => {
                let t = s.trim();
                if t.is_empty() {
                    Some(8090)
                } else {
                    t.parse::<u16>().ok()
                }
            }
            _ => None,
        };
        match parsed {
            Some(p) if p >= 1 => Some(p),
            _ => {
                return Err(
                    "Invalid stream_port: expected an integer in range 1..=65535.".to_string(),
                );
            }
        }
    } else {
        None
    };

    // The UI writes `disable_quic` as the off/tunneled/all enum while the store keeps
    // a boolean flag plus `disable_quic_mode`: map the enum instead of failing the whole
    // settings schema, and reject unknown values naming the offending field.
    let quic_pair = match src.get("disable_quic") {
        None | Some(Value::Bool(_)) => None,
        Some(Value::String(s)) => {
            let Some(pair) = crate::store::disable_quic_pair_from_raw(s) else {
                return Err(format!(
                    "Unsupported disable_quic '{s}'. Expected off, tunneled, or all."
                ));
            };
            Some(pair)
        }
        Some(_) => {
            return Err(
                "Invalid disable_quic: expected off, tunneled, all, or a boolean.".to_string(),
            );
        }
    };
    if let Some(mode_val) = src.get("disable_quic_mode")
        && !mode_val.is_string()
    {
        return Err(
            "Invalid disable_quic_mode: expected a string (off, tunneled, or all).".to_string(),
        );
    }

    let mut cur_json = serde_json::to_value(current).map_err(|e| e.to_string())?;
    let sent_ipv6_mode = src.contains_key("ipv6_mode");
    let sent_enable_ipv6 = src.contains_key("enable_ipv6");
    if let Some(dst) = cur_json.as_object_mut() {
        const BLOCKED_SETTINGS_KEYS: &[&str] = &[
            "admin_pass_hash",
            "admin_pass_salt",
            "session_secret",
            "panel_auth_enabled",
            "panel_auth_mode",
            "core_bin_path",
            "core_config_path",
            "agent_api_token",
            "clash_api_secret",
            "server_subscription_token",
        ];
        for (k, v) in src {
            if k == "new_password" {
                if let Some(pw) = v.as_str().filter(|s| !s.trim().is_empty()) {
                    let salt = crypto_gen::generate_hex(8);
                    let hash = crypto_gen::hash_password(pw.trim(), &salt);
                    dst.insert("admin_pass_salt".to_string(), json!(salt));
                    dst.insert("admin_pass_hash".to_string(), json!(hash));
                }
            } else if k == "luci_launcher_url" {
                if let Some(url) = &validated_launcher_url {
                    dst.insert("luci_launcher_url".to_string(), json!(url));
                }
            } else if k == "entware_dns_port" {
                if let Some(p) = parsed_entware_dns_port {
                    dst.insert("entware_dns_port".to_string(), json!(p));
                }
            } else if k == "stream_port" {
                if let Some(p) = parsed_stream_port {
                    dst.insert("stream_port".to_string(), json!(p));
                }
            } else if k == "disable_quic" && quic_pair.is_some() {
                // Normalized after the merge: the explicit enum wins over a stale mode.
                continue;
            } else if BLOCKED_SETTINGS_KEYS.contains(&k.as_str())
                || (k == "ai_doctor_api_key"
                    && v.as_str().is_some_and(|s| s.trim() == "[REDACTED]"))
            {
                continue;
            } else if matches!(
                k.as_str(),
                "ai_adaptive_intervals_enabled"
                    | "ai_anomaly_detection_enabled"
                    | "ai_reload_dedup_enabled"
                    | "ai_metrics_enabled"
                    | "ai_smart_cooldowns_enabled"
                    | "ai_config_validation_enabled"
                    | "ai_graceful_degradation_enabled"
                    | "ai_persistent_smart_detect"
                    | "ai_proxy_health_enabled"
                    | "ai_dns_continuous_enabled"
                    | "enable_ai_doctor"
                    | "enable_rag"
                    | "honeypot_enabled"
                    | "enable_badwan_interface_monitoring"
                    | "wan_failover_enabled"
                    | "adaptive_probes_enabled"
                    | "tailscale_enabled"
                    | "download_all_presets"
                    | "luci_launcher_auto_open"
                    | "smart_queue"
                    | "qos_cake_diffserv"
                    | "priority_desync_degradation_failover"
                    | "stream_enabled"
                    | "torrserver_direct_enabled"
                    | "dns_reverse_mapping"
            ) && v.is_string()
            {
                let parsed = matches!(
                    v.as_str()
                        .unwrap_or("")
                        .trim()
                        .to_ascii_lowercase()
                        .as_str(),
                    "1" | "true" | "yes" | "on"
                );
                dst.insert(k.clone(), json!(parsed));
            } else if matches!(
                k.as_str(),
                "qos_inbound_limit_kbps" | "sqm_download_kbps" | "sqm_upload_kbps"
            ) {
                let parsed = match v {
                    Value::Number(n) => n.as_u64().and_then(|u| u32::try_from(u).ok()),
                    Value::String(s) => {
                        let t = s.trim();
                        if t.is_empty() {
                            Some(0)
                        } else {
                            t.parse::<u32>().ok()
                        }
                    }
                    _ => None,
                };
                match parsed {
                    Some(n) => {
                        dst.insert(k.clone(), json!(n));
                    }
                    None => {
                        return Err(format!("Invalid {k}: expected a non-negative integer."));
                    }
                }
            } else {
                dst.insert(k.clone(), v.clone());
            }
        }
        if let Some((flag, mode)) = quic_pair {
            dst.insert("disable_quic".to_string(), json!(flag));
            let eff_mode = match mode {
                Some(m) => m.to_string(),
                None => {
                    let cur = dst
                        .get("disable_quic_mode")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    crate::store::disable_quic_effective_mode(cur)
                }
            };
            dst.insert("disable_quic_mode".to_string(), json!(eff_mode));
        }
    }
    let mut updated: crate::store::GlobalSettings =
        serde_json::from_value(cur_json).map_err(|_| "invalid settings schema".to_string())?;
    updated.ui_mode = crate::store::normalize_ui_mode(&updated.ui_mode);
    updated.log_level = crate::store::normalize_core_log_level(&updated.log_level).to_string();
    updated.component_update_channel =
        crate::updater::normalize_update_channel(&updated.component_update_channel).to_string();
    updated.safe_update_confirm_mins =
        crate::store::normalize_safe_update_confirm_mins(updated.safe_update_confirm_mins);
    updated.ipv6_mode = crate::store::normalize_ipv6_mode(&updated.ipv6_mode);
    if sent_enable_ipv6 && !sent_ipv6_mode {
        updated.ipv6_mode = if updated.enable_ipv6 {
            "dual_stack".to_string()
        } else {
            "off".to_string()
        };
    } else if sent_ipv6_mode {
        updated.enable_ipv6 = updated.ipv6_mode == "dual_stack";
    }
    updated.dns_strategy = crate::store::normalize_dns_strategy(&updated.dns_strategy);
    updated.self_heal_mode =
        crate::store::normalize_self_heal_mode(&updated.self_heal_mode).to_string();
    updated.tailscale_web_access = crate::store::normalize_auto_mode(&updated.tailscale_web_access);
    updated.entware_dns_mode =
        ubus_bridge::normalize_entware_dns_mode(&updated.entware_dns_mode).to_string();
    if updated.entware_dns_port == 0 {
        updated.entware_dns_port = 1053;
    }
    if updated.stream_port == 0 {
        updated.stream_port = 8090;
    }
    updated.subscription_engine = "core".to_string();
    updated.cache_path = crate::store::sanitize_cache_path(&updated.cache_path);
    updated.fakeip_inet4_range = if updated.fakeip_inet4_range.trim().is_empty() {
        "198.18.0.0/15".to_string()
    } else {
        updated.fakeip_inet4_range.trim().to_string()
    };
    updated.fakeip_inet6_range = if updated.fakeip_inet6_range.trim().is_empty() {
        crate::store::DEFAULT_FAKEIP_V6.to_string()
    } else {
        updated.fakeip_inet6_range.trim().to_string()
    };
    updated.tun_inet4 = if updated.tun_inet4.trim().is_empty() {
        "172.19.0.1/30".to_string()
    } else {
        updated.tun_inet4.trim().to_string()
    };
    updated.tun_inet6 = updated.tun_inet6.trim().to_string();

    let is_v4_cidr = |s: &str| s.contains('/') && crate::store::parse_ipv4_cidr(s).is_some();
    let is_v6_cidr = |s: &str| s.contains('/') && crate::store::parse_ipv6_cidr(s).is_some();
    if !is_v4_cidr(&updated.fakeip_inet4_range) {
        return Err(format!(
            "Invalid fakeip_inet4_range '{}'",
            updated.fakeip_inet4_range
        ));
    }
    if !is_v6_cidr(&updated.fakeip_inet6_range) {
        return Err(format!(
            "Invalid fakeip_inet6_range '{}'",
            updated.fakeip_inet6_range
        ));
    }
    if !is_v4_cidr(&updated.tun_inet4) {
        return Err(format!("Invalid tun_inet4 '{}'", updated.tun_inet4));
    }
    if !updated.tun_inet6.is_empty() && !is_v6_cidr(&updated.tun_inet6) {
        return Err(format!("Invalid tun_inet6 '{}'", updated.tun_inet6));
    }
    if crate::store::cidrs_overlap(&updated.tun_inet4, &updated.fakeip_inet4_range) {
        return Err(format!(
            "TUN IPv4 CIDR '{}' overlaps FakeIPv4 range '{}'",
            updated.tun_inet4, updated.fakeip_inet4_range
        ));
    }
    if !updated.tun_inet6.is_empty()
        && crate::store::cidrs_overlap(&updated.tun_inet6, &updated.fakeip_inet6_range)
    {
        return Err(format!(
            "TUN IPv6 CIDR '{}' overlaps FakeIPv6 range '{}'",
            updated.tun_inet6, updated.fakeip_inet6_range
        ));
    }
    Ok(updated)
}

fn apply_section_save_payload(
    existing: Option<&RoutingSection>,
    body: &[u8],
) -> Result<RoutingSection, String> {
    let raw_val: Value = serde_json::from_slice(body).map_err(|_| "invalid section".to_string())?;
    let obj = raw_val.as_object();
    let has_ipv6_support_key = obj.is_some_and(|o| o.contains_key("ipv6_support"));
    let has_active_selected_tag_key = obj.is_some_and(|o| o.contains_key("active_selected_tag"));
    let has_balancer_settings_key = obj.is_some_and(|o| o.contains_key("balancer_settings"));
    let has_mode_overrides_key = obj.is_some_and(|o| o.contains_key("mode_overrides"));
    let mut sec: RoutingSection =
        serde_json::from_value(raw_val).map_err(|_| "invalid section".to_string())?;
    if !has_active_selected_tag_key && let Some(prev) = existing {
        sec.active_selected_tag = prev.active_selected_tag.clone();
    }
    if !has_balancer_settings_key && let Some(prev) = existing {
        sec.balancer_settings = prev.balancer_settings.clone();
    }
    if !has_mode_overrides_key && let Some(prev) = existing {
        sec.mode_overrides = prev.mode_overrides.clone();
    } else {
        sec.mode_overrides = crate::store::normalize_section_mode_overrides(sec.mode_overrides);
    }
    if !has_ipv6_support_key && let Some(prev) = existing {
        sec.ipv6_support = prev.ipv6_support.clone();
    } else {
        let lower = sec.ipv6_support.trim().to_ascii_lowercase();
        if !lower.is_empty()
            && lower != "auto"
            && !matches!(
                lower.as_str(),
                "0" | "1" | "true" | "false" | "yes" | "no" | "on" | "off"
            )
        {
            return Err(format!(
                "Invalid ipv6_support '{}' (expected auto, 0, or 1)",
                sec.ipv6_support
            ));
        }
        sec.ipv6_support = lower;
    }
    Ok(sec)
}

#[cfg(feature = "tg-bot")]
fn prepare_telegram_save_config(prev: &TgBotConfig, body: &[u8]) -> Result<TgBotConfig, String> {
    let mut tg = serde_json::from_slice::<TgBotConfig>(body)
        .map_err(|_| "invalid telegram config".to_string())?;
    if (!tg.quiet_hours_start.trim().is_empty() || tg.quiet_hours_enabled)
        && tg_bot::parse_hhmm(&tg.quiet_hours_start).is_none()
    {
        return Err("invalid quiet_hours_start (expected HH:MM)".to_string());
    }
    if (!tg.quiet_hours_end.trim().is_empty() || tg.quiet_hours_enabled)
        && tg_bot::parse_hhmm(&tg.quiet_hours_end).is_none()
    {
        return Err("invalid quiet_hours_end (expected HH:MM)".to_string());
    }
    tg.fallback_socks =
        tg_bot::validate_fallback_socks(&tg.fallback_socks).map_err(str::to_string)?;
    tg.admin_ids = crate::store::dedup_admin_ids(tg.admin_ids);
    if tg.bot_token.trim() == "[REDACTED]" {
        tg.bot_token = prev.bot_token.clone();
    }
    if tg.webhook_secret.trim() == "[REDACTED]" {
        tg.webhook_secret = prev.webhook_secret.clone();
    }
    for mr in &mut tg.managed_routers {
        if mr.api_token.trim() == "[REDACTED]" {
            let preserved = prev
                .managed_routers
                .iter()
                .find(|old| {
                    (!mr.id.trim().is_empty() && old.id == mr.id)
                        || (!mr.url.trim().is_empty()
                            && old.url.trim().eq_ignore_ascii_case(mr.url.trim()))
                })
                .map(|old| old.api_token.clone())
                .unwrap_or_default();
            mr.api_token = preserved;
        }
    }
    Ok(tg)
}

#[cfg(feature = "parental")]
fn apply_guest_mode_save_payload(
    current: &GuestModeConfig,
    body: &[u8],
) -> Result<GuestModeConfig, String> {
    let raw_val: Value =
        serde_json::from_slice(body).map_err(|_| "invalid guest mode config".to_string())?;
    let Some(src) = raw_val.as_object() else {
        return Err("invalid guest mode config".to_string());
    };
    let mut cur_json =
        serde_json::to_value(current).map_err(|_| "invalid guest mode config".to_string())?;
    if let Some(dst) = cur_json.as_object_mut() {
        for (k, v) in src {
            if k == "allow_proxy"
                && let Some(s) = v.as_str()
            {
                let lower = s.trim().to_ascii_lowercase();
                match lower.as_str() {
                    "1" | "true" | "yes" | "on" => {
                        dst.insert(k.clone(), json!(true));
                    }
                    "0" | "false" | "no" | "off" => {
                        dst.insert(k.clone(), json!(false));
                    }
                    _ => return Err(format!("invalid allow_proxy value '{s}'")),
                }
            } else {
                dst.insert(k.clone(), v.clone());
            }
        }
    }
    let mut gm: GuestModeConfig =
        serde_json::from_value(cur_json).map_err(|_| "invalid guest mode config".to_string())?;
    let norm_mode = gm.mode.trim().to_ascii_lowercase();
    gm.mode = if norm_mode.is_empty() {
        "selected".to_string()
    } else if matches!(norm_mode.as_str(), "selected" | "inverted") {
        norm_mode
    } else {
        return Err(format!("unsupported guest mode '{}'", gm.mode));
    };
    gm.guest_devices = gm
        .guest_devices
        .into_iter()
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty())
        .collect();
    gm.trusted_devices = gm
        .trusted_devices
        .into_iter()
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty())
        .collect();
    Ok(gm)
}

fn validate_source_proxy_links(proxy_links: &[String]) -> Result<(), String> {
    for raw in proxy_links {
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("vpn://") {
                config_gen::diagnose_amnezia_vpn_uri(trimmed)
                    .map_err(|msg| format!("Invalid Amnezia vpn:// URI: {msg}"))?;
            }
        }
    }
    Ok(())
}

fn preserve_redacted_amnezia_fields(src: &mut OutboundSource, prev: Option<&OutboundSource>) {
    let Some(old) = prev else {
        return;
    };
    if src.amnezia_premium_key.trim() == "[REDACTED]" {
        src.amnezia_premium_key = old.amnezia_premium_key.clone();
    }
    if src.amnezia_premium_public_key.trim() == "[REDACTED]" {
        src.amnezia_premium_public_key = old.amnezia_premium_public_key.clone();
    }
    if src.amnezia_wg_privkey.trim().is_empty() || src.amnezia_wg_privkey.trim() == "[REDACTED]" {
        src.amnezia_wg_privkey = old.amnezia_wg_privkey.clone();
    }
    if src.amnezia_xray_uuid.trim().is_empty() || src.amnezia_xray_uuid.trim() == "[REDACTED]" {
        src.amnezia_xray_uuid = old.amnezia_xray_uuid.clone();
    }
    if src.amnezia_device_uuid.trim().is_empty() || src.amnezia_device_uuid.trim() == "[REDACTED]" {
        src.amnezia_device_uuid = old.amnezia_device_uuid.clone();
    }
}

#[inline(never)]
fn sync_uci_snapshot_after_rollback(committed: &RouterStoreData) {
    let prev_sections = Value::Object(ubus_bridge::get_json_sections_snapshot());
    if let Value::Object(map) =
        crate::store::sync_store_to_json_sections(committed, Some(&prev_sections))
    {
        ubus_bridge::set_json_sections_snapshot(map);
    }
    ubus_bridge::sync_section_cache(committed);
}

#[inline(never)]
fn apply_reload_after_rollback_boxed(
    core: &Arc<CoreManager>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send + '_>> {
    Box::pin(core.apply_or_reload())
}

#[inline(never)]
fn rollback_config_history_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    body: &'a [u8],
    hist_dir: Option<std::path::PathBuf>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (u16, Value)> + Send + 'a>> {
    Box::pin(async move {
        let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
        let target = val.get("target").and_then(Value::as_str).unwrap_or("");
        let id = val.get("id").and_then(Value::as_str).unwrap_or("");
        let mode = val.get("mode").and_then(Value::as_str).unwrap_or("before");
        let is_lkg = target.eq_ignore_ascii_case("lkg");
        #[cfg(feature = "config-history")]
        let dir_buf = hist_dir.clone().unwrap_or_else(config_history::history_dir);

        #[cfg_attr(not(feature = "config-history"), allow(unused_mut))]
        let mut target_was_working = is_lkg;
        let restored: Box<RouterStoreData> = if is_lkg {
            match transaction::load_known_good_boxed(&state.lkg_path) {
                Ok(mut d) => {
                    let cur_guard = state.data.read().await;
                    #[cfg(feature = "config-history")]
                    config_history::preserve_live_cached_nodes(&mut d, Some(&cur_guard));
                    #[cfg(not(feature = "config-history"))]
                    for src in &mut d.outbound_sources {
                        if let Some(cur_src) =
                            cur_guard.outbound_sources.iter().find(|s| s.id == src.id)
                            && !cur_src.cached_nodes.is_empty()
                        {
                            src.cached_nodes = cur_src.cached_nodes.clone();
                        }
                    }
                    d
                }
                Err(e) => {
                    return (
                        400,
                        json!({
                            "ok": false,
                            "success": false,
                            "error": format!("Не удалось загрузить LKG-снимок: {e}")
                        }),
                    );
                }
            }
        } else {
            #[cfg(not(feature = "config-history"))]
            {
                let _ = (id, mode, &hist_dir);
                return (
                    501,
                    json!({
                        "ok": false,
                        "success": false,
                        "error": "Feature requires tachyon full edition",
                        "requires_full": true,
                        "edition": crate::store::TACHYON_EDITION,
                    }),
                );
            }
            #[cfg(feature = "config-history")]
            {
                if mode.eq_ignore_ascii_case("after") {
                    target_was_working = config_history::list_revisions_in(&dir_buf)
                        .into_iter()
                        .find(|r| r.id == id)
                        .is_some_and(|r| r.status == "working");
                }
                let cur_guard = state.data.read().await;
                let loaded = match hist_dir.as_deref() {
                    Some(dir) => {
                        config_history::load_revision_store_in(dir, id, mode, Some(&cur_guard))
                    }
                    None => config_history::load_revision_store(id, mode, Some(&cur_guard)),
                };
                match loaded {
                    Ok(d) => d,
                    Err(e) => {
                        return (
                            400,
                            json!({
                                "ok": false,
                                "success": false,
                                "error": e.to_string()
                            }),
                        );
                    }
                }
            }
        };

        let prev_active_id = { state.live.read().await.active_revision_id.clone() };
        if let Err(e) = transaction::commit_transaction_boxed_in_history_dir(
            state, restored, "rollback", hist_dir,
        )
        .await
        {
            return (
                400,
                json!({
                    "ok": false,
                    "success": false,
                    "error": e.to_string()
                }),
            );
        }

        {
            let committed = state.data.read().await;
            sync_uci_snapshot_after_rollback(&committed);
        }
        let reload_ok = if core.is_manually_stopped() {
            true
        } else {
            apply_reload_after_rollback_boxed(core).await.is_ok()
        };

        if target_was_working && reload_ok {
            let rb_rev_id = {
                let mut live = state.live.write().await;
                live.lkg_observing = false;
                live.lkg_remaining_secs = 0;
                live.last_auto_rollback_reason.clear();
                live.last_auto_rollback_ts = 0;
                live.active_revision_id.clone()
            };
            #[cfg(feature = "config-history")]
            if !rb_rev_id.trim().is_empty() && rb_rev_id != prev_active_id {
                let _ = config_history::mark_revision_status_in(
                    &dir_buf,
                    Some(rb_rev_id.as_str()),
                    "working",
                    "Восстановлен рабочий конфиг",
                );
            }
            #[cfg(not(feature = "config-history"))]
            let _ = (&rb_rev_id, &prev_active_id);
        }

        if reload_ok {
            (
                200,
                json!({
                    "ok": true,
                    "success": true,
                    "reload_ok": true,
                    "restored_id": if is_lkg { "lkg" } else { id },
                    "lkg": is_lkg,
                }),
            )
        } else {
            (
                500,
                json!({
                    "ok": false,
                    "success": false,
                    "reload_ok": false,
                    "restored_id": if is_lkg { "lkg" } else { id },
                    "lkg": is_lkg,
                    "error": "Откат сохранён, но применение конфигурации ядром завершилось с ошибкой",
                }),
            )
        }
    })
}

#[inline(never)]
fn device_enroll_default_name<'a>(
    state: &'a Arc<AppState>,
    requested: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = String> + Send + 'a>> {
    Box::pin(async move {
        let trimmed = requested.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
        let custom = {
            let d = state.data.read().await;
            discovery_router_name(&d)
        };
        custom.unwrap_or_else(sys_info::read_router_model)
    })
}

#[inline(never)]
fn apply_and_reload_device_profile_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    profile: &'a Value,
    source_label: Option<&'a str>,
) -> std::pin::Pin<
    Box<
        dyn std::future::Future<Output = anyhow::Result<device_enroll::AppliedProfileSummary>>
            + Send
            + 'a,
    >,
> {
    Box::pin(async move {
        let mut candidate = Box::new(state.data.read().await.clone());
        let summary =
            device_enroll::apply_router_device_profile(&mut candidate, profile, source_label)?;
        let _plan =
            transaction::commit_transaction_with_source(state, *candidate, "device_enroll").await?;
        {
            let committed = state.data.read().await.clone();
            ubus_bridge::sync_from_store_to_json_and_cache(&committed);
        }
        if !core.is_manually_stopped() {
            core.apply_or_reload().await?;
        }
        Ok(summary)
    })
}

#[inline(never)]
fn device_enroll_start_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    body: &'a [u8],
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (u16, Value)> + Send + 'a>> {
    Box::pin(async move {
        let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
        let raw_invite = val
            .get("invite_uri")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let raw_panel = val
            .get("panel_url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let raw_name = val.get("device_name").and_then(Value::as_str).unwrap_or("");
        let device_name = device_enroll_default_name(state, raw_name).await;

        let (panel_url, invite_token, pinned_pub, pinned_fp, pinned_bot) = if !raw_invite.is_empty()
        {
            if raw_invite.starts_with("tachyon://invite/")
                || raw_invite.starts_with("tachyon://invite?")
                || raw_invite.starts_with("tachyon://enroll/")
                || raw_invite.starts_with("tachyon://enroll?")
            {
                match device_enroll::parse_enrollment_uri(raw_invite) {
                    Ok(parsed) => (
                        parsed.panel_url,
                        (!parsed.token.is_empty()).then_some(parsed.token),
                        (!parsed.panel_pub_key.is_empty()).then_some(parsed.panel_pub_key),
                        (!parsed.panel_fp.is_empty()).then_some(parsed.panel_fp),
                        (!parsed.bot_username.is_empty()).then_some(parsed.bot_username),
                    ),
                    Err(e) => {
                        return (400, json!({"ok": false, "error": e.to_string()}));
                    }
                }
            } else if raw_invite.starts_with("https://") || raw_invite.starts_with("http://") {
                (raw_invite.to_string(), None, None, None, None)
            } else {
                return (
                    400,
                    json!({
                        "ok": false,
                        "error": "Ожидается ссылка tachyon://invite/..., tachyon://enroll/... или URL панели"
                    }),
                );
            }
        } else if !raw_panel.is_empty() {
            (raw_panel.to_string(), None, None, None, None)
        } else {
            return (
                400,
                json!({"ok": false, "error": "Укажите panel_url или invite_uri"}),
            );
        };

        let auth_path = device_enroll::resolve_device_auth_path(state);
        let mut enroll_state = device_enroll::load_device_auth_state_readonly(&auth_path);
        match device_enroll::start_online_enrollment(
            core,
            &mut enroll_state,
            &panel_url,
            invite_token.as_deref(),
            pinned_pub.as_deref(),
            pinned_fp.as_deref(),
            pinned_bot.as_deref(),
            &device_name,
        )
        .await
        {
            Ok(started) => {
                if let Err(e) =
                    device_enroll::save_device_auth_state_if_changed(&auth_path, &enroll_state)
                {
                    return (500, json!({"ok": false, "error": e.to_string()}));
                }
                (
                    200,
                    json!({
                        "ok": true,
                        "request_id": started.request_id,
                        "user_code": device_enroll::format_user_code(&started.user_code),
                        "deep_link_tg": started.tg_deep_link,
                        "panel_fp": enroll_state.panel_fp,
                        "panel_pub_key": enroll_state.panel_pub_key,
                        "bot_username": enroll_state.bot_username,
                        "expires_at": started.expires_at,
                    }),
                )
            }
            Err(e) => (400, json!({"ok": false, "error": e.to_string()})),
        }
    })
}

#[inline(never)]
fn device_enroll_poll_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (u16, Value)> + Send + 'a>> {
    Box::pin(async move {
        let auth_path = device_enroll::resolve_device_auth_path(state);
        let mut enroll_state = device_enroll::load_device_auth_state_readonly(&auth_path);
        let prev_snapshot = serde_json::to_vec(&enroll_state).unwrap_or_default();

        let poll_res = device_enroll::poll_online_enrollment(core, &mut enroll_state).await;
        match poll_res {
            Ok(device_enroll::EnrollPollOutcome::Pending { status }) => (
                200,
                json!({"ok": true, "status": status, "enrolled": false}),
            ),
            Ok(device_enroll::EnrollPollOutcome::Completed {
                device_id,
                sub_id,
                delivery_mode,
                panel_fp,
                ..
            }) => {
                if let Err(e) =
                    device_enroll::save_device_auth_state_if_changed(&auth_path, &enroll_state)
                {
                    return (500, json!({"ok": false, "error": e.to_string()}));
                }
                let now = unix_now_secs();
                let mut applied_summary: Option<device_enroll::AppliedProfileSummary> = None;
                match device_enroll::fetch_device_profile(core, &enroll_state, now).await {
                    Ok(device_enroll::DeviceProfileFetchOutcome::Updated { bundle, opened }) => {
                        let remark = (!bundle.header.sub_remark.trim().is_empty())
                            .then_some(bundle.header.sub_remark.as_str());
                        match apply_and_reload_device_profile_boxed(
                            state,
                            core,
                            &opened.payload,
                            remark,
                        )
                        .await
                        {
                            Ok(summary) => {
                                enroll_state.installed_version = opened.header.profile_version;
                                enroll_state.last_sync_at = now;
                                enroll_state.last_sync_channel = "https".to_string();
                                enroll_state.last_error.clear();
                                let _ = device_enroll::save_device_auth_state_if_changed(
                                    &auth_path,
                                    &enroll_state,
                                );
                                let _ = device_enroll::send_device_ack(
                                    core,
                                    &enroll_state,
                                    enroll_state.installed_version,
                                    "https",
                                    unix_now_secs(),
                                )
                                .await;
                                applied_summary = Some(summary);
                            }
                            Err(e) => {
                                enroll_state.last_error = e.to_string();
                                let _ = device_enroll::save_device_auth_state_if_changed(
                                    &auth_path,
                                    &enroll_state,
                                );
                                return (500, json!({"ok": false, "error": e.to_string()}));
                            }
                        }
                    }
                    Ok(device_enroll::DeviceProfileFetchOutcome::UpToDate) => {}
                    Err(e) => {
                        enroll_state.last_error = e.to_string();
                        let _ = device_enroll::save_device_auth_state_if_changed(
                            &auth_path,
                            &enroll_state,
                        );
                        return (502, json!({"ok": false, "error": e.to_string()}));
                    }
                }
                (
                    200,
                    json!({
                        "ok": true,
                        "status": "completed",
                        "enrolled": true,
                        "device_id": device_id,
                        "sub_id": sub_id,
                        "delivery_mode": delivery_mode,
                        "panel_fp": panel_fp,
                        "installed_version": enroll_state.installed_version,
                        "applied": applied_summary,
                    }),
                )
            }
            Err(e) => {
                let next_snapshot = serde_json::to_vec(&enroll_state).unwrap_or_default();
                if next_snapshot != prev_snapshot {
                    let _ =
                        device_enroll::save_device_auth_state_if_changed(&auth_path, &enroll_state);
                }
                (400, json!({"ok": false, "error": e.to_string()}))
            }
        }
    })
}

#[inline(never)]
fn device_enroll_sync_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (u16, Value)> + Send + 'a>> {
    Box::pin(async move {
        let auth_path = device_enroll::resolve_device_auth_path(state);
        let mut enroll_state = device_enroll::load_device_auth_state_readonly(&auth_path);
        if !enroll_state.is_enrolled() {
            return (
                400,
                json!({"ok": false, "error": "Устройство ещё не привязано"}),
            );
        }
        let now = unix_now_secs();
        match device_enroll::fetch_device_profile(core, &enroll_state, now).await {
            Ok(device_enroll::DeviceProfileFetchOutcome::UpToDate) => (
                200,
                json!({
                    "ok": true,
                    "up_to_date": true,
                    "installed_version": enroll_state.installed_version,
                }),
            ),
            Ok(device_enroll::DeviceProfileFetchOutcome::Updated { bundle, opened }) => {
                let remark = (!bundle.header.sub_remark.trim().is_empty())
                    .then_some(bundle.header.sub_remark.as_str());
                match apply_and_reload_device_profile_boxed(state, core, &opened.payload, remark)
                    .await
                {
                    Ok(summary) => {
                        enroll_state.installed_version = opened.header.profile_version;
                        enroll_state.last_sync_at = now;
                        enroll_state.last_sync_channel = "https".to_string();
                        enroll_state.last_error.clear();
                        if let Err(e) = device_enroll::save_device_auth_state_if_changed(
                            &auth_path,
                            &enroll_state,
                        ) {
                            return (500, json!({"ok": false, "error": e.to_string()}));
                        }
                        let ack_ok = device_enroll::send_device_ack(
                            core,
                            &enroll_state,
                            enroll_state.installed_version,
                            "https",
                            unix_now_secs(),
                        )
                        .await
                        .is_ok();
                        (
                            200,
                            json!({
                                "ok": true,
                                "up_to_date": false,
                                "installed_version": enroll_state.installed_version,
                                "ack_sent": ack_ok,
                                "applied": summary,
                            }),
                        )
                    }
                    Err(e) => {
                        enroll_state.last_error = e.to_string();
                        let _ = device_enroll::save_device_auth_state_if_changed(
                            &auth_path,
                            &enroll_state,
                        );
                        (500, json!({"ok": false, "error": e.to_string()}))
                    }
                }
            }
            Err(e) => {
                enroll_state.last_error = e.to_string();
                let _ = device_enroll::save_device_auth_state_if_changed(&auth_path, &enroll_state);
                (502, json!({"ok": false, "error": e.to_string()}))
            }
        }
    })
}

#[inline(never)]
fn device_enroll_offline_request_boxed<'a>(
    state: &'a Arc<AppState>,
    body: &'a [u8],
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (u16, Value)> + Send + 'a>> {
    Box::pin(async move {
        let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
        let raw_name = val.get("device_name").and_then(Value::as_str).unwrap_or("");
        let device_name = device_enroll_default_name(state, raw_name).await;

        let auth_path = device_enroll::resolve_device_auth_path(state);
        let mut enroll_state = device_enroll::load_device_auth_state_readonly(&auth_path);
        let raw_invite = val
            .get("invite_uri")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if !raw_invite.is_empty() {
            match device_enroll::parse_enrollment_uri(raw_invite) {
                Ok(parsed) => {
                    if !parsed.panel_pub_key.is_empty() && !parsed.panel_fp.is_empty() {
                        enroll_state.panel_pub_key = parsed.panel_pub_key;
                        enroll_state.panel_fp = parsed.panel_fp;
                    }
                    if !parsed.panel_url.is_empty() {
                        enroll_state.panel_url = parsed.panel_url;
                    }
                    if !parsed.bot_username.is_empty() {
                        enroll_state.bot_username = parsed.bot_username;
                    }
                }
                Err(e) => {
                    return (400, json!({"ok": false, "error": e.to_string()}));
                }
            }
        }

        let now = unix_now_secs();
        match device_enroll::build_offline_enroll_request(&mut enroll_state, &device_name, now) {
            Ok(artifact) => {
                if let Err(e) =
                    device_enroll::save_device_auth_state_if_changed(&auth_path, &enroll_state)
                {
                    return (500, json!({"ok": false, "error": e.to_string()}));
                }
                (
                    200,
                    json!({
                        "ok": true,
                        "request_id": artifact.request_id,
                        "user_code": artifact.user_code,
                        "request_uri": artifact.request_uri,
                        "request_json": artifact.request_json,
                        "sign_pub_b64": artifact.sign_pub_b64,
                        "enc_pub_b64": artifact.enc_pub_b64,
                        "expires_at": artifact.expires_at,
                    }),
                )
            }
            Err(e) => (500, json!({"ok": false, "error": e.to_string()})),
        }
    })
}

#[inline(never)]
fn device_enroll_import_bundle_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    body: &'a [u8],
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (u16, Value)> + Send + 'a>> {
    Box::pin(async move {
        let val = match serde_json::from_slice::<Value>(body) {
            Ok(v) => v,
            Err(e) => {
                return (
                    400,
                    json!({"ok": false, "error": format!("invalid json: {e}")}),
                );
            }
        };
        let bundle_val = match val.get("bundle") {
            Some(Value::String(s)) => match serde_json::from_str::<Value>(s.trim()) {
                Ok(parsed) => parsed,
                Err(e) => {
                    return (
                        400,
                        json!({"ok": false, "error": format!("invalid bundle JSON string: {e}")}),
                    );
                }
            },
            Some(other) => other.clone(),
            None => {
                return (400, json!({"ok": false, "error": "missing bundle payload"}));
            }
        };
        let bundle: device_enroll::TachyonEncryptedBundle = match serde_json::from_value(bundle_val)
        {
            Ok(b) => b,
            Err(e) => {
                return (
                    400,
                    json!({"ok": false, "error": format!("malformed bundle structure: {e}"), "reason": "invalid_format"}),
                );
            }
        };

        let auth_path = device_enroll::resolve_device_auth_path(state);
        let mut enroll_state = device_enroll::load_device_auth_state_readonly(&auth_path);

        let req_fp = val
            .get("expected_panel_fp")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        let expected_fp = match req_fp {
            Some(fp) => {
                if !enroll_state.panel_fp.trim().is_empty()
                    && !crypto_gen::constant_time_eq(&enroll_state.panel_fp, &fp)
                {
                    return (
                        400,
                        json!({
                            "ok": false,
                            "error": "Отпечаток панели не совпадает с ранее закреплённым ключом",
                            "reason": "untrusted_panel_fingerprint"
                        }),
                    );
                }
                fp
            }
            None if !enroll_state.panel_fp.trim().is_empty() => enroll_state.panel_fp.clone(),
            None => {
                return (
                    400,
                    json!({
                        "ok": false,
                        "error": "Укажите ожидаемый отпечаток панели (expected_panel_fp)",
                        "reason": "untrusted_panel_fingerprint"
                    }),
                );
            }
        };

        let trusted_pub = val
            .get("trusted_panel_pub_key")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .unwrap_or_else(|| enroll_state.panel_pub_key.clone());

        let x_priv_bytes = match device_enroll::decode_b64_url_or_std(
            &enroll_state.x25519_private_b64,
        )
        .ok()
        .and_then(|v| <[u8; 32]>::try_from(v).ok())
        {
            Some(b) if b.iter().any(|&x| x != 0) => b,
            _ => {
                return (
                    400,
                    json!({"ok": false, "error": "Локальные ключи устройства не инициализированы: сначала создайте офлайн-запрос"}),
                );
            }
        };

        let expected_nonce = if bundle.header.kind == "offline_enroll_response"
            && !enroll_state.pending_nonce_b64.trim().is_empty()
        {
            Some(enroll_state.pending_nonce_b64.as_str())
        } else {
            None
        };

        let now = unix_now_secs();
        let opened = match device_enroll::open_encrypted_bundle(
            &bundle,
            &x_priv_bytes,
            &enroll_state.sign_pub_b64,
            &trusted_pub,
            &expected_fp,
            enroll_state.installed_version,
            expected_nonce,
            now,
        ) {
            Ok(ok) => ok,
            Err(reason) => {
                return (
                    400,
                    json!({
                        "ok": false,
                        "error": format!("Проверка пакета отклонена: {}", reason.as_str()),
                        "reason": reason.as_str(),
                    }),
                );
            }
        };

        let remark = (!opened.header.sub_remark.trim().is_empty())
            .then_some(opened.header.sub_remark.as_str());
        let summary = match apply_and_reload_device_profile_boxed(
            state,
            core,
            &opened.payload,
            remark,
        )
        .await
        {
            Ok(s) => s,
            Err(e) => {
                return (
                    400,
                    json!({
                        "ok": false,
                        "error": format!("Не удалось применить профиль (рабочая конфигурация сохранена): {e}"),
                    }),
                );
            }
        };

        enroll_state.device_id = opened.header.device_id.clone();
        enroll_state.sub_id = opened.header.sub_id.clone();
        if !opened.header.device_name.trim().is_empty() {
            enroll_state.device_name = opened.header.device_name.clone();
        }
        enroll_state.delivery_mode = opened.header.delivery_mode.clone();
        enroll_state.panel_pub_key = trusted_pub;
        enroll_state.panel_fp = expected_fp;
        enroll_state.installed_version = opened.header.profile_version;
        enroll_state.last_sync_at = now;
        enroll_state.last_sync_channel = "offline_file".to_string();
        enroll_state.last_error.clear();
        if opened.header.kind == "offline_enroll_response" {
            enroll_state.clear_pending();
        }

        if let Err(e) = device_enroll::save_device_auth_state_if_changed(&auth_path, &enroll_state)
        {
            return (500, json!({"ok": false, "error": e.to_string()}));
        }

        let ack_res = device_enroll::build_offline_version_ack(
            &enroll_state,
            &opened.header.device_id,
            opened.header.profile_version,
            &opened.header.bundle_id,
            now,
        );
        match ack_res {
            Ok(ack) => (
                200,
                json!({
                    "ok": true,
                    "device_id": enroll_state.device_id,
                    "sub_id": enroll_state.sub_id,
                    "installed_version": enroll_state.installed_version,
                    "bundle_id": opened.header.bundle_id,
                    "ack_uri": ack.ack_uri,
                    "ack_json": ack.ack_json,
                    "applied": summary,
                }),
            ),
            Err(e) => (500, json!({"ok": false, "error": e.to_string()})),
        }
    })
}

pub(crate) fn extract_quick_fix_id(val: &Value) -> String {
    fn parse_fix_value(v: &Value) -> Option<String> {
        match v {
            Value::String(s) => {
                let clean = s.trim();
                if clean.is_empty() {
                    None
                } else {
                    Some(clean.to_string())
                }
            }
            Value::Array(items) => {
                let joined: Vec<&str> = items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect();
                if joined.is_empty() {
                    None
                } else {
                    Some(joined.join(","))
                }
            }
            _ => None,
        }
    }

    for key in ["fix_id", "code", "codes"] {
        if let Some(v) = val.get(key)
            && let Some(parsed) = parse_fix_value(v)
        {
            return parsed;
        }
    }
    "heal_network_stack".to_string()
}

fn extract_single_query_param(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        if k == key {
            Some(percent_decode_query_val(v))
        } else {
            None
        }
    })
}

fn validate_qos_profile(raw: &str) -> Result<&'static str, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "normal" => Ok("normal"),
        "gaming" => Ok("gaming"),
        "bulk" => Ok("bulk"),
        "boost" => Ok("boost"),
        other => Err(format!(
            "Unsupported QoS profile '{other}'. Expected normal, gaming, bulk, or boost."
        )),
    }
}

fn parse_qos_duration_minutes(profile: &str, duration_minutes: i64) -> Result<i64, String> {
    if profile != "boost" {
        return Ok(0);
    }
    match duration_minutes {
        0 | 15 | 30 | 60 => Ok(duration_minutes),
        other => Err(format!(
            "Unsupported boost duration '{other}'. Expected 0 (permanent), 15, 30, or 60 minutes."
        )),
    }
}

fn validate_recovery_save_path(raw: &str) -> Result<std::path::PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 512 || trimmed.contains('\0') {
        return Err("Invalid save_path: empty, too long, or contains null bytes".to_string());
    }
    let normalized = trimmed.replace('\\', "/");
    if normalized.ends_with('/') {
        return Err("Invalid save_path: must point to a file, not a directory".to_string());
    }
    if !(normalized.starts_with("/mnt/") || normalized.starts_with("/tmp/")) {
        return Err("Invalid save_path: must reside under /mnt/ or /tmp/".to_string());
    }
    let path = std::path::Path::new(&normalized);
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("Invalid save_path: parent directory traversal is forbidden".to_string());
    }
    if std::fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        return Err("Invalid save_path: symbolic links are not permitted".to_string());
    }
    if let Some(parent) = path.parent()
        && std::fs::symlink_metadata(parent)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)
    {
        return Err("Invalid save_path: parent directory cannot be a symbolic link".to_string());
    }
    Ok(path.to_path_buf())
}

fn is_sensitive_recovery_key(key: &str) -> bool {
    let lower = key.trim().to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "include_secrets" | "public_key" | "token_ttl" | "secret_mode" | "auth_required"
    ) {
        return false;
    }
    [
        "password",
        "passwd",
        "pass_hash",
        "pass_salt",
        "secret",
        "api_key",
        "apikey",
        "bot_token",
        "private_key",
        "privkey",
        "amnezia_premium_key",
        "psk",
        "uuid",
        "bearer_token",
        "agent_api_token",
        "server_subscription_token",
        "auth_key",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn redact_recovery_json(val: &mut Value) {
    match val {
        Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                if is_sensitive_recovery_key(k) {
                    if !matches!(v, Value::Null)
                        && v.as_str().map(|s| !s.is_empty()).unwrap_or(true)
                    {
                        *v = Value::String("[REDACTED]".to_string());
                    }
                } else {
                    redact_recovery_json(v);
                }
            }
        }
        Value::Array(items) => {
            for item in items.iter_mut() {
                redact_recovery_json(item);
            }
        }
        _ => {}
    }
}

fn redact_recovery_yaml(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for line in raw.lines() {
        let mut redacted = false;
        if let Some((lhs, rhs)) = line.split_once(':') {
            let clean_key = lhs.trim().trim_start_matches('-').trim();
            let rhs_trim = rhs.trim();
            if !clean_key.is_empty()
                && !rhs_trim.is_empty()
                && !matches!(rhs_trim, "|" | ">" | "{}" | "[]")
                && is_sensitive_recovery_key(clean_key)
            {
                out.push_str(lhs);
                out.push_str(": \"[REDACTED]\"\n");
                redacted = true;
            }
        }
        if !redacted {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

fn redact_recovery_uci(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for line in raw.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("option ") {
            let mut parts = rest.split_whitespace();
            if let Some(key) = parts.next()
                && is_sensitive_recovery_key(key)
            {
                let indent_len = line.len() - trimmed.len();
                out.push_str(&line[..indent_len]);
                out.push_str("option ");
                out.push_str(key);
                out.push_str(" '[REDACTED]'\n");
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn compute_recovery_manifest_hash(files: &[Value]) -> String {
    let mut material = String::from("schema_version=1\n");
    for f in files {
        let path = f.get("path").and_then(Value::as_str).unwrap_or("");
        let size = f.get("size_bytes").and_then(Value::as_u64).unwrap_or(0);
        let sha = f.get("sha256").and_then(Value::as_str).unwrap_or("");
        material.push_str(&format!("{path}:{size}:{sha}\n"));
    }
    crypto_gen::sha256_bytes_hex(material.as_bytes())
}

fn build_recovery_bundle_payload(
    data: &crate::store::RouterStoreData,
    store_path: &std::path::Path,
    include_secrets: bool,
) -> Value {
    let mut files: Vec<Value> = Vec::new();
    let mut push_file = |path: &str, content: String| {
        let sha256 = crypto_gen::sha256_bytes_hex(content.as_bytes());
        let size_bytes = content.len();
        files.push(json!({
            "path": path,
            "sha256": sha256,
            "size_bytes": size_bytes,
            "encoding": "utf8",
            "content": content,
        }));
    };

    let raw_yaml = if crate::store::is_yaml_store_path(store_path)
        && let Ok(raw) = std::fs::read_to_string(store_path)
    {
        raw
    } else {
        let map = crate::store::build_unified_tachyon_yaml_map(data);
        crate::yaml_codec::to_yaml_string(&Value::Object(map))
    };
    let final_yaml = if include_secrets {
        raw_yaml
    } else {
        redact_recovery_yaml(&raw_yaml)
    };
    push_file("/etc/tachyon/tachyon.yaml", final_yaml);

    if let Ok(mut store_val) = serde_json::to_value(data) {
        if !include_secrets {
            redact_recovery_json(&mut store_val);
        }
        if let Ok(store_json) = serde_json::to_string_pretty(&store_val) {
            push_file("store.json", store_json);
        }
    }

    if let Ok(uci_raw) = std::fs::read_to_string("/etc/config/tachyon") {
        let final_uci = if include_secrets {
            uci_raw
        } else {
            redact_recovery_uci(&uci_raw)
        };
        push_file("/etc/config/tachyon", final_uci);
    }

    if let Ok(core_raw) = std::fs::read_to_string("/etc/tachyon-core/config.json") {
        let final_core = if include_secrets {
            core_raw
        } else if let Ok(mut parsed) = serde_json::from_str::<Value>(&core_raw) {
            redact_recovery_json(&mut parsed);
            serde_json::to_string_pretty(&parsed).unwrap_or(core_raw)
        } else {
            core_raw
        };
        push_file("/etc/tachyon-core/config.json", final_core);
    }

    let manifest_sha256 = compute_recovery_manifest_hash(&files);
    json!({
        "schema_version": 1,
        "created_at": crate::store::unix_now_secs(),
        "edition": crate::store::TACHYON_EDITION,
        "include_secrets": include_secrets,
        "files": files,
        "manifest_sha256": manifest_sha256,
    })
}

fn verify_recovery_bundle_payload(raw: &Value) -> Value {
    let bundle = raw.get("bundle").unwrap_or(raw);
    let mut errors: Vec<String> = Vec::new();
    let schema = bundle
        .get("schema_version")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if schema != 1 {
        errors.push(format!("Unsupported schema_version '{schema}'"));
    }
    let files = bundle
        .get("files")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if files.is_empty() {
        errors.push("Bundle contains no files".to_string());
    }
    for (idx, file) in files.iter().enumerate() {
        let path = file.get("path").and_then(Value::as_str).unwrap_or("");
        if path.is_empty() {
            errors.push(format!("File #{idx}: missing path"));
        }
        let Some(content) = file.get("content").and_then(Value::as_str) else {
            errors.push(format!("File '{path}': missing utf8 content"));
            continue;
        };
        let claimed_size = file.get("size_bytes").and_then(Value::as_u64);
        let actual_size = content.len() as u64;
        if claimed_size != Some(actual_size) {
            errors.push(format!(
                "File '{path}': size mismatch (claimed {claimed_size:?}, actual {actual_size})"
            ));
        }
        let claimed_sha = file.get("sha256").and_then(Value::as_str).unwrap_or("");
        let actual_sha = crypto_gen::sha256_bytes_hex(content.as_bytes());
        if !claimed_sha.eq_ignore_ascii_case(&actual_sha) {
            errors.push(format!("File '{path}': sha256 mismatch"));
        }
    }
    let expected_manifest = compute_recovery_manifest_hash(&files);
    let claimed_manifest = bundle
        .get("manifest_sha256")
        .and_then(Value::as_str)
        .unwrap_or("");
    let manifest_valid =
        !claimed_manifest.is_empty() && claimed_manifest.eq_ignore_ascii_case(&expected_manifest);
    if !manifest_valid {
        errors.push("manifest_sha256 mismatch".to_string());
    }
    let valid = errors.is_empty();
    json!({
        "ok": true,
        "valid": valid,
        "checked_files": files.len(),
        "manifest_valid": manifest_valid,
        "errors": errors,
    })
}

fn matches_connection_filter(
    conn: &Value,
    client_ip: &str,
    host: &str,
    outbound: &str,
    section: &str,
) -> bool {
    let meta = conn.get("metadata").and_then(Value::as_object);
    if !client_ip.is_empty() {
        let src_ip = meta
            .and_then(|m| m.get("sourceIP").and_then(Value::as_str))
            .unwrap_or("");
        if !src_ip.eq_ignore_ascii_case(client_ip) {
            return false;
        }
    }
    if !host.is_empty() {
        let host_needle = host.to_ascii_lowercase();
        let meta_host = meta
            .and_then(|m| m.get("host").and_then(Value::as_str))
            .unwrap_or("")
            .to_ascii_lowercase();
        let sniff_host = meta
            .and_then(|m| m.get("sniffHost").and_then(Value::as_str))
            .unwrap_or("")
            .to_ascii_lowercase();
        let dst_ip = meta
            .and_then(|m| m.get("destinationIP").and_then(Value::as_str))
            .unwrap_or("")
            .to_ascii_lowercase();
        if !meta_host.contains(&host_needle)
            && !sniff_host.contains(&host_needle)
            && !dst_ip.contains(&host_needle)
        {
            return false;
        }
    }
    if !outbound.is_empty() {
        let out_needle = outbound.to_ascii_lowercase();
        let chains = conn.get("chains").and_then(Value::as_array);
        let matched_chain = chains.is_some_and(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .any(|c| c.to_ascii_lowercase().contains(&out_needle))
        });
        if !matched_chain {
            return false;
        }
    }
    if !section.is_empty() {
        let sec_needle = section.to_ascii_lowercase();
        let rule = conn
            .get("rule")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        let rule_payload = conn
            .get("rulePayload")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        let chains = conn.get("chains").and_then(Value::as_array);
        let in_chains = chains.is_some_and(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .any(|c| c.to_ascii_lowercase().contains(&sec_needle))
        });
        if !rule.contains(&sec_needle) && !rule_payload.contains(&sec_needle) && !in_chains {
            return false;
        }
    }
    true
}

fn ip_or_mac_token_matches(token: &str, target_ip: &str, target_mac_opt: Option<&str>) -> bool {
    let clean = token.trim();
    if clean.is_empty() {
        return false;
    }
    if clean.eq_ignore_ascii_case(target_ip) {
        return true;
    }
    if let Some(mac) = target_mac_opt
        && !mac.is_empty()
        && clean.eq_ignore_ascii_case(mac)
    {
        return true;
    }
    if let (Ok(ip), Some(cidr)) = (
        target_ip.parse::<std::net::Ipv4Addr>(),
        crate::store::parse_ipv4_cidr(clean),
    ) {
        let ip_u32 = u32::from(ip);
        let (net, prefix_len) = cidr;
        let mask = if prefix_len == 0 {
            0
        } else if prefix_len >= 32 {
            u32::MAX
        } else {
            u32::MAX << (32 - prefix_len)
        };
        return (ip_u32 & mask) == (net & mask);
    }
    false
}

fn build_device_trace_sections(
    data: &crate::store::RouterStoreData,
    target_ip: &str,
    device_meta: Option<&crate::store::DeviceMeta>,
) -> Vec<Value> {
    let target_mac = device_meta.map(|m| m.mac.trim()).filter(|s| !s.is_empty());
    let mut out = Vec::new();
    for sec in &data.sections {
        if !sec.enabled {
            continue;
        }
        let excluded_directly = sec
            .excluded_ips
            .iter()
            .any(|t| ip_or_mac_token_matches(t, target_ip, target_mac));
        if excluded_directly {
            continue;
        }
        let mut excluded_by_cond = false;
        let sec_eff = sec.effective_source_macs();
        let mut targeted = sec
            .source_ip_cidr
            .iter()
            .chain(sec.fully_routed_ips.iter())
            .chain(sec_eff.iter())
            .any(|t| ip_or_mac_token_matches(t, target_ip, target_mac));
        let mut has_client_restriction = !sec.source_ip_cidr.is_empty()
            || !sec.fully_routed_ips.is_empty()
            || !sec.source_policies.is_empty();

        for cond_id in &sec.condition_refs {
            if let Some(cond) = data.conditions.iter().find(|c| &c.id == cond_id) {
                if cond
                    .exclude_client_ips
                    .iter()
                    .any(|t| ip_or_mac_token_matches(t, target_ip, target_mac))
                {
                    excluded_by_cond = true;
                    break;
                }
                if !cond.client_ips.is_empty()
                    || !cond.source_macs.is_empty()
                    || !cond.source_policies.is_empty()
                {
                    has_client_restriction = true;
                }
                let cond_eff = cond.effective_source_macs();
                if cond
                    .client_ips
                    .iter()
                    .chain(cond_eff.iter())
                    .any(|t| ip_or_mac_token_matches(t, target_ip, target_mac))
                {
                    targeted = true;
                }
            }
        }
        if excluded_by_cond {
            continue;
        }
        if has_client_restriction && !targeted {
            continue;
        }
        let scope = if targeted { "targeted" } else { "global" };
        let label = if sec.label.trim().is_empty() {
            sec.id.as_str()
        } else {
            sec.label.as_str()
        };
        out.push(json!({
            "id": sec.id,
            "label": label,
            "action": sec.action,
            "connection_type": sec.connection_type,
            "scope": scope,
            "outbound_source_refs": sec.outbound_source_refs,
            "outbound_group_ref": sec.outbound_group_ref,
        }));
    }
    out
}

fn resolve_device_trace_meta(
    existing: Option<&crate::store::DeviceMeta>,
    lan_dev: Option<&crate::sys_info::LanDevice>,
    target_ip: &str,
) -> Option<crate::store::DeviceMeta> {
    match (existing, lan_dev) {
        (Some(meta), dev_opt) => {
            let mut out = meta.clone();
            if out.ip.trim().is_empty() {
                out.ip = target_ip.to_string();
            }
            if let Some(dev) = dev_opt {
                if out.mac.trim().is_empty() && !dev.mac.trim().is_empty() {
                    out.mac = dev.mac.trim().to_string();
                }
                if out.custom_name.trim().is_empty() {
                    if !dev.custom_name.trim().is_empty() {
                        out.custom_name = dev.custom_name.trim().to_string();
                    } else if !dev.hostname.trim().is_empty() {
                        out.custom_name = dev.hostname.trim().to_string();
                    }
                }
            }
            Some(out)
        }
        (None, Some(dev)) => {
            let name = if !dev.custom_name.trim().is_empty() {
                dev.custom_name.trim().to_string()
            } else {
                dev.hostname.trim().to_string()
            };
            Some(crate::store::DeviceMeta {
                ip: target_ip.to_string(),
                mac: dev.mac.trim().to_string(),
                custom_name: name,
                qos_profile: "normal".to_string(),
                ..Default::default()
            })
        }
        (None, None) => None,
    }
}

fn match_by_id_or_prefix<'a, T, F>(
    items: &'a [T],
    rest: &'a str,
    get_id: F,
) -> Option<(&'a T, &'a str)>
where
    F: Fn(&T) -> &str,
{
    let mut best: Option<(&'a T, usize, &'a str)> = None;
    for item in items {
        let id = get_id(item);
        if id.is_empty() {
            continue;
        }
        let tail_opt = if rest == id {
            Some("")
        } else {
            rest.strip_prefix(id).and_then(|s| s.strip_prefix('-'))
        };
        if let Some(tail) = tail_opt
            && best.is_none_or(|(_, len, _)| id.len() > len)
        {
            best = Some((item, id.len(), tail));
        }
    }
    best.map(|(item, _, tail)| (item, tail))
}

fn resolve_outbound_label(data: &crate::store::RouterStoreData, tag: &str) -> String {
    let trimmed = tag.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "direct" | "direct-out" => return "Direct".to_string(),
        "block" | "reject" | "block-out" => return "Block".to_string(),
        "dns" | "dns-out" => return "DNS".to_string(),
        _ => {}
    }

    if let Some(rest) = trimmed.strip_prefix("sec-")
        && let Some((sec, _)) = match_by_id_or_prefix(&data.sections, rest, |s| s.id.as_str())
    {
        return if sec.label.trim().is_empty() {
            sec.id.clone()
        } else {
            sec.label.trim().to_string()
        };
    }

    if let Some(rest) = trimmed.strip_prefix("bal-") {
        if let Some((sec, bal_part)) =
            match_by_id_or_prefix(&data.sections, rest, |s| s.id.as_str())
        {
            let sec_label = if sec.label.trim().is_empty() {
                sec.id.as_str()
            } else {
                sec.label.trim()
            };
            if bal_part == "auto-failover" {
                return format!("{sec_label} (Auto)");
            }
            if let Some((bal, _)) =
                match_by_id_or_prefix(&data.balancers, bal_part, |b| b.id.as_str())
            {
                let bal_name = if bal.name.trim().is_empty() {
                    bal.id.as_str()
                } else {
                    bal.name.trim()
                };
                return format!("{sec_label} · {bal_name}");
            }
            return sec_label.to_string();
        }
        if let Some((bal, _)) = match_by_id_or_prefix(&data.balancers, rest, |b| b.id.as_str()) {
            return if bal.name.trim().is_empty() {
                bal.id.clone()
            } else {
                bal.name.trim().to_string()
            };
        }
    }

    if let Some(rest) = trimmed.strip_prefix("grp-")
        && let Some((grp, _)) =
            match_by_id_or_prefix(&data.outbound_groups, rest, |g| g.id.as_str())
    {
        return if grp.name.trim().is_empty() {
            grp.id.clone()
        } else {
            grp.name.trim().to_string()
        };
    }

    for pfx in [
        "srv-",
        "src-",
        "wg-",
        "awg-",
        "warp-",
        "wdtt-",
        "fptn-",
        "tailscale-",
        "mtproto-",
        "tor-",
        "iface-",
        "desync-",
    ] {
        if let Some(rest) = trimmed.strip_prefix(pfx)
            && let Some((src, _)) =
                match_by_id_or_prefix(&data.outbound_sources, rest, |s| s.id.as_str())
        {
            return if src.name.trim().is_empty() {
                src.id.clone()
            } else {
                src.name.trim().to_string()
            };
        }
    }

    if let Some(src) = data.outbound_sources.iter().find(|s| {
        s.id == trimmed
            || (!s.source_type.trim().is_empty()
                && trimmed == format!("{}-{}", s.source_type.trim(), s.id))
    }) {
        return if src.name.trim().is_empty() {
            src.id.clone()
        } else {
            src.name.trim().to_string()
        };
    }
    if let Some(grp) = data
        .outbound_groups
        .iter()
        .find(|g| g.id == trimmed || g.name == trimmed)
    {
        return if grp.name.trim().is_empty() {
            grp.id.clone()
        } else {
            grp.name.trim().to_string()
        };
    }

    trimmed.to_string()
}

fn is_trace_inbound_chain_tag(tag: &str) -> bool {
    tag.starts_with("tproxy-")
        || tag.starts_with("tun-")
        || tag.starts_with("mixed-")
        || tag.starts_with("redirect-")
        || tag.starts_with("srv-")
        || tag.ends_with("-in")
}

fn extract_trace_connection_labels(
    data: &crate::store::RouterStoreData,
    chains: &[String],
) -> (String, String, String) {
    let outbound = chains
        .last()
        .cloned()
        .unwrap_or_else(|| "DIRECT".to_string());
    if chains.len() > 1 {
        let route_tag = chains
            .iter()
            .find(|c| !is_trace_inbound_chain_tag(c))
            .cloned()
            .unwrap_or_else(|| outbound.clone());
        let outbound_label = resolve_outbound_label(data, &route_tag);
        let final_node = if route_tag != outbound {
            resolve_outbound_label(data, &outbound)
        } else {
            String::new()
        };
        (outbound, outbound_label, final_node)
    } else {
        let outbound_label = resolve_outbound_label(data, &outbound);
        (outbound, outbound_label, String::new())
    }
}

fn effective_device_qos_fields(
    meta: &crate::store::DeviceMeta,
    now_unix: i64,
) -> (String, String, i64, u32, i64) {
    let raw_profile = if meta.qos_profile.trim().is_empty() {
        "normal".to_string()
    } else {
        meta.qos_profile.trim().to_ascii_lowercase()
    };
    let raw_base = meta.qos_base_profile.trim().to_ascii_lowercase();
    if raw_profile == "boost" {
        if meta.qos_boost_until == 0 {
            return ("boost".to_string(), raw_base, 0, 0, 0);
        }
        if meta.qos_boost_until > now_unix {
            return (
                "boost".to_string(),
                raw_base,
                meta.qos_boost_until,
                meta.qos_boost_duration_mins,
                meta.qos_boost_until - now_unix,
            );
        }
        let restored = if !raw_base.is_empty()
            && raw_base != "boost"
            && matches!(raw_base.as_str(), "normal" | "gaming" | "bulk")
        {
            raw_base
        } else {
            "normal".to_string()
        };
        return (restored, String::new(), 0, 0, 0);
    }
    (raw_profile, String::new(), 0, 0, 0)
}

fn build_device_qos_info(
    device_meta: Option<&crate::store::DeviceMeta>,
    now_unix: i64,
    runtime: Value,
) -> Value {
    match device_meta {
        Some(meta) => {
            let (profile, base_profile, boost_until, boost_duration_mins, remaining_secs) =
                effective_device_qos_fields(meta, now_unix);
            json!({
                "profile": profile,
                "base_profile": base_profile,
                "boost_until": boost_until,
                "boost_duration_mins": boost_duration_mins,
                "remaining_secs": remaining_secs,
                "runtime": runtime,
            })
        }
        None => json!({
            "profile": "normal",
            "base_profile": "",
            "boost_until": 0,
            "boost_duration_mins": 0,
            "remaining_secs": 0,
            "runtime": runtime,
        }),
    }
}

fn apply_device_qos_mutation(
    entry: &mut crate::store::DeviceMeta,
    ip: &str,
    profile: &str,
    duration_mins: i64,
    now_unix: i64,
) -> i64 {
    entry.ip = ip.to_string();
    if profile == "boost" {
        if !entry.qos_profile.eq_ignore_ascii_case("boost") {
            let prev = entry.qos_profile.trim().to_ascii_lowercase();
            entry.qos_base_profile = if matches!(prev.as_str(), "normal" | "gaming" | "bulk") {
                prev
            } else {
                "normal".to_string()
            };
        } else if entry.qos_base_profile.trim().is_empty() {
            entry.qos_base_profile = "normal".to_string();
        }
        entry.qos_profile = "boost".to_string();
        entry.qos_boost_duration_mins = duration_mins.max(0) as u32;
        entry.qos_boost_until = if duration_mins > 0 {
            now_unix.saturating_add(duration_mins * 60)
        } else {
            0
        };
        entry.qos_boost_until
    } else {
        entry.qos_profile = profile.to_string();
        entry.qos_base_profile.clear();
        entry.qos_boost_duration_mins = 0;
        entry.qos_boost_until = 0;
        0
    }
}

fn derp_cache_status_json(cache: Option<&crate::net_stack::TailscaleDerpCache>) -> Value {
    match cache {
        Some(c) => json!({
            "present": true,
            "updated_at": c.updated_at,
            "ipv4_count": c.ipv4.len(),
            "ipv6_count": c.ipv6.len(),
            "stun_ports": c.stun_ports,
            "last_error": c.last_error,
        }),
        None => json!({
            "present": false,
            "updated_at": 0,
            "ipv4_count": 0,
            "ipv6_count": 0,
            "stun_ports": [],
            "last_error": "",
        }),
    }
}

#[cfg(feature = "server-inbounds")]
#[derive(Debug, Clone)]
struct BatchIdempotencyEntry {
    body_sha256: String,
    status: u16,
    response: Value,
    created_at: u64,
}

#[cfg(feature = "server-inbounds")]
#[derive(Debug, Clone)]
struct BatchOpError {
    status: u16,
    op_index: usize,
    server_id: String,
    client_id: String,
    error: String,
}

#[cfg(feature = "server-inbounds")]
#[derive(Debug, Clone)]
struct BatchRevocationTarget {
    inbound_tag: String,
    user: String,
}

#[cfg(feature = "server-inbounds")]
fn batch_idempotency_store()
-> &'static std::sync::Mutex<std::collections::HashMap<String, BatchIdempotencyEntry>> {
    static STORE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, BatchIdempotencyEntry>>,
    > = std::sync::OnceLock::new();
    STORE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

#[cfg(feature = "server-inbounds")]
fn lookup_batch_idempotency(key: &str, now_unix: u64) -> Option<BatchIdempotencyEntry> {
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
fn save_batch_idempotency(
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
fn apply_server_client_batch_operations(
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
async fn execute_server_clients_batch_json(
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
async fn handle_server_clients_batch(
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

#[cfg(test)]
mod p5_api_contract_tests {
    use super::*;

    #[test]
    fn test_p5_e3_section_save_preserves_active_selected_tag_when_omitted() {
        let prev = RoutingSection {
            id: "sec_1".into(),
            label: "Old".into(),
            active_selected_tag: "NL-Fast-01".into(),
            ..Default::default()
        };
        let updated =
            apply_section_save_payload(Some(&prev), br#"{"id":"sec_1","label":"Renamed"}"#)
                .expect("partial section save succeeds");
        assert_eq!(updated.label, "Renamed");
        assert_eq!(updated.active_selected_tag, "NL-Fast-01");
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_server_clients_batch_cas_dry_run_idempotency_and_atomicity() {
        std::thread::Builder::new()
            .name("api-batch-test".to_string())
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                rt.block_on(Box::pin(async move {
                    let tmp_dir = std::env::temp_dir().join(format!(
                        "tachyon_batch_api_test_{}_{}",
                        std::process::id(),
                        crate::store::unix_now_secs()
                    ));
                    let _ = std::fs::remove_dir_all(&tmp_dir);
                    std::fs::create_dir_all(&tmp_dir).unwrap();
                    let store_path = tmp_dir.join("store.json");
                    let rulesets_dir = tmp_dir.join("live_rulesets");
                    std::fs::create_dir_all(&rulesets_dir).unwrap();

                    let mut data = RouterStoreData::default();
                    data.settings.rulesets_dir = rulesets_dir.to_string_lossy().into_owned();
                    data.servers = vec![
                        crate::store::InboundServer {
                            id: "s1".into(),
                            label: "VLESS 1".into(),
                            enabled: true,
                            protocol: "vless".into(),
                            listen_port: 8443,
                            ..Default::default()
                        },
                        crate::store::InboundServer {
                            id: "s2".into(),
                            label: "Trojan 2".into(),
                            enabled: true,
                            protocol: "trojan".into(),
                            listen_port: 9443,
                            ..Default::default()
                        },
                    ];
                    let state = AppState::load_or_create(store_path).unwrap();
                    *state.data.write().await = data;
                    let core = Arc::new(CoreManager::new(Arc::clone(&state)));

                    let gen0 = state.store_generation();

                    // 1. All-or-nothing: 2nd op references missing server -> 1st op is NOT persisted.
                    let bad_body = serde_json::to_vec(&json!({
                        "operations": [
                            {"op": "upsert", "server_id": "s1", "client": {"id": "c1", "name": "alice"}},
                            {"op": "upsert", "server_id": "missing", "client": {"id": "c2", "name": "bob"}}
                        ]
                    }))
                    .unwrap();
                    let (st, resp) =
                        Box::pin(execute_server_clients_batch_json(&state, &core, &bad_body, None))
                            .await;
                    assert_eq!(st, 404, "{resp}");
                    assert_eq!(resp["op_index"], json!(1));
                    assert_eq!(state.store_generation(), gen0);
                    assert!(state.data.read().await.servers[0].clients.is_empty());

                    // 2. CAS mismatch -> 409 without mutating store.
                    let cas_body = serde_json::to_vec(&json!({
                        "expected_generation": gen0 + 99,
                        "operations": [
                            {"op": "upsert", "server_id": "s1", "client": {"id": "c1", "name": "alice"}}
                        ]
                    }))
                    .unwrap();
                    let (st, resp) =
                        Box::pin(execute_server_clients_batch_json(&state, &core, &cas_body, None))
                            .await;
                    assert_eq!(st, 409, "{resp}");
                    assert_eq!(state.store_generation(), gen0);

                    // 3. Dry-run -> succeeds, does not change generation or store, leaves live rulesets_dir empty.
                    let dry_body = serde_json::to_vec(&json!({
                        "dry_run": true,
                        "expected_generation": gen0,
                        "operations": [
                            {"op": "upsert", "server_id": "s1", "client": {"id": "c1", "name": "alice"}},
                            {"op": "upsert", "server_id": "s2", "client": {"id": "c2", "name": "bob"}}
                        ]
                    }))
                    .unwrap();
                    let (st, resp) =
                        Box::pin(execute_server_clients_batch_json(&state, &core, &dry_body, None))
                            .await;
                    assert_eq!(st, 200, "{resp}");
                    assert_eq!(resp["commit_status"], json!("dry_run"));
                    assert_eq!(state.store_generation(), gen0);
                    assert!(state.data.read().await.servers[0].clients.is_empty());
                    assert_eq!(std::fs::read_dir(&rulesets_dir).unwrap().count(), 0);

                    // 4. Multi-inbound live commit with idempotency_key -> 1 generation increment.
                    let key = format!("batch-test-{}", crate::store::unix_now_secs());
                    let ok_body = serde_json::to_vec(&json!({
                        "idempotency_key": key,
                        "expected_generation": gen0,
                        "operations": [
                            {"op": "upsert", "server_id": "s1", "client": {"id": "c1", "name": "alice"}},
                            {"op": "upsert", "server_id": "s2", "client": {"id": "c2", "name": "bob"}}
                        ]
                    }))
                    .unwrap();
                    let (st, resp) =
                        Box::pin(execute_server_clients_batch_json(&state, &core, &ok_body, None))
                            .await;
                    assert_eq!(st, 200, "{resp}");
                    assert_eq!(resp["commit_status"], json!("committed"));
                    assert_eq!(resp["replayed"], json!(false));
                    let gen1 = state.store_generation();
                    assert_eq!(gen1, gen0 + 1);
                    assert_eq!(state.data.read().await.servers[0].clients.len(), 1);
                    assert_eq!(state.data.read().await.servers[1].clients.len(), 1);

                    // 5. Idempotency replay with same body -> replayed=true, generation unchanged.
                    let (st, resp) =
                        Box::pin(execute_server_clients_batch_json(&state, &core, &ok_body, None))
                            .await;
                    assert_eq!(st, 200, "{resp}");
                    assert_eq!(resp["replayed"], json!(true));
                    assert_eq!(state.store_generation(), gen1);
                    assert!(
                        lookup_batch_idempotency(&key, crate::store::unix_now_secs().max(0) as u64)
                            .is_some()
                    );

                    // 6. Idempotency conflict with different body -> 409.
                    let conflict_body = serde_json::to_vec(&json!({
                        "idempotency_key": key,
                        "operations": [
                            {"op": "upsert", "server_id": "s1", "client": {"id": "c3", "name": "carol"}}
                        ]
                    }))
                    .unwrap();
                    let (st, resp) = Box::pin(execute_server_clients_batch_json(
                        &state,
                        &core,
                        &conflict_body,
                        None,
                    ))
                    .await;
                    assert_eq!(st, 409, "{resp}");
                    assert_eq!(resp["error"], json!("idempotency_key_conflict"));

                    let _ = std::fs::remove_dir_all(&tmp_dir);
                }));
            })
            .unwrap()
            .join()
            .unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe_result(
        preset: &str,
        success: bool,
        latency_ms: u32,
    ) -> diagnostics::FuzzerStrategyResult {
        diagnostics::FuzzerStrategyResult {
            preset: preset.to_owned(),
            label: preset.to_owned(),
            success,
            latency_ms,
        }
    }

    #[test]
    fn test_fuzzer_response_no_success() {
        for results in [vec![], vec![probe_result("adaptive", false, 0)]] {
            let data = fuzzer_response(&results);
            assert_eq!(data.get("recommended_preset"), Some(&Value::Null));
            assert_eq!(data.get("best_latency_ms"), Some(&Value::Null));
            assert_eq!(data["results"], json!(results));
            assert_eq!(data["strategies"], data["results"]);
        }
    }

    #[test]
    fn test_fuzzer_response_best_success_preserves_order() {
        let results = [
            probe_result("adaptive", false, 0),
            probe_result("tls_split", true, 60),
            probe_result("multisplit", true, 12),
            probe_result("disorder", true, 12),
        ];
        let data = fuzzer_response(&results);
        assert_eq!(data["recommended_preset"], "multisplit");
        assert_eq!(data["best_latency_ms"], 12);
        assert_eq!(data["results"], json!(results));
        assert_eq!(data["strategies"], data["results"]);
    }

    #[cfg(feature = "monitoring-full")]
    #[test]
    fn test_config_plan_candidate_current_queries() {
        for (method, body) in [
            ("GET", b"ignored".as_slice()),
            ("POST", b""),
            ("POST", b"{}"),
        ] {
            assert!(parse_config_plan_candidate(method, body).unwrap().is_none());
        }
    }

    #[cfg(feature = "monitoring-full")]
    #[test]
    fn test_config_plan_candidate_rejects_malformed_input() {
        for body in [
            b"{".as_slice(),
            b"null",
            b"[]",
            b"{\"candidate\":null}",
            b"{\"candidate\":{}}",
            b"{\"sections\":[]}",
        ] {
            assert!(parse_config_plan_candidate("POST", body).is_err());
        }
    }

    #[cfg(feature = "monitoring-full")]
    #[test]
    fn test_config_plan_candidate_preserves_raw_and_wrapped_store() {
        let mut store = RouterStoreData::default();
        store.settings.listen_port = 11999;
        let value = serde_json::to_value(&store).unwrap();
        let mut raw_with_extra_field = value.clone();
        raw_with_extra_field["candidate"] = Value::Null;
        for input in [
            value.clone(),
            json!({"candidate": value}),
            raw_with_extra_field,
        ] {
            let body = serde_json::to_vec(&input).unwrap();
            let parsed = parse_config_plan_candidate("POST", &body).unwrap().unwrap();
            assert_eq!(parsed.settings.listen_port, 11999);
        }
    }

    fn set_telegram_router_name(store: &mut RouterStoreData, name: &str) {
        #[cfg(feature = "tg-bot")]
        {
            store.telegram.router_name = name.to_string();
        }
        #[cfg(not(feature = "tg-bot"))]
        {
            store.telegram["router_name"] = serde_json::Value::String(name.to_string());
        }
    }

    #[test]
    fn test_discovery_router_name_priority_and_fallback() {
        let mut store = RouterStoreData::default();
        set_telegram_router_name(&mut store, "Telegram Router");
        store.settings.server_subscription_title = "Subscription Title".to_string();
        assert_eq!(
            discovery_router_name(&store).as_deref(),
            Some("Telegram Router")
        );

        set_telegram_router_name(&mut store, "");
        assert_eq!(
            discovery_router_name(&store).as_deref(),
            Some("Subscription Title")
        );

        store.settings.server_subscription_title.clear();
        assert_eq!(discovery_router_name(&store), None);
    }

    #[test]
    fn test_is_trusted_lan_ip_strict_v4_and_v6() {
        assert!(is_trusted_lan_ip("127.0.0.1"));
        assert!(is_trusted_lan_ip("::1"));
        assert!(is_trusted_lan_ip("localhost"));
        assert!(is_trusted_lan_ip("192.168.1.50"));
        assert!(is_trusted_lan_ip("10.0.0.5"));
        assert!(is_trusted_lan_ip("172.16.0.1"));
        assert!(is_trusted_lan_ip("172.31.255.254"));
        assert!(is_trusted_lan_ip("fe80::1"));
        assert!(is_trusted_lan_ip("[fe80::1%br-lan]:1234"));
        assert!(is_trusted_lan_ip("fd00::1"));
        assert!(is_trusted_lan_ip("::ffff:192.168.1.1"));

        // Must NOT match public IPs (including previous "172.2" prefix bug)
        assert!(!is_trusted_lan_ip("172.2.0.1"));
        assert!(!is_trusted_lan_ip("172.200.1.1"));
        assert!(!is_trusted_lan_ip("172.15.255.254"));
        assert!(!is_trusted_lan_ip("172.32.0.1"));
        assert!(!is_trusted_lan_ip("2001:4860:4860::8888"));
        assert!(!is_trusted_lan_ip("100.64.0.1"));
        assert!(!is_trusted_lan_ip(""));
    }

    #[test]
    fn test_tailscale_web_access_auto_on_off_and_cgnat_isolation() {
        use std::net::IpAddr;

        let ts_v4: IpAddr = "100.64.12.34".parse().unwrap();
        let ts_v4_mapped: IpAddr = "::ffff:100.100.100.100".parse().unwrap();
        let ts_v6: IpAddr = "fd7a:115c:a1e0::1234".parse().unwrap();
        let public_v4: IpAddr = "8.8.8.8".parse().unwrap();
        let local_ts: Option<IpAddr> = Some("100.64.0.2".parse().unwrap());
        let local_lan: Option<IpAddr> = Some("192.168.1.1".parse().unwrap());
        let local_wan: Option<IpAddr> = Some("198.51.100.10".parse().unwrap());

        // Auto rejects WAN CGNAT when no Tailscale interface, config, or firewall zone exists
        assert!(!is_tailscale_peer_trusted(
            ts_v4, local_ts, "auto", false, false, false
        ));
        assert!(!is_tailscale_peer_trusted(
            ts_v4_mapped,
            local_ts,
            "auto",
            false,
            false,
            false
        ));

        // Auto trusts Tailscale v4 & v6 when active interface, enabled Tailscale, or firewall zone is present
        assert!(is_tailscale_peer_trusted(
            ts_v4, local_ts, "auto", true, false, false
        ));
        assert!(is_tailscale_peer_trusted(
            ts_v4, local_lan, "auto", false, true, false
        ));
        assert!(is_tailscale_peer_trusted(
            ts_v6, local_ts, "auto", false, false, true
        ));

        // Auto still rejects when the socket local endpoint is a public WAN IP
        assert!(!is_tailscale_peer_trusted(
            ts_v4, local_wan, "auto", true, true, true
        ));

        // Explicit Off blocks even active Tailscale peers; explicit On trusts subnet peers
        assert!(!is_tailscale_peer_trusted(
            ts_v4, local_ts, "0", true, true, true
        ));
        assert!(!is_tailscale_peer_trusted(
            ts_v6, local_ts, "0", true, true, true
        ));
        assert!(is_tailscale_peer_trusted(
            ts_v4, local_lan, "1", false, false, false
        ));

        // Public IPs never match Tailscale trust in any mode
        assert!(!is_tailscale_peer_trusted(
            public_v4, local_ts, "1", true, true, true
        ));

        // Firewall zone detector
        let fw_with_ts = "config zone\n\toption name 'tailscale'\n\tlist device 'tailscale0'\n";
        let fw_without_ts = "config zone\n\toption name 'lan'\n\tlist network 'lan'\n";
        assert!(has_tailscale_firewall_zone_in(Some(fw_with_ts)));
        assert!(!has_tailscale_firewall_zone_in(Some(fw_without_ts)));
        assert!(!has_tailscale_firewall_zone_in(None));
    }

    #[test]
    fn test_settings_save_validates_and_normalizes_ipv6_fakeip_tun_and_dns_strategy() {
        let base = crate::store::GlobalSettings::default();
        let ok_payload = json!({
            "ipv6_mode": "tunnel_over_v4",
            "dns_strategy": "prefer_ipv6",
            "tailscale_web_access": "on",
            "fakeip_inet4_range": "198.18.0.0/16",
            "fakeip_inet6_range": "fd10::/48",
            "tun_inet4": "172.16.250.1/30",
            "tun_inet6": "fd20::1/126"
        });
        let updated = apply_settings_save_payload(&base, &ok_payload).expect("valid settings");
        assert_eq!(updated.ipv6_mode, "tunnel_over_v4");
        assert_eq!(updated.dns_strategy, "prefer_ipv6");
        assert_eq!(updated.tailscale_web_access, "1");
        assert_eq!(updated.fakeip_inet4_range, "198.18.0.0/16");
        assert_eq!(updated.fakeip_inet6_range, "fd10::/48");
        assert_eq!(updated.tun_inet4, "172.16.250.1/30");
        assert_eq!(updated.tun_inet6, "fd20::1/126");

        assert!(apply_settings_save_payload(&base, &json!({"ipv6_mode": "invalid_v6"})).is_err());
        assert!(
            apply_settings_save_payload(&base, &json!({"tailscale_web_access": "invalid_ts"}))
                .is_err()
        );
        assert!(apply_settings_save_payload(&base, &json!({"dns_strategy": "bogus"})).is_err());
        assert!(
            apply_settings_save_payload(&base, &json!({"fakeip_inet4_range": "999.0.0.0/15"}))
                .is_err()
        );
        assert!(
            apply_settings_save_payload(
                &base,
                &json!({
                    "fakeip_inet6_range": "fc00::/18",
                    "tun_inet6": "fc00::1/126"
                })
            )
            .is_err()
        );
    }

    #[test]
    fn test_settings_save_maps_ui_disable_quic_enum_and_rejects_unknown_value() {
        let base = crate::store::GlobalSettings::default();

        // The UI enum is the canonical value for this key; it must map onto the
        // boolean flag plus `disable_quic_mode` instead of failing the whole schema.
        let tunneled = apply_settings_save_payload(&base, &json!({"disable_quic": "tunneled"}))
            .expect("UI enum value must be accepted");
        assert!(tunneled.disable_quic);
        assert_eq!(tunneled.disable_quic_mode, "tunneled");

        let off = apply_settings_save_payload(&base, &json!({"disable_quic": "off"}))
            .expect("UI off value must be accepted");
        assert!(!off.disable_quic);
        assert_eq!(off.disable_quic_mode, "off");

        // Point rejection: the error names the offending field and no value is written.
        let err = apply_settings_save_payload(&base, &json!({"disable_quic": "sometimes"}))
            .expect_err("unknown enum value must be rejected");
        assert!(
            err.contains("disable_quic"),
            "error must name the field: {err}"
        );

        let err = apply_settings_save_payload(&base, &json!({"disable_quic_mode": 5}))
            .expect_err("non-string mode must be rejected");
        assert!(
            err.contains("disable_quic_mode"),
            "error must name the field: {err}"
        );

        assert!(!base.disable_quic, "current settings must stay unchanged");
        assert_eq!(base.disable_quic_mode, "off");
    }

    #[test]
    fn test_section_guest_mode_and_vpn_uri_save_validation() {
        let mut prev_sec = RoutingSection {
            id: "Main".to_string(),
            ipv6_support: "auto".to_string(),
            ..Default::default()
        };
        let without_field = br#"{"id":"Main","label":"Main","action":"proxy"}"#;
        let preserved =
            apply_section_save_payload(Some(&prev_sec), without_field).expect("preserve");
        assert_eq!(preserved.ipv6_support, "auto");

        let explicit_one = br#"{"id":"Main","ipv6_support":"1"}"#;
        prev_sec = apply_section_save_payload(Some(&preserved), explicit_one).expect("explicit 1");
        assert_eq!(prev_sec.ipv6_support, "1");

        let invalid_v6 = br#"{"id":"Main","ipv6_support":"prefer_v6"}"#;
        assert!(apply_section_save_payload(Some(&prev_sec), invalid_v6).is_err());

        #[cfg(feature = "parental")]
        {
            let gm_false = apply_guest_mode_save_payload(
                &GuestModeConfig::default(),
                br#"{"enabled":true,"allow_proxy":false,"guest_devices":[" 192.168.4.5 "]}"#,
            )
            .expect("guest allow_proxy=false");
            assert!(!gm_false.allow_proxy);
            assert_eq!(gm_false.guest_devices, vec!["192.168.4.5"]);

            // Omitted allow_proxy in subsequent partial save must preserve allow_proxy=false
            let gm_preserved =
                apply_guest_mode_save_payload(&gm_false, br#"{"isolate_lan":false}"#)
                    .expect("preserve allow_proxy");
            assert!(!gm_preserved.allow_proxy);
            assert!(!gm_preserved.isolate_lan);
        }

        // Broken vpn:// link returns structured error from diagnose_amnezia_vpn_uri
        let bad_links = vec!["vpn://not-valid-base64-payload!!!".to_string()];
        assert!(validate_source_proxy_links(&bad_links).is_err());
        let plain_links =
            vec!["vless://11111111-1111-1111-1111-111111111111@1.2.3.4:443#DE".to_string()];
        assert!(validate_source_proxy_links(&plain_links).is_ok());
    }

    #[test]
    fn test_cgi_tachyon_sub_route_and_host_resolution() {
        assert_eq!(
            extract_router_sub_parts("/sub/tok123/client1", ""),
            Some(("tok123", Some("client1")))
        );
        assert_eq!(
            extract_router_sub_parts("/sub/tok123", ""),
            Some(("tok123", None))
        );
        assert_eq!(
            extract_router_sub_token("/sub/tok123/client1", ""),
            Some("tok123")
        );
        assert_eq!(
            extract_router_sub_token("/cgi-bin/tachyon-sub/tok123", "format=plain"),
            Some("tok123")
        );
        assert_eq!(
            extract_router_sub_token("/cgi-bin/tachyon-sub", "token=tok123&format=plain"),
            Some("tok123")
        );
        assert_eq!(
            extract_router_sub_token("/other/path", "token=tok123"),
            None
        );

        #[cfg(feature = "server-inbounds")]
        {
            let mut d = RouterStoreData::default();
            d.settings.server_subscription_host = "192.168.1.205".to_string();
            assert_eq!(
                resolve_effective_sub_host(&d, Some("127.0.0.1:1680")).as_deref(),
                Some("192.168.1.205")
            );
            assert_eq!(
                resolve_effective_sub_host(&d, Some("router.example.org:1680")).as_deref(),
                Some("192.168.1.205")
            );

            d.settings.server_subscription_host.clear();
            assert_eq!(
                resolve_effective_sub_host(&d, Some("10.0.0.1:1680")).as_deref(),
                Some("10.0.0.1:1680")
            );
        }
    }

    #[tokio::test]
    async fn test_remediation_execute_requires_confirmation_for_config_change() {
        let dir = std::env::temp_dir().join(format!("tachyon-api-rem-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
        let core = CoreManager::new(Arc::clone(&state));

        let unconfirmed = Box::pin(execute_remediation_plan(
            &state,
            &core,
            &json!({
                "dry_run": false,
                "confirm_high_risk": false,
                "steps": [{ "fix_id": "switch_to_doh" }]
            }),
        ))
        .await;
        assert_eq!(unconfirmed["ok"], false);
        assert_eq!(unconfirmed["results"][0]["requires_confirmation"], true);
        assert_eq!(unconfirmed["results"][0]["risk_tier"], "config_change");

        let dry = Box::pin(execute_remediation_plan(
            &state,
            &core,
            &json!({
                "dry_run": true,
                "steps": [{ "fix_id": "switch_to_doh" }, { "fix_id": "trim_core_memory" }]
            }),
        ))
        .await;
        assert_eq!(dry["ok"], true);
        assert_eq!(dry["results"].as_array().unwrap().len(), 2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "config-history")]
    #[tokio::test]
    async fn test_config_history_rollback_restores_store_and_records_rollback_revision() {
        #[inline(never)]
        fn clone_store_boxed(src: &RouterStoreData) -> Box<RouterStoreData> {
            Box::new(src.clone())
        }

        Box::pin(async move {
            let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
            let dir = std::env::temp_dir().join(format!("tachyon-api-hist-{}", std::process::id()));
            let hist_dir = dir.join("history");
            let _ = std::fs::remove_dir_all(&dir);
            let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
            let core = CoreManager::new(Arc::clone(&state));
            core.set_manual_stop(true);

            let (initial_mtu, mut next_store) = {
                let guard = state.data.read().await;
                (guard.settings.tun_mtu, clone_store_boxed(&guard))
            };
            next_store.settings.tun_mtu = 1380;
            transaction::commit_transaction_boxed_in_history_dir(
                &state,
                next_store,
                "save",
                Some(hist_dir.clone()),
            )
            .await
            .expect("commit changed store");
            assert_eq!(state.data.read().await.settings.tun_mtu, 1380);

            let rev_list = config_history::list_revisions_in(&hist_dir);
            assert_eq!(rev_list.len(), 1);
            let rev_id = rev_list[0].id.clone();

            let body = serde_json::to_vec(&json!({ "id": rev_id })).unwrap();
            let (status, resp) =
                rollback_config_history_boxed(&state, &core, &body, Some(hist_dir.clone())).await;
            assert_eq!(status, 200);
            assert_eq!(resp["ok"], true);
            assert_eq!(resp["restored_id"], rev_id);
            assert_eq!(resp["lkg"], false);
            assert_eq!(state.data.read().await.settings.tun_mtu, initial_mtu);

            let after_rb_list = config_history::list_revisions_in(&hist_dir);
            assert!(
                after_rb_list.iter().any(|r| r.source == "rollback"),
                "expected a 'rollback' revision to be recorded: {:?}",
                after_rb_list
            );

            // Verify LKG rollback path too
            let lkg_snap = {
                let guard = state.data.read().await;
                clone_store_boxed(&guard)
            };
            transaction::promote_to_known_good(&state.lkg_path, &lkg_snap).unwrap();
            let mut drifted = lkg_snap;
            drifted.settings.tun_mtu = 1412;
            transaction::commit_transaction_boxed_in_history_dir(
                &state,
                drifted,
                "save",
                Some(hist_dir.clone()),
            )
            .await
            .expect("commit drifted store");
            let lkg_body = serde_json::to_vec(&json!({ "target": "lkg" })).unwrap();
            let (lkg_status, lkg_resp) =
                rollback_config_history_boxed(&state, &core, &lkg_body, Some(hist_dir.clone()))
                    .await;
            assert_eq!(lkg_status, 200);
            assert_eq!(lkg_resp["lkg"], true);
            assert_eq!(state.data.read().await.settings.tun_mtu, initial_mtu);
            assert!(!state.live.read().await.lkg_observing);

            let final_revs = config_history::list_revisions_in(&hist_dir);
            assert_eq!(final_revs[0].source, "rollback");
            assert_eq!(final_revs[0].status, "working");

            let _ = std::fs::remove_dir_all(&dir);
        })
        .await;
    }

    #[cfg(feature = "parental")]
    #[test]
    fn test_guest_mode_panel_access_zero_trust_and_selected() {
        use std::collections::HashMap;

        let mut gm = crate::store::GuestModeConfig {
            enabled: true,
            mode: "inverted".to_string(),
            block_router_admin: true,
            ..Default::default()
        };

        // Empty trusted_devices must not cause self-lockout
        assert!(!is_peer_blocked_by_guest_mode(
            &gm,
            "192.168.1.99",
            None,
            false
        ));

        gm.trusted_devices = vec![
            "192.168.1.50".to_string(),
            "10.10.0.0/24".to_string(),
            "aa:bb:cc:dd:ee:11".to_string(),
        ];

        // Zero-Trust: untrusted LAN IPv4 / IPv4-mapped / IPv6 blocked
        assert!(is_peer_blocked_by_guest_mode(
            &gm,
            "192.168.1.99",
            None,
            false
        ));
        assert!(is_peer_blocked_by_guest_mode(
            &gm,
            "::ffff:192.168.1.99",
            None,
            false
        ));
        assert!(is_peer_blocked_by_guest_mode(&gm, "fd00::99", None, false));

        // Trusted IP, CIDR, IPv4-mapped trusted IP, and MAC via ARP/DHCP/registry allowed
        assert!(!is_peer_blocked_by_guest_mode(
            &gm,
            "192.168.1.50",
            None,
            false
        ));
        assert!(!is_peer_blocked_by_guest_mode(
            &gm,
            "::ffff:192.168.1.50",
            None,
            false
        ));
        assert!(!is_peer_blocked_by_guest_mode(
            &gm,
            "10.10.0.42",
            None,
            false
        ));

        let arp_raw = "IP address HW type Flags HW address Mask Device\n\
                       192.168.1.77 0x1 0x2 AA:BB:CC:DD:EE:11 * br-lan\n\
                       192.168.1.78 0x1 0x0 00:00:00:00:00:00 * br-lan\n";
        let leases_raw = "1700000000 11:22:33:44:55:66 192.168.1.80 phone *\n";
        let mut reg = HashMap::new();
        reg.insert(
            "192.168.1.81".to_string(),
            crate::store::DeviceMeta {
                ip: "192.168.1.81".to_string(),
                mac: "AA:BB:CC:DD:EE:11".to_string(),
                ..Default::default()
            },
        );
        let resolved_arp = resolve_peer_mac_from_tables("192.168.1.77", arp_raw, leases_raw, &reg);
        assert_eq!(resolved_arp.as_deref(), Some("aa:bb:cc:dd:ee:11"));
        assert!(!is_peer_blocked_by_guest_mode(
            &gm,
            "192.168.1.77",
            resolved_arp.as_deref(),
            false
        ));
        assert_eq!(
            resolve_peer_mac_from_tables("192.168.1.78", arp_raw, leases_raw, &reg),
            None
        );
        let resolved_reg = resolve_peer_mac_from_tables("192.168.1.81", arp_raw, leases_raw, &reg);
        assert!(!is_peer_blocked_by_guest_mode(
            &gm,
            "192.168.1.81",
            resolved_reg.as_deref(),
            false
        ));

        // Loopback always exempt; CGNAT 100.64.0.0/10 is exempt only when Tailscale is enabled
        assert!(!is_peer_blocked_by_guest_mode(
            &gm,
            "127.0.0.1",
            None,
            false
        ));
        assert!(!is_peer_blocked_by_guest_mode(&gm, "::1", None, false));
        assert!(!is_peer_blocked_by_guest_mode(
            &gm,
            "localhost",
            None,
            false
        ));
        assert!(is_peer_blocked_by_guest_mode(
            &gm,
            "100.64.1.2",
            None,
            false
        ));
        assert!(!is_peer_blocked_by_guest_mode(
            &gm,
            "100.64.1.2",
            None,
            true
        ));

        // "all" alias behaves identically to "inverted"
        gm.mode = "all".to_string();
        assert!(is_peer_blocked_by_guest_mode(
            &gm,
            "192.168.1.99",
            None,
            false
        ));
        assert!(!is_peer_blocked_by_guest_mode(
            &gm,
            "192.168.1.50",
            None,
            false
        ));

        // Selected mode blocks only listed guest IP/MAC and allows others
        gm.mode = "selected".to_string();
        gm.guest_devices = vec!["192.168.1.150".to_string(), "11:22:33:44:55:66".to_string()];
        assert!(is_peer_blocked_by_guest_mode(
            &gm,
            "192.168.1.150",
            None,
            false
        ));
        let guest_mac = resolve_peer_mac_from_tables("192.168.1.80", arp_raw, leases_raw, &reg);
        assert!(is_peer_blocked_by_guest_mode(
            &gm,
            "192.168.1.80",
            guest_mac.as_deref(),
            false
        ));
        assert!(!is_peer_blocked_by_guest_mode(
            &gm,
            "192.168.1.99",
            None,
            false
        ));

        // block_router_admin = false allows all peers
        gm.block_router_admin = false;
        assert!(!is_peer_blocked_by_guest_mode(
            &gm,
            "192.168.1.150",
            None,
            false
        ));
    }

    #[test]
    fn test_format_response_head_omits_content_headers_for_204_and_304() {
        let head_204 = format_response_head(204, "No Content", "application/json", 0);
        assert!(head_204.starts_with("HTTP/1.1 204 No Content\r\n"));
        assert!(!head_204.contains("Content-Length"));
        assert!(!head_204.contains("Content-Type"));

        let head_304 = format_response_head(304, "Not Modified", "text/plain", 0);
        assert!(!head_304.contains("Content-Length"));
        assert!(!head_304.contains("Content-Type"));

        let head_200 = format_response_head(200, "OK", "application/json", 16);
        assert!(head_200.contains("Content-Type: application/json\r\n"));
        assert!(head_200.contains("Content-Length: 16\r\n"));
    }

    #[test]
    fn test_should_use_dual_stack_v6_bind() {
        assert!(should_use_dual_stack_v6_bind("0.0.0.0", Some("0\n")));
        assert!(!should_use_dual_stack_v6_bind("0.0.0.0", Some("1\n")));
        assert!(!should_use_dual_stack_v6_bind("0.0.0.0", None));
        assert!(!should_use_dual_stack_v6_bind("192.168.1.1", Some("0\n")));
    }

    #[tokio::test]
    async fn test_bind_panel_listener_retries_until_port_released() {
        let initial = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = initial.local_addr().unwrap().port();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(80)).await;
            drop(initial);
        });
        let (rebound, addr) =
            bind_panel_listener_with_retry_config("127.0.0.1", port, 10, Duration::from_millis(40))
                .await
                .expect("rebind should succeed once port is released");
        assert_eq!(rebound.local_addr().unwrap().port(), port);
        assert_eq!(addr, format!("127.0.0.1:{port}"));
    }

    #[cfg(feature = "adguard-hosts")]
    #[test]
    fn test_dns_block_stats_endpoint_requires_auth_and_filters_period() {
        std::thread::Builder::new()
            .name("api-dns-stats-test".to_string())
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                rt.block_on(Box::pin(async move {
                    let _test_uci_guard =
                        crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};

                    let dir = std::env::temp_dir()
                        .join(format!("tachyon-api-dnsstats-{}", std::process::id()));
                    let _ = std::fs::remove_dir_all(&dir);
                    let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
                    {
                        let mut sessions = state.sessions.write().await;
                        sessions.insert(
                            "tok-dns-stats".to_string(),
                            crate::store::unix_now_secs() + 3600,
                        );
                    }
                    let core = CoreManager::new(Arc::clone(&state));

                    let client_ip = format!("10.99.88.{}", std::process::id() % 200 + 10);
                    crate::adguard_hosts::ingest_dns_block_event(
                        crate::adguard_hosts::DnsBlockEvent {
                            timestamp_unix: crate::store::unix_now_secs(),
                            client_ip: client_ip.clone(),
                            client_name: "test-pc".to_string(),
                            domain: "ads.example.org".to_string(),
                            matched_rule: "||ads.example.org^".to_string(),
                            list_source: "https://example.org/adguard.txt".to_string(),
                        },
                    )
                    .unwrap();

                    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                    let addr = listener.local_addr().unwrap();

                    let send_http = |req: String| {
                        let st = Arc::clone(&state);
                        let cr = Arc::clone(&core);
                        let l_ref = &listener;
                        async move {
                            let accept_fut = l_ref.accept();
                            let connect_fut = tokio::net::TcpStream::connect(addr);
                            let (srv_res, cli_res) = tokio::join!(accept_fut, connect_fut);
                            let (srv_stream, _) = srv_res.unwrap();
                            let mut cli_stream = cli_res.unwrap();
                            let h = tokio::task::spawn_local(Box::pin(async move {
                                let _ =
                                    Box::pin(handle_conn(srv_stream, &st, &cr, "203.0.113.10", None))
                                        .await;
                            }));
                            cli_stream.write_all(req.as_bytes()).await.unwrap();
                            cli_stream.shutdown().await.unwrap();
                            let mut buf = Vec::new();
                            cli_stream.read_to_end(&mut buf).await.unwrap();
                            let _ = h.await;
                            String::from_utf8_lossy(&buf).into_owned()
                        }
                    };

                    let local = tokio::task::LocalSet::new();
                    local
                        .run_until(async move {
                            // 1. Unauthenticated request must return 401.
                            let unauth_resp = send_http(
                                "GET /api/dns/block-stats?period=1h HTTP/1.1\r\nHost: 192.168.1.1\r\nConnection: close\r\n\r\n"
                                    .to_string(),
                            )
                            .await;
                            assert!(
                                unauth_resp.starts_with("HTTP/1.1 401 "),
                                "got: {unauth_resp}"
                            );

                            // 2. Authenticated request with period=1h returns 200 + ingested client event.
                            let ok_resp = send_http(
                                "GET /api/dns/block-stats?period=1h HTTP/1.1\r\nHost: 192.168.1.1\r\nAuthorization: Bearer tok-dns-stats\r\nConnection: close\r\n\r\n"
                                    .to_string(),
                            )
                            .await;
                            assert!(ok_resp.starts_with("HTTP/1.1 200 "), "got: {ok_resp}");
                            let body = ok_resp.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");
                            let parsed: Value = serde_json::from_str(body).unwrap();
                            assert_eq!(parsed["ok"], true);
                            assert_eq!(parsed["period"], "1h");
                            assert!(parsed["clients"].as_array().unwrap().iter().any(|c| {
                                c["client_ip"] == client_ip
                                    && c["blocked_count"].as_u64().unwrap_or(0) >= 1
                                    && c["top_domains"]
                                        .as_array()
                                        .unwrap()
                                        .iter()
                                        .any(|d| d["matched_rule"] == "||ads.example.org^")
                            }));

                            // 3. Invalid period returns 400.
                            let bad_resp = send_http(
                                "GET /api/dns/block-stats?period=invalid HTTP/1.1\r\nHost: 192.168.1.1\r\nAuthorization: Bearer tok-dns-stats\r\nConnection: close\r\n\r\n"
                                    .to_string(),
                            )
                            .await;
                            assert!(bad_resp.starts_with("HTTP/1.1 400 "), "got: {bad_resp}");
                        })
                        .await;

                    let _ = std::fs::remove_dir_all(&dir);
                }));
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn test_compute_request_body_end_rejects_usize_max_overflow() {
        assert_eq!(
            compute_request_body_end(120, usize::MAX, MAX_REQ_BYTES),
            None
        );
        assert_eq!(
            compute_request_body_end(120, usize::MAX - 10, MAX_REQ_BYTES),
            None
        );
        assert_eq!(
            compute_request_body_end(MAX_REQ_BYTES - 10, 20, MAX_REQ_BYTES),
            None
        );
        assert_eq!(compute_request_body_end(120, 64, MAX_REQ_BYTES), Some(184));
    }

    #[test]
    fn test_request_origin_guard_and_cors() {
        let cors = vec!["https://panel.example.org:8443".to_string()];
        assert!(is_request_origin_allowed(
            "POST",
            Some("192.168.1.1:1680"),
            Some("http://192.168.1.1:1680"),
            None,
            &[]
        ));
        assert!(!is_request_origin_allowed(
            "POST",
            Some("192.168.1.1:1680"),
            Some("https://evil.example"),
            None,
            &[]
        ));
        assert!(!is_request_origin_allowed(
            "POST",
            Some("192.168.1.1:1680"),
            None,
            Some("https://evil.example/csrf.html"),
            &[]
        ));
        assert!(is_request_origin_allowed(
            "POST",
            Some("192.168.1.1:1680"),
            Some("https://panel.example.org:8443"),
            None,
            &cors
        ));
        assert!(!is_request_origin_allowed(
            "GET",
            Some("bad host/path"),
            None,
            None,
            &[]
        ));
        assert!(host_matches_cors("https://panel.example.org:8443", &cors));
        assert!(!host_matches_cors("https://evil.example", &[]));
    }

    #[test]
    fn test_bootstrap_redacts_internal_auth_and_bot_secrets() {
        let mut store = RouterStoreData::default();
        store.settings.admin_pass_hash = "hash123".to_string();
        store.settings.admin_pass_salt = "salt123".to_string();
        store.settings.session_secret = "sess123".to_string();
        store.settings.clash_api_secret = "clash123".to_string();
        store.settings.agent_api_token = "agent123".to_string();
        store.settings.ai_doctor_api_key = "ai123".to_string();
        store.settings.server_subscription_token = "sub123".to_string();
        #[cfg(feature = "tg-bot")]
        {
            store.telegram.bot_token = "123:ABC".to_string();
            store.telegram.webhook_secret = "whsec".to_string();
            store
                .telegram
                .managed_routers
                .push(crate::store::ManagedRouter {
                    api_token: "mr_tok".to_string(),
                    ..Default::default()
                });
        }
        #[cfg(not(feature = "tg-bot"))]
        {
            store.telegram = json!({
                "bot_token": "123:ABC",
                "webhook_secret": "whsec",
                "managed_routers": [{ "api_token": "mr_tok" }]
            });
        }

        let redacted = redact_store_for_bootstrap(&store);
        assert!(redacted["settings"].get("admin_pass_hash").is_none());
        assert!(redacted["settings"].get("admin_pass_salt").is_none());
        assert!(redacted["settings"].get("session_secret").is_none());
        assert_eq!(redacted["settings"]["clash_api_secret"], "[REDACTED]");
        assert_eq!(redacted["settings"]["agent_api_token"], "[REDACTED]");
        assert_eq!(redacted["settings"]["ai_doctor_api_key"], "[REDACTED]");
        assert_eq!(
            redacted["settings"]["server_subscription_token"],
            "[REDACTED]"
        );
        assert_eq!(redacted["telegram"]["bot_token"], "[REDACTED]");
        assert_eq!(redacted["telegram"]["webhook_secret"], "[REDACTED]");
        assert_eq!(
            redacted["telegram"]["managed_routers"][0]["api_token"],
            "[REDACTED]"
        );
    }

    #[test]
    fn test_settings_save_blocks_core_bin_path_and_password_hash_override() {
        let base = crate::store::GlobalSettings {
            ai_doctor_api_key: "keep-me".to_string(),
            ..Default::default()
        };
        let payload = json!({
            "core_bin_path": "/tmp/evil",
            "core_config_path": "/tmp/evil.json",
            "admin_pass_hash": "forged_hash",
            "admin_pass_salt": "forged_salt",
            "session_secret": "forged_sess",
            "agent_api_token": "forged_tok",
            "clash_api_secret": "forged_clash",
            "server_subscription_token": "forged_sub",
            "ai_doctor_api_key": "[REDACTED]"
        });
        let updated = apply_settings_save_payload(&base, &payload).expect("save succeeds");
        assert_eq!(updated.core_bin_path, base.core_bin_path);
        assert_eq!(updated.core_config_path, base.core_config_path);
        assert_eq!(updated.admin_pass_hash, base.admin_pass_hash);
        assert_eq!(updated.admin_pass_salt, base.admin_pass_salt);
        assert_eq!(updated.session_secret, base.session_secret);
        assert_eq!(updated.agent_api_token, base.agent_api_token);
        assert_eq!(updated.clash_api_secret, base.clash_api_secret);
        assert_eq!(
            updated.server_subscription_token,
            base.server_subscription_token
        );
        assert_eq!(updated.ai_doctor_api_key, "keep-me");
    }

    #[cfg(feature = "tg-bot")]
    #[test]
    fn test_telegram_save_preserves_redacted_secrets_and_validates_fields() {
        let prev = TgBotConfig {
            bot_token: "123456:real-bot-secret".to_string(),
            webhook_secret: "wh-real-secret".to_string(),
            managed_routers: vec![crate::store::ManagedRouter {
                id: "r1".to_string(),
                name: "Main".to_string(),
                url: "http://192.168.1.2:1680".to_string(),
                api_token: "router-real-tok".to_string(),
                enabled: true,
            }],
            ..Default::default()
        };

        let payload = json!({
            "enabled": true,
            "bot_token": "[REDACTED]",
            "webhook_secret": "[REDACTED]",
            "admin_ids": [101, 101, 0, 202],
            "quiet_hours_enabled": true,
            "quiet_hours_start": "23:00",
            "quiet_hours_end": "07:30",
            "fallback_socks": "socks5h://user:pass@10.0.0.2:1080",
            "managed_routers": [{
                "id": "r1",
                "name": "Main",
                "url": "http://192.168.1.2:1680",
                "api_token": "[REDACTED]",
                "enabled": true
            }]
        });
        let saved = prepare_telegram_save_config(&prev, payload.to_string().as_bytes())
            .expect("valid redacted save succeeds");
        assert_eq!(saved.bot_token, "123456:real-bot-secret");
        assert_eq!(saved.webhook_secret, "wh-real-secret");
        assert_eq!(saved.admin_ids, vec![101, 202]);
        assert_eq!(saved.managed_routers[0].api_token, "router-real-tok");

        let bad_quiet = json!({
            "quiet_hours_enabled": true,
            "quiet_hours_start": "25:99",
            "quiet_hours_end": "07:00"
        });
        assert!(prepare_telegram_save_config(&prev, bad_quiet.to_string().as_bytes()).is_err());

        let bad_socks = json!({
            "fallback_socks": "127.0.0.1:0\nbad"
        });
        assert!(prepare_telegram_save_config(&prev, bad_socks.to_string().as_bytes()).is_err());
    }

    #[test]
    fn test_login_rate_limiter_blocks_after_five_failures() {
        let map = std::sync::Mutex::new(std::collections::HashMap::new());
        let ip = "192.168.1.50";
        for _ in 0..5 {
            assert!(check_login_rate_limit(&map, ip, 1000));
            record_login_attempt(&map, ip, 1000, true);
        }
        assert!(!check_login_rate_limit(&map, ip, 1020));
        assert!(check_login_rate_limit(&map, ip, 1061));
        record_login_attempt(&map, ip, 1061, false);
        assert!(check_login_rate_limit(&map, ip, 1062));
    }

    #[test]
    fn test_sub_auth_and_clash_connection_id_validation() {
        #[cfg(feature = "server-inbounds")]
        {
            assert!(!is_router_sub_authorized("", ""));
            assert!(!is_router_sub_authorized("anything", ""));
            assert!(!is_router_sub_authorized("wrong", "sub-secret"));
            assert!(is_router_sub_authorized("sub-secret", "sub-secret"));
        }

        assert!(is_safe_clash_connection_id("conn-123_abc:443"));
        assert!(!is_safe_clash_connection_id(""));
        assert!(!is_safe_clash_connection_id("../rules"));
        assert!(!is_safe_clash_connection_id("foo/bar"));
        assert!(!is_safe_clash_connection_id("foo?timeout=1"));
        assert!(!is_safe_clash_connection_id("foo bar"));
    }

    #[test]
    fn test_panel_auth_blocks_lan_without_session_allows_ipc_and_switches_modes() {
        std::thread::Builder::new()
            .name("api-panel-auth-test".to_string())
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                rt.block_on(Box::pin(async move {
                    let _test_uci_guard =
                        crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};

                    let dir = std::env::temp_dir().join(format!(
                        "tachyon-api-panelauth-{}-{:08x}",
                        std::process::id(),
                        rand::random::<u32>()
                    ));
                    let _ = std::fs::remove_dir_all(&dir);
                    let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
                    {
                        let mut d = state.data.write().await;
                        d.settings.panel_auth_enabled = true;
                        d.settings.panel_auth_mode = "custom".to_string();
                        d.settings.admin_user = "routerop".to_string();
                        let salt = crypto_gen::generate_hex(8);
                        d.settings.admin_pass_hash = crypto_gen::hash_password("secret-123", &salt);
                        d.settings.admin_pass_salt = salt;
                    }
                    let core = CoreManager::new(Arc::clone(&state));
                    let (listener, _bound) =
                        bind_panel_listener_with_retry("127.0.0.1", 0).await.unwrap();
                    let addr = listener.local_addr().unwrap();

                    let send_lan = |req: String| {
                        let st = Arc::clone(&state);
                        let cr = Arc::clone(&core);
                        let l_ref = &listener;
                        async move {
                            let accept_fut = l_ref.accept();
                            let connect_fut = tokio::net::TcpStream::connect(addr);
                            let (srv_res, cli_res) = tokio::join!(accept_fut, connect_fut);
                            let (srv_stream, _) = srv_res.unwrap();
                            let mut cli_stream = cli_res.unwrap();
                            let h = tokio::task::spawn_local(Box::pin(async move {
                                let _ = Box::pin(handle_conn(
                                    srv_stream,
                                    &st,
                                    &cr,
                                    "192.168.1.50",
                                    Some("192.168.1.1".parse().unwrap()),
                                ))
                                .await;
                            }));
                            cli_stream.write_all(req.as_bytes()).await.unwrap();
                            cli_stream.shutdown().await.unwrap();
                            let mut buf = Vec::new();
                            cli_stream.read_to_end(&mut buf).await.unwrap();
                            let _ = h.await;
                            String::from_utf8_lossy(&buf).into_owned()
                        }
                    };

                    let ipc_tok = state.local_ipc_token.clone();
                    let local = tokio::task::LocalSet::new();
                    local
                        .run_until(async move {
                            // 1. LAN without session gets login page on GET /, 302 on /yacd, 401 on /ubus
                            let root_resp = send_lan(
                                "GET / HTTP/1.1\r\nHost: 192.168.1.1:1680\r\nConnection: close\r\n\r\n"
                                    .to_string(),
                            )
                            .await;
                            assert!(root_resp.starts_with("HTTP/1.1 200 "), "{root_resp}");
                            assert!(root_resp.contains("tachyon-login-form"));

                            let yacd_resp = send_lan(
                                "GET /yacd/ HTTP/1.1\r\nHost: 192.168.1.1:1680\r\nConnection: close\r\n\r\n"
                                    .to_string(),
                            )
                            .await;
                            assert!(yacd_resp.starts_with("HTTP/1.1 302 "), "{yacd_resp}");

                            let ubus_unauth = send_lan(
                                "POST /ubus HTTP/1.1\r\nHost: 192.168.1.1:1680\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}"
                                    .to_string(),
                            )
                            .await;
                            assert!(ubus_unauth.starts_with("HTTP/1.1 401 "), "{ubus_unauth}");

                            // 2. Local IPC token bypasses browser auth for CLI forwarding
                            let ipc_resp = send_lan(format!(
                                "GET /api/auth/status HTTP/1.1\r\nHost: 127.0.0.1:1680\r\nX-Tachyon-Local-Token: {ipc_tok}\r\nConnection: close\r\n\r\n"
                            ))
                            .await;
                            assert!(ipc_resp.contains("\"authenticated\":true"), "{ipc_resp}");

                            // 3. Login with wrong & right custom credentials
                            let bad_body = r#"{"username":"routerop","password":"wrong"}"#;
                            let bad_login = send_lan(format!(
                                "POST /api/login HTTP/1.1\r\nHost: 192.168.1.1:1680\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                bad_body.len(),
                                bad_body
                            ))
                            .await;
                            assert!(bad_login.starts_with("HTTP/1.1 401 "), "{bad_login}");

                            let ok_body = r#"{"username":"routerop","password":"secret-123"}"#;
                            let ok_login = send_lan(format!(
                                "POST /api/login HTTP/1.1\r\nHost: 192.168.1.1:1680\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                ok_body.len(),
                                ok_body
                            ))
                            .await;
                            assert!(ok_login.starts_with("HTTP/1.1 200 "), "{ok_login}");
                            assert!(ok_login.contains("Set-Cookie: tachyon_session="));
                            let login_json: Value = serde_json::from_str(
                                ok_login.split_once("\r\n\r\n").unwrap().1,
                            )
                            .unwrap();
                            let cookie_tok = login_json["token"].as_str().unwrap().to_string();

                            // Authenticated LAN GET / returns full SPA shell
                            let authed_root = send_lan(format!(
                                "GET / HTTP/1.1\r\nHost: 192.168.1.1:1680\r\nCookie: tachyon_session={cookie_tok}\r\nConnection: close\r\n\r\n"
                            ))
                            .await;
                            assert!(authed_root.contains("tachyon-boot-loader"));

                            // 4. Switch credentials -> reject wrong current password, accept valid switch to LuCI, logout revokes
                            let bad_switch = r#"{"current_password":"nope","mode":"luci"}"#;
                            let bad_sw_resp = send_lan(format!(
                                "POST /api/auth/credentials HTTP/1.1\r\nHost: 192.168.1.1:1680\r\nCookie: tachyon_session={cookie_tok}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                bad_switch.len(),
                                bad_switch
                            ))
                            .await;
                            assert!(bad_sw_resp.starts_with("HTTP/1.1 403 "), "{bad_sw_resp}");

                            let disable_auth = r#"{"current_password":"secret-123","auth_enabled":false,"mode":"luci"}"#;
                            let ok_sw_resp = send_lan(format!(
                                "POST /api/auth/credentials HTTP/1.1\r\nHost: 192.168.1.1:1680\r\nCookie: tachyon_session={cookie_tok}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                disable_auth.len(),
                                disable_auth
                            ))
                            .await;
                            assert!(ok_sw_resp.starts_with("HTTP/1.1 200 "), "{ok_sw_resp}");
                            assert!(ok_sw_resp.contains("\"auth_enabled\":false"));
                            assert!(ok_sw_resp.contains("\"auth_mode\":\"luci\""));

                            let logout_resp = send_lan(format!(
                                "POST /api/logout HTTP/1.1\r\nHost: 192.168.1.1:1680\r\nCookie: tachyon_session={cookie_tok}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            ))
                            .await;
                            assert!(logout_resp.starts_with("HTTP/1.1 200 "), "{logout_resp}");
                            assert!(logout_resp.contains("Max-Age=0"));

                            // 5. With auth disabled, LAN without session can load SPA directly
                            let lan_open = send_lan(
                                "GET / HTTP/1.1\r\nHost: 192.168.1.1:1680\r\nConnection: close\r\n\r\n"
                                    .to_string(),
                            )
                            .await;
                            assert!(lan_open.contains("tachyon-boot-loader"));
                        })
                        .await;

                    let _ = std::fs::remove_dir_all(&dir);
                }));
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn extract_luci_shell_subview_handles_root_and_submenus() {
        assert_eq!(extract_luci_shell_subview("/"), Some(None));
        assert_eq!(extract_luci_shell_subview("/index.html"), Some(None));
        assert_eq!(extract_luci_shell_subview("/cgi-bin/luci"), Some(None));
        assert_eq!(extract_luci_shell_subview("/tachyon"), Some(None));
        assert_eq!(extract_luci_shell_subview("/tachyon/"), Some(None));
        assert_eq!(
            extract_luci_shell_subview("/tachyon/settings"),
            Some(Some("settings"))
        );
        assert_eq!(
            extract_luci_shell_subview("/tachyon/section"),
            Some(Some("section"))
        );
        assert_eq!(
            extract_luci_shell_subview("/tachyon/diagnostic"),
            Some(Some("diagnostic"))
        );
        assert_eq!(
            extract_luci_shell_subview("/cgi-bin/luci/admin/services/tachyon/settings"),
            Some(Some("settings"))
        );
        assert_eq!(
            extract_luci_shell_subview("/admin/services/tachyon/diagnostic/"),
            Some(Some("diagnostic"))
        );
        assert_eq!(extract_luci_shell_subview("/api/status"), None);
        assert_eq!(
            extract_luci_shell_subview("/luci-static/resources/main.js"),
            None
        );
    }

    #[test]
    fn parse_exit_country_query_supports_refresh_and_encoded_node() {
        assert_eq!(parse_exit_country_query(""), (false, None));
        assert_eq!(parse_exit_country_query("refresh=1"), (true, None));
        assert_eq!(
            parse_exit_country_query("refresh=true&node=NL%20Fast%2B1"),
            (true, Some("NL Fast+1".to_string()))
        );
        assert_eq!(
            parse_exit_country_query("node=DE-01&refresh=0"),
            (false, Some("DE-01".to_string()))
        );
    }

    #[test]
    fn apply_settings_save_validates_entware_dns_fields() {
        let base = crate::store::GlobalSettings::default();
        let ok_num = apply_settings_save_payload(
            &base,
            &json!({ "entware_dns_mode": "override", "entware_dns_port": 5353 }),
        )
        .expect("valid numeric entware dns settings");
        assert_eq!(ok_num.entware_dns_mode, "override");
        assert_eq!(ok_num.entware_dns_port, 5353);

        let ok_str = apply_settings_save_payload(
            &base,
            &json!({ "entware_dns_mode": "REDIRECT", "entware_dns_port": "1053" }),
        )
        .expect("valid string entware dns settings");
        assert_eq!(ok_str.entware_dns_mode, "redirect");
        assert_eq!(ok_str.entware_dns_port, 1053);

        assert!(
            apply_settings_save_payload(&base, &json!({ "entware_dns_mode": "invalid" })).is_err()
        );
        assert!(apply_settings_save_payload(&base, &json!({ "entware_dns_port": 0 })).is_err());
        assert!(apply_settings_save_payload(&base, &json!({ "entware_dns_port": 70000 })).is_err());
    }

    #[test]
    fn test_parse_request_line_splits_method_path_and_query_without_changing_values() {
        let request = "POST /api/diagnostics/doctor?scope=routes&refresh=1 HTTP/1.1";
        assert_eq!(
            parse_request_line(request),
            ("POST", "/api/diagnostics/doctor", "scope=routes&refresh=1")
        );
        assert_eq!(parse_request_line(""), ("GET", "/", ""));
        assert_eq!(parse_request_line("PATCH"), ("PATCH", "/", ""));
    }

    #[test]
    fn test_parse_header_is_case_insensitive_and_borrows_trimmed_value() {
        let head = "GET / HTTP/1.1\r\nHost: 192.168.1.1\r\nx-token-extra: skip\r\nX-TOKEN:   abc-123  \r\nEmpty:\r\n";
        assert_eq!(parse_header(head, "host"), Some("192.168.1.1"));
        assert_eq!(parse_header(head, "x-token"), Some("abc-123"));
        assert_eq!(parse_header(head, "empty"), Some(""));
        assert_eq!(parse_header(head, "missing"), None);
    }

    #[test]
    fn test_extract_token_borrows_bearer_and_cookie_values() {
        let bearer = "GET / HTTP/1.1\r\nAuthorization: Bearer bearer-token\r\n";
        assert_eq!(extract_token(bearer), "bearer-token");

        let cookie = "GET / HTTP/1.1\r\nCookie: theme=dark; tachyon_session=cookie-token\r\n";
        assert_eq!(extract_token(cookie), "cookie-token");

        assert_eq!(extract_token("GET / HTTP/1.1"), "");
    }

    #[tokio::test]
    async fn test_quick_fix_extracts_codes_string_and_array_for_fix_dnsmasq() {
        assert_eq!(
            extract_quick_fix_id(&json!({"codes": "fix_dnsmasq"})),
            "fix_dnsmasq"
        );
        assert_eq!(
            extract_quick_fix_id(&json!({"codes": ["fix_dnsmasq"]})),
            "fix_dnsmasq"
        );
        assert_eq!(
            extract_quick_fix_id(&json!({"codes": ["fix_dnsmasq", "fix_resolv_symlink"]})),
            "fix_dnsmasq,fix_resolv_symlink"
        );
        assert_eq!(
            extract_quick_fix_id(&json!({"code": "fix_dnsmasq"})),
            "fix_dnsmasq"
        );
        assert_eq!(
            extract_quick_fix_id(&json!({"fix_id": "fix_dnsmasq"})),
            "fix_dnsmasq"
        );
        assert_eq!(extract_quick_fix_id(&json!({})), "heal_network_stack");

        assert!(diagnostics::is_known_quick_fix("fix_dnsmasq"));
        assert!(diagnostics::is_known_quick_fix(
            "fix_dnsmasq,fix_resolv_symlink"
        ));

        let dir = std::env::temp_dir().join(format!(
            "tachyon-test-quick-fix-codes-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
        let core = CoreManager::new(Arc::clone(&state));
        let fix_id = extract_quick_fix_id(&json!({"codes": "fix_dnsmasq"}));
        let res = diagnostics::apply_quick_fix_verified(&state, &core, &fix_id, true, true)
            .await
            .expect("dry_run fix_dnsmasq must succeed");
        assert!(res.ok);
        assert_eq!(res.fix_id, "fix_dnsmasq");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_settings_save_luci_launcher_url_and_auto_open_validation() {
        let base = crate::store::GlobalSettings::default();
        let saved = apply_settings_save_payload(
            &base,
            &json!({
                "luci_launcher_url": "HTTPS://panel.example.com/tachyon",
                "luci_launcher_auto_open": false
            }),
        )
        .expect("valid HTTPS LuCI launcher settings must be accepted");
        assert_eq!(saved.luci_launcher_url, "https://panel.example.com/tachyon");
        assert!(!saved.luci_launcher_auto_open);

        let saved_str_flag = apply_settings_save_payload(
            &saved,
            &json!({
                "luci_launcher_url": "",
                "luci_launcher_auto_open": "1"
            }),
        )
        .expect("empty launcher URL and string boolean flag must be accepted");
        assert_eq!(saved_str_flag.luci_launcher_url, "");
        assert!(saved_str_flag.luci_launcher_auto_open);

        assert!(
            apply_settings_save_payload(
                &base,
                &json!({ "luci_launcher_url": "javascript:alert(1)" })
            )
            .is_err()
        );
        assert!(
            apply_settings_save_payload(
                &base,
                &json!({ "luci_launcher_url": "https://bad host.com" })
            )
            .is_err()
        );
    }

    #[test]
    fn test_api_temp_overrides_routes_full_vs_light() {
        std::thread::Builder::new()
            .name("api-temp-ov-test".to_string())
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                rt.block_on(Box::pin(async move {
                    let _test_uci_guard =
                        crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};

                    let dir = std::env::temp_dir().join(format!(
                        "tachyon-api-temp-ov-{}-{:08x}",
                        std::process::id(),
                        rand::random::<u32>()
                    ));
                    let _ = std::fs::remove_dir_all(&dir);
                    std::fs::create_dir_all(&dir).unwrap();
                    let sec_id =
                        format!("api_ov_{}_{:06x}", std::process::id(), rand::random::<u32>());

                    let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
                    {
                        let mut d = state.data.write().await;
                        d.settings.panel_auth_enabled = false;
                        d.outbound_sources = vec![crate::store::OutboundSource {
                            id: "src_api".to_string(),
                            enabled: true,
                            name: "ApiNodes".to_string(),
                            source_type: "proxy_links".to_string(),
                            proxy_links: vec![
                                "vless://11111111-2222-4333-8444-555555555555@198.51.100.10:443#Node-Base".to_string(),
                                "vless://11111111-2222-4333-8444-555555555555@198.51.100.11:443#Node-JP".to_string(),
                            ],
                            ..Default::default()
                        }];
                        d.sections = vec![crate::store::RoutingSection {
                            id: sec_id.clone(),
                            enabled: true,
                            label: "ApiSec".to_string(),
                            action: "proxy".to_string(),
                            connection_type: "proxy".to_string(),
                            outbound_source_refs: vec!["src_api".to_string()],
                            active_selected_tag: "Node-Base".to_string(),
                            ..Default::default()
                        }];
                    }
                    let core = Arc::new(CoreManager::new(Arc::clone(&state)));
                    let (listener, _bound) =
                        bind_panel_listener_with_retry("127.0.0.1", 0).await.unwrap();
                    let addr = listener.local_addr().unwrap();

                    let send_req = |method: &str, path: &str, body: &str| {
                        let st = Arc::clone(&state);
                        let cr = Arc::clone(&core);
                        let l_ref = &listener;
                        let req = format!(
                            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        async move {
                            let (srv_res, cli_res) =
                                tokio::join!(l_ref.accept(), tokio::net::TcpStream::connect(addr));
                            let (srv_stream, _) = srv_res.unwrap();
                            let mut cli_stream = cli_res.unwrap();
                            let h = tokio::task::spawn_local(Box::pin(async move {
                                let _ = Box::pin(handle_conn(
                                    srv_stream,
                                    &st,
                                    &cr,
                                    "127.0.0.1",
                                    None,
                                ))
                                .await;
                            }));
                            cli_stream.write_all(req.as_bytes()).await.unwrap();
                            cli_stream.shutdown().await.unwrap();
                            let mut buf = Vec::new();
                            cli_stream.read_to_end(&mut buf).await.unwrap();
                            let _ = h.await;
                            String::from_utf8_lossy(&buf).into_owned()
                        }
                    };

                    #[cfg(feature = "monitoring-full")]
                    let state_chk = Arc::clone(&state);
                    let local = tokio::task::LocalSet::new();
                    local
                        .run_until(async {
                            #[cfg(not(feature = "monitoring-full"))]
                            {
                                let r_get = send_req("GET", "/api/routing/temp-overrides", "").await;
                                assert!(r_get.starts_with("HTTP/1.1 404 "), "{r_get}");
                                let r_post =
                                    send_req("POST", "/api/routing/temp-overrides", "{}").await;
                                assert!(r_post.starts_with("HTTP/1.1 404 "), "{r_post}");
                                let r_clr =
                                    send_req("POST", "/api/routing/temp-overrides/clear", "{}")
                                        .await;
                                assert!(r_clr.starts_with("HTTP/1.1 404 "), "{r_clr}");
                            }

                            #[cfg(feature = "monitoring-full")]
                            {
                                let bad_json = send_req(
                                    "POST",
                                    "/api/routing/temp-overrides",
                                    &format!(r#"{{"section_id":"{sec_id}","target_tag":"Node-JP","ttl_secs":"bad"}}"#),
                                )
                                .await;
                                assert!(bad_json.starts_with("HTTP/1.1 400 "), "{bad_json}");

                                let low_ttl = send_req(
                                    "POST",
                                    "/api/routing/temp-overrides",
                                    &format!(r#"{{"section_id":"{sec_id}","target_tag":"Node-JP","ttl_secs":59}}"#),
                                )
                                .await;
                                assert!(low_ttl.starts_with("HTTP/1.1 400 "), "{low_ttl}");

                                let ok_set = send_req(
                                    "POST",
                                    "/api/routing/temp-overrides",
                                    &format!(r#"{{"section_id":"{sec_id}","target_tag":"Node-JP","ttl_secs":300,"reason":"api_test"}}"#),
                                )
                                .await;
                                assert!(ok_set.starts_with("HTTP/1.1 200 "), "{ok_set}");
                                assert!(ok_set.contains("Node-JP"));
                                assert_eq!(
                                    state_chk.data.read().await.sections[0].active_selected_tag,
                                    "Node-Base"
                                );

                                let got = send_req("GET", "/api/routing/temp-overrides", "").await;
                                assert!(got.starts_with("HTTP/1.1 200 "), "{got}");
                                assert!(got.contains(&sec_id));

                                let cleared = send_req(
                                    "POST",
                                    "/api/routing/temp-overrides/clear",
                                    &format!(r#"{{"section_id":"{sec_id}"}}"#),
                                )
                                .await;
                                assert!(cleared.starts_with("HTTP/1.1 200 "), "{cleared}");
                                let _ = crate::temp_overrides::cancel_override_for_state(
                                    &state_chk, &sec_id,
                                );
                            }
                        })
                        .await;

                    let _ = std::fs::remove_dir_all(&dir);
                }));
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn test_recovery_bundle_export_redact_and_verify_tamper() {
        let mut store = RouterStoreData::default();
        store.settings.admin_pass_hash = "superhash".to_string();
        store.settings.admin_pass_salt = "supersalt".to_string();
        store.settings.ai_doctor_api_key = "sk-test-secret-123".to_string();

        let redacted = build_recovery_bundle_payload(
            &store,
            std::path::Path::new("/nonexistent/tachyon.yaml"),
            false,
        );
        let serialized_redacted = serde_json::to_string(&redacted).unwrap();
        assert!(!serialized_redacted.contains("superhash"));
        assert!(!serialized_redacted.contains("sk-test-secret-123"));
        assert!(serialized_redacted.contains("[REDACTED]"));

        let verified = verify_recovery_bundle_payload(&redacted);
        assert_eq!(verified["valid"], Value::Bool(true));
        assert_eq!(verified["manifest_valid"], Value::Bool(true));

        let mut tampered = redacted.clone();
        tampered["files"][0]["content"] = json!("tampered-content");
        let verified_tampered = verify_recovery_bundle_payload(&tampered);
        assert_eq!(verified_tampered["valid"], Value::Bool(false));

        let with_secrets = build_recovery_bundle_payload(
            &store,
            std::path::Path::new("/nonexistent/tachyon.yaml"),
            true,
        );
        let serialized_with_secrets = serde_json::to_string(&with_secrets).unwrap();
        assert!(serialized_with_secrets.contains("sk-test-secret-123"));

        assert!(validate_recovery_save_path("/mnt/sda1/recovery.json").is_ok());
        assert!(validate_recovery_save_path("/tmp/backup.json").is_ok());
        assert!(validate_recovery_save_path("/etc/passwd").is_err());
        assert!(validate_recovery_save_path("/mnt/sda1/../../etc/shadow").is_err());
        assert!(validate_recovery_save_path("/mnt/sda1/").is_err());
    }

    #[test]
    fn test_connection_filter_matches_and_requires_criteria() {
        let conn = json!({
            "id": "c-1",
            "metadata": {
                "sourceIP": "192.168.1.42",
                "host": "video.example.org",
                "destinationIP": "93.184.216.34",
                "network": "tcp"
            },
            "chains": ["sel-main", "proxy-node-1"],
            "rule": "RuleSet",
            "rulePayload": "streaming"
        });
        assert!(matches_connection_filter(&conn, "192.168.1.42", "", "", ""));
        assert!(matches_connection_filter(
            &conn,
            "",
            "example.org",
            "proxy-node",
            "streaming"
        ));
        assert!(!matches_connection_filter(
            &conn,
            "192.168.1.99",
            "",
            "",
            ""
        ));
        assert!(!matches_connection_filter(&conn, "", "other.net", "", ""));
        assert!(!matches_connection_filter(&conn, "", "", "direct", ""));
    }

    #[test]
    fn test_device_qos_validation_and_settings_save() {
        assert_eq!(validate_qos_profile("gaming").unwrap(), "gaming");
        assert_eq!(validate_qos_profile("BOOST").unwrap(), "boost");
        assert!(validate_qos_profile("turbo").is_err());

        assert_eq!(parse_qos_duration_minutes("boost", 0).unwrap(), 0);
        assert_eq!(parse_qos_duration_minutes("boost", 60).unwrap(), 60);
        assert!(parse_qos_duration_minutes("boost", 45).is_err());
        assert_eq!(parse_qos_duration_minutes("gaming", 60).unwrap(), 0);

        let mut meta = crate::store::DeviceMeta {
            ip: "192.168.1.50".into(),
            qos_profile: "bulk".into(),
            ..Default::default()
        };
        let until_15 = apply_device_qos_mutation(&mut meta, "192.168.1.50", "boost", 15, 1000);
        assert_eq!(meta.qos_profile, "boost");
        assert_eq!(meta.qos_base_profile, "bulk");
        assert_eq!(meta.qos_boost_duration_mins, 15);
        assert_eq!(until_15, 1900);

        let (eff_active, base_active, _, dur_active, rem_active) =
            effective_device_qos_fields(&meta, 1300);
        assert_eq!(eff_active, "boost");
        assert_eq!(base_active, "bulk");
        assert_eq!(dur_active, 15);
        assert_eq!(rem_active, 600);

        let (eff_expired, base_expired, until_expired, dur_expired, rem_expired) =
            effective_device_qos_fields(&meta, 2000);
        assert_eq!(eff_expired, "bulk");
        assert!(base_expired.is_empty());
        assert_eq!(until_expired, 0);
        assert_eq!(dur_expired, 0);
        assert_eq!(rem_expired, 0);

        let until_perm = apply_device_qos_mutation(&mut meta, "192.168.1.50", "boost", 0, 2100);
        assert_eq!(until_perm, 0);
        assert_eq!(meta.qos_boost_duration_mins, 0);
        assert_eq!(meta.qos_base_profile, "bulk");

        let base = crate::store::GlobalSettings::default();
        let saved = apply_settings_save_payload(
            &base,
            &json!({
                "smart_queue": "1",
                "qos_cake_diffserv": "1",
                "qos_inbound_limit_kbps": "50000"
            }),
        )
        .expect("qos settings save must succeed");
        assert!(saved.smart_queue);
        assert!(saved.qos_cake_diffserv);
        assert_eq!(saved.qos_inbound_limit_kbps, 50000);
        assert!(
            apply_settings_save_payload(&base, &json!({"qos_inbound_limit_kbps": "abc"})).is_err()
        );

        let desync_on = apply_settings_save_payload(
            &base,
            &json!({"priority_desync_degradation_failover": "1"}),
        )
        .expect("string boolean for priority_desync_degradation_failover must save");
        assert!(desync_on.priority_desync_degradation_failover);
        let desync_off = apply_settings_save_payload(
            &desync_on,
            &json!({"priority_desync_degradation_failover": "0"}),
        )
        .expect("string '0' must disable priority_desync_degradation_failover");
        assert!(!desync_off.priority_desync_degradation_failover);
    }

    #[test]
    fn test_device_trace_outbound_label_and_device_enrichment() {
        let mut data = crate::store::RouterStoreData::default();
        data.sections.push(crate::store::RoutingSection {
            id: "main".into(),
            label: "Основной VPN".into(),
            ..Default::default()
        });
        data.balancers.push(crate::store::BalancerConfig {
            id: "fast".into(),
            name: "Быстрый выбор".into(),
            ..Default::default()
        });
        data.outbound_groups.push(crate::store::OutboundGroup {
            id: "streaming".into(),
            name: "Стриминг".into(),
            ..Default::default()
        });
        data.outbound_sources.push(crate::store::OutboundSource {
            id: "eu1".into(),
            name: "Нидерланды 01".into(),
            source_type: "vless".into(),
            ..Default::default()
        });

        assert_eq!(resolve_outbound_label(&data, "direct-out"), "Direct");
        assert_eq!(resolve_outbound_label(&data, "sec-main"), "Основной VPN");
        assert_eq!(
            resolve_outbound_label(&data, "bal-main-fast"),
            "Основной VPN · Быстрый выбор"
        );
        assert_eq!(
            resolve_outbound_label(&data, "bal-main-auto-failover"),
            "Основной VPN (Auto)"
        );
        assert_eq!(resolve_outbound_label(&data, "grp-streaming"), "Стриминг");
        assert_eq!(resolve_outbound_label(&data, "src-eu1"), "Нидерланды 01");

        let (raw, label, final_node) = extract_trace_connection_labels(
            &data,
            &["tproxy-in".into(), "bal-main-fast".into(), "src-eu1".into()],
        );
        assert_eq!(raw, "src-eu1");
        assert_eq!(label, "Основной VPN · Быстрый выбор");
        assert_eq!(final_node, "Нидерланды 01");

        let lan = crate::sys_info::LanDevice {
            ip: "192.168.1.44".into(),
            mac: "aa:bb:cc:dd:ee:ff".into(),
            hostname: "apple-tv".into(),
            ..Default::default()
        };
        let resolved = resolve_device_trace_meta(None, Some(&lan), "192.168.1.44").unwrap();
        assert_eq!(resolved.mac, "aa:bb:cc:dd:ee:ff");
        assert_eq!(resolved.custom_name, "apple-tv");
    }

    #[test]
    fn test_proxy_clash_websocket_upgrades_and_relays_frames() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("build rt");
        rt.block_on(async {
            let _clash_guard = crate::core_mgr::CoreManager::test_clash_cred_lock()
                .lock()
                .await;
            let upstream_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind mock ws");
            let up_port = upstream_listener.local_addr().unwrap().port();
            let dir = std::env::temp_dir().join(format!(
                "tachyon_ws_proxy_{}_{:08x}",
                std::process::id(),
                rand::random::<u32>()
            ));
            std::fs::create_dir_all(&dir).expect("mkdir");
            let cfg_file = dir.join("config.json");
            std::fs::write(
                &cfg_file,
                json!({
                    "experimental": {
                        "clash_api": {
                            "external_controller": format!("127.0.0.1:{up_port}"),
                            "secret": "topsecret"
                        }
                    }
                })
                .to_string(),
            )
            .unwrap();
            let state = AppState::load_or_create(dir.join("store.json")).unwrap();
            {
                let mut d = state.data.write().await;
                d.settings.core_config_path = cfg_file.to_string_lossy().to_string();
                d.settings.clash_api_addr = format!("127.0.0.1:{up_port}");
                d.settings.clash_api_secret = "topsecret".to_string();
            }
            let core = CoreManager::new(Arc::clone(&state));
            CoreManager::invalidate_clash_cred_cache();

            let up_srv = tokio::spawn(async move {
                let (mut s, _) = upstream_listener.accept().await.unwrap();
                let mut buf = [0u8; 1024];
                let n = s.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                assert!(req.starts_with("GET /traffic?token=topsecret HTTP/1.1"));
                assert!(req.contains("Authorization: Bearer topsecret"));
                assert!(req.contains("Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ=="));
                s.write_all(
                    b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n{\"up\":10,\"down\":20}",
                )
                .await
                .unwrap();
                let mut echo = [0u8; 16];
                let m = s.read(&mut echo).await.unwrap();
                s.write_all(&echo[..m]).await.unwrap();
            });

            let client_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let cli_addr = client_listener.local_addr().unwrap();
            let core_proxy = Arc::clone(&core);
            let proxy_task = tokio::spawn(async move {
                let (srv_stream, _) = client_listener.accept().await.unwrap();
                let head = "GET /api/core/ws/traffic?token=sessiontok HTTP/1.1\r\nHost: router\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n";
                proxy_clash_websocket(srv_stream, &core_proxy, head, "/traffic", "token=sessiontok", b"")
                    .await
                    .unwrap();
            });

            let mut cli = TcpStream::connect(cli_addr).await.unwrap();
            let mut got = vec![0u8; 512];
            let n = cli.read(&mut got).await.unwrap();
            let resp = String::from_utf8_lossy(&got[..n]);
            assert!(resp.contains("101 Switching Protocols"));
            assert!(resp.contains("{\"up\":10,\"down\":20}"));
            cli.write_all(b"ping").await.unwrap();
            let mut back = [0u8; 16];
            let m = cli.read(&mut back).await.unwrap();
            assert_eq!(&back[..m], b"ping");

            drop(cli);
            let _ = proxy_task.await;
            up_srv.abort();
            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_wg_client_ip_normalization_and_subnet_allocation() {
        assert_eq!(normalize_wg_client_ip("10.8.0.5").unwrap(), "10.8.0.5/32");
        assert_eq!(
            normalize_wg_client_ip("10.8.0.5/32").unwrap(),
            "10.8.0.5/32"
        );
        assert_eq!(normalize_wg_client_ip("fd00::2").unwrap(), "fd00::2/128");
        assert!(normalize_wg_client_ip("not-an-ip").is_err());
        assert!(normalize_wg_client_ip("10.8.0.5/33").is_err());

        let first = allocate_next_wg_client_ip("10.8.0.1/24", &[]).unwrap();
        assert_eq!(first, "10.8.0.2/32");
        let used = vec!["10.8.0.2/32".to_string(), "10.8.0.4/32".to_string()];
        let next = allocate_next_wg_client_ip("10.8.0.1/24", &used).unwrap();
        assert_eq!(next, "10.8.0.3/32");

        // /30 has .1 (server), .2, .3 (broadcast) -> .2 only free host
        let p2p = allocate_next_wg_client_ip("10.8.0.1/30", &[]).unwrap();
        assert_eq!(p2p, "10.8.0.2/32");
        let full = allocate_next_wg_client_ip("10.8.0.1/30", &["10.8.0.2/32".to_string()]);
        assert!(full.is_err());
    }

    async fn call_test_dispatch_api(
        state: &Arc<AppState>,
        core: &Arc<CoreManager>,
        method: &str,
        path: &str,
        query: &str,
        body: &[u8],
        host_hdr: Option<&str>,
    ) -> Value {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind test api listener");
        let addr = listener.local_addr().expect("local addr");
        let cli_fut = TcpStream::connect(addr);
        let acc_fut = listener.accept();
        let (cli_res, acc_res) = tokio::join!(cli_fut, acc_fut);
        let mut cli = cli_res.expect("connect test api client");
        let (mut srv_stream, _) = acc_res.expect("accept test api server");

        Box::pin(dispatch_api(
            &mut srv_stream,
            state,
            core,
            method,
            path,
            query,
            body,
            host_hdr,
        ))
        .await
        .expect("dispatch_api ok");
        drop(srv_stream);

        let mut raw = Vec::new();
        cli.read_to_end(&mut raw).await.expect("read api response");
        let pos = find_header_end(&raw).expect("http header separator");
        serde_json::from_slice(&raw[pos..]).expect("json response body")
    }

    fn run_api_test_with_large_stack<F>(fut: F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        std::thread::Builder::new()
            .name("api-test-16m".to_string())
            .stack_size(16 * 1024 * 1024)
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("build tokio current-thread runtime");
                rt.block_on(fut);
            })
            .expect("spawn api-test-16m")
            .join()
            .expect("api-test-16m panicked");
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_server_share_and_clients_preserve_public_host_and_fallback_to_eff_host() {
        run_api_test_with_large_stack(async move {
            let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
            let dir = std::env::temp_dir().join(format!(
                "tachyon-api-share-host-{}-{:08x}",
                std::process::id(),
                rand::random::<u32>()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
            let core = CoreManager::new(Arc::clone(&state));
            core.set_manual_stop(true);

            let srv_kp = crypto_gen::generate_wg_keypair();
            let cli_kp = crypto_gen::generate_wg_keypair();
            {
                let mut d = state.data.write().await;
                d.settings.server_subscription_host.clear();
                d.servers = vec![
                    InboundServer {
                        id: "srv_vless".to_string(),
                        enabled: true,
                        label: "Edge VLESS".to_string(),
                        protocol: "vless".to_string(),
                        listen_port: 8443,
                        public_host: "vpn.example.com".to_string(),
                        security: "none".to_string(),
                        server_uuid: "11111111-1111-4111-8111-111111111111".to_string(),
                        clients_managed: true,
                        clients: vec![crate::store::InboundClient {
                            id: "cli_1".to_string(),
                            name: "Alice".to_string(),
                            enabled: true,
                            uuid: "22222222-2222-4222-8222-222222222222".to_string(),
                            sub_id: "subalice1".to_string(),
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                    InboundServer {
                        id: "srv_awg".to_string(),
                        enabled: true,
                        label: "Edge AWG".to_string(),
                        protocol: "awg".to_string(),
                        listen_port: 51820,
                        public_host: "vpn.example.com".to_string(),
                        awg_local_address: "10.8.0.1/24".to_string(),
                        awg_private_key: srv_kp.private_key.clone(),
                        awg_server_public_key: srv_kp.public_key.clone(),
                        awg_client_private_key: cli_kp.private_key.clone(),
                        awg_peer_public_key: cli_kp.public_key.clone(),
                        awg_client_address: "10.8.0.2/32".to_string(),
                        clients_managed: true,
                        clients: vec![crate::store::InboundClient {
                            id: "peer_1".to_string(),
                            name: "Laptop".to_string(),
                            enabled: true,
                            sub_id: "subpeer1".to_string(),
                            wg_public_key: cli_kp.public_key.clone(),
                            wg_private_key: cli_kp.private_key.clone(),
                            wg_client_ip: "10.8.0.2/32".to_string(),
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                ];
            }

            // Configured public_host must win over LAN Host header across share & client endpoints.
            let share_vless = call_test_dispatch_api(
                &state,
                &core,
                "GET",
                "/api/servers/share",
                "id=srv_vless",
                b"",
                Some("192.168.10.1"),
            )
            .await;
            assert!(
                share_vless["uri"]
                    .as_str()
                    .unwrap_or("")
                    .contains("@vpn.example.com:8443"),
                "share URI must preserve public_host: {share_vless}"
            );

            let share_awg = call_test_dispatch_api(
                &state,
                &core,
                "GET",
                "/api/servers/share",
                "id=srv_awg",
                b"",
                Some("192.168.10.1"),
            )
            .await;
            assert!(
                share_awg["wg_conf"]
                    .as_str()
                    .unwrap_or("")
                    .contains("Endpoint = vpn.example.com:51820"),
                "share wg_conf must preserve public_host: {share_awg}"
            );

            let clients_vless = call_test_dispatch_api(
                &state,
                &core,
                "GET",
                "/api/servers/clients",
                "server_id=srv_vless",
                b"",
                Some("192.168.10.1"),
            )
            .await;
            assert!(
                clients_vless["clients"][0]["uri"]
                    .as_str()
                    .unwrap_or("")
                    .contains("@vpn.example.com:8443"),
                "client share URI must preserve public_host: {clients_vless}"
            );

            let clients_awg = call_test_dispatch_api(
                &state,
                &core,
                "GET",
                "/api/servers/clients",
                "server_id=srv_awg",
                b"",
                Some("192.168.10.1"),
            )
            .await;
            assert!(
                clients_awg["clients"][0]["wg_conf"]
                    .as_str()
                    .unwrap_or("")
                    .contains("Endpoint = vpn.example.com:51820"),
                "client wg_conf must preserve public_host: {clients_awg}"
            );

            let post_body = serde_json::to_vec(&json!({
                "server_id": "srv_awg",
                "client": { "id": "peer_2", "name": "Phone" }
            }))
            .unwrap();
            let created_awg = call_test_dispatch_api(
                &state,
                &core,
                "POST",
                "/api/servers/clients",
                "",
                &post_body,
                Some("192.168.10.1"),
            )
            .await;
            assert!(
                created_awg["wg_conf"]
                    .as_str()
                    .unwrap_or("")
                    .contains("Endpoint = vpn.example.com:51820"),
                "POST /api/servers/clients wg_conf must preserve public_host: {created_awg}"
            );

            // Empty public_host must fall back to eff_host from Host header.
            {
                let mut d = state.data.write().await;
                for s in &mut d.servers {
                    s.public_host.clear();
                }
            }

            let share_vless_lan = call_test_dispatch_api(
                &state,
                &core,
                "GET",
                "/api/servers/share",
                "id=srv_vless",
                b"",
                Some("192.168.10.1"),
            )
            .await;
            assert!(
                share_vless_lan["uri"]
                    .as_str()
                    .unwrap_or("")
                    .contains("@192.168.10.1:8443"),
                "empty public_host must fall back to eff_host: {share_vless_lan}"
            );

            let clients_vless_lan = call_test_dispatch_api(
                &state,
                &core,
                "GET",
                "/api/servers/clients",
                "server_id=srv_vless",
                b"",
                Some("192.168.10.1"),
            )
            .await;
            assert!(
                clients_vless_lan["clients"][0]["uri"]
                    .as_str()
                    .unwrap_or("")
                    .contains("@192.168.10.1:8443"),
                "client URI with empty public_host must fall back to eff_host: {clients_vless_lan}"
            );

            let post_body_lan = serde_json::to_vec(&json!({
                "server_id": "srv_awg",
                "client": { "id": "peer_3", "name": "Tablet" }
            }))
            .unwrap();
            let created_awg_lan = call_test_dispatch_api(
                &state,
                &core,
                "POST",
                "/api/servers/clients",
                "",
                &post_body_lan,
                Some("192.168.10.1"),
            )
            .await;
            assert!(
                created_awg_lan["wg_conf"]
                    .as_str()
                    .unwrap_or("")
                    .contains("Endpoint = 192.168.10.1:51820"),
                "POST client wg_conf with empty public_host must fall back to eff_host: {created_awg_lan}"
            );

            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_server_save_clears_stale_mieru_port_range_even_on_resave() {
        run_api_test_with_large_stack(async move {
            let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
            let dir = std::env::temp_dir().join(format!(
                "tachyon-api-mieru-save-{}-{:08x}",
                std::process::id(),
                rand::random::<u32>()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
            let core = CoreManager::new(Arc::clone(&state));
            core.set_manual_stop(true);

            // 1) Existing server already has changed listen_port (8443) + stale listen_port_range ("2012-2022").
            let stale_srv = InboundServer {
                id: "srv_mieru".to_string(),
                enabled: true,
                label: "Mieru Edge".to_string(),
                protocol: "mieru".to_string(),
                listen_port: 8443,
                listen_port_range: "2012-2022".to_string(),
                server_username: "alice".to_string(),
                password: "secretpassword".to_string(),
                mieru_transport: "TCP".to_string(),
                ..Default::default()
            };
            {
                let mut d = state.data.write().await;
                d.servers = vec![stale_srv.clone()];
            }

            let save_body = serde_json::to_vec(&stale_srv).unwrap();
            let resp = call_test_dispatch_api(
                &state,
                &core,
                "POST",
                "/api/servers/save",
                "",
                &save_body,
                None,
            )
            .await;
            assert_eq!(resp["ok"], true, "save failed: {resp}");
            {
                let d = state.data.read().await;
                assert_eq!(d.servers[0].listen_port, 8443);
                assert_eq!(
                    d.servers[0].listen_port_range, "",
                    "re-saving an already-changed port outside stale range must clear listen_port_range"
                );
            }

            // 2) Active port inside valid range must keep listen_port_range intact.
            let in_range_srv = InboundServer {
                listen_port: 2012,
                listen_port_range: "2012-2022".to_string(),
                ..stale_srv
            };
            {
                let mut d = state.data.write().await;
                d.servers = vec![in_range_srv.clone()];
            }
            let in_range_body = serde_json::to_vec(&in_range_srv).unwrap();
            let resp2 = call_test_dispatch_api(
                &state,
                &core,
                "POST",
                "/api/servers/save",
                "",
                &in_range_body,
                None,
            )
            .await;
            assert_eq!(resp2["ok"], true, "in-range save failed: {resp2}");
            {
                let d = state.data.read().await;
                assert_eq!(d.servers[0].listen_port, 2012);
                assert_eq!(d.servers[0].listen_port_range, "2012-2022");
            }

            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    #[test]
    fn test_amnezia_premium_inspect_and_recovery_redaction() {
        run_api_test_with_large_stack(async move {
            use base64::Engine as _;
            let dir = std::env::temp_dir().join(format!(
                "tachyon_api_amz_prem_{}",
                crate::crypto_gen::generate_hex(4)
            ));
            let _ = std::fs::remove_dir_all(&dir);
            let state = AppState::load_or_create(dir.join("store.json")).unwrap();
            let core = Arc::new(CoreManager::new(Arc::clone(&state)));
            let initial_sources_len = state.data.read().await.outbound_sources.len();

            let key_json = json!({
                "api_endpoint": "https://gw.example.invalid",
                "auth_data": { "api_key": "super-secret-amz-key" },
                "service_type": "amnezia-premium",
                "service_protocol": "awg",
                "description": "Test Plan",
                "subscription": {
                    "status": "active",
                    "end_date": "2030-01-01T00:00:00Z"
                },
                "available_countries": [{
                    "server_country_code": "DE",
                    "server_country_name": "Germany",
                    "available_protocols": ["awg", "xray"]
                }]
            });
            let uri = format!(
                "vpn://{}",
                base64::engine::general_purpose::STANDARD
                    .encode(serde_json::to_vec(&key_json).unwrap())
            );
            let body = serde_json::to_vec(&json!({ "key": uri })).unwrap();
            let resp = call_test_dispatch_api(
                &state,
                &core,
                "POST",
                "/api/outbounds/amnezia-premium/inspect",
                "",
                &body,
                None,
            )
            .await;
            assert_eq!(resp["ok"], true, "inspect failed: {resp}");
            assert_eq!(resp["info"]["api_endpoint"], "https://gw.example.invalid");
            assert_eq!(resp["info"]["has_api_key"], true);
            assert_eq!(resp["available_protocols"], json!(["awg", "xray"]));
            assert!(
                !resp.to_string().contains("super-secret-amz-key"),
                "inspect must never leak api_key"
            );
            let after_sources = &state.data.read().await.outbound_sources;
            assert_eq!(
                after_sources.len(),
                initial_sources_len,
                "inspect must not persist any source"
            );
            assert!(
                !after_sources
                    .iter()
                    .any(|s| s.source_type == "amnezia_premium"),
                "inspect must not create an amnezia_premium source"
            );

            // Bad key returns error.
            let bad_body = serde_json::to_vec(&json!({ "key": "vpn://!!!" })).unwrap();
            let bad_resp = call_test_dispatch_api(
                &state,
                &core,
                "POST",
                "/api/outbounds/amnezia-premium/inspect",
                "",
                &bad_body,
                None,
            )
            .await;
            assert_eq!(bad_resp["ok"], false);

            // Recovery JSON redaction masks amnezia_premium_key and amnezia_wg_privkey.
            let mut rec_val = json!({
                "amnezia_premium_key": "vpn://secret",
                "amnezia_wg_privkey": "wg-secret",
                "amnezia_xray_uuid": "uuid-secret",
                "amnezia_device_uuid": "dev-secret"
            });
            redact_recovery_json(&mut rec_val);
            assert_eq!(rec_val["amnezia_premium_key"], "[REDACTED]");
            assert_eq!(rec_val["amnezia_wg_privkey"], "[REDACTED]");
            assert_eq!(rec_val["amnezia_xray_uuid"], "[REDACTED]");
            assert_eq!(rec_val["amnezia_device_uuid"], "[REDACTED]");

            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    #[test]
    fn test_decode_chunked_body_and_forwarded_origin() {
        assert_eq!(
            decode_chunked_body(b"5\r\nhello\r\n0\r\n\r\n", 64),
            Ok(Some(b"hello".to_vec()))
        );
        assert_eq!(
            decode_chunked_body(b"4;ext=1\r\nwiki\r\n5\r\npedia\r\n0\r\n\r\n", 64),
            Ok(Some(b"wikipedia".to_vec()))
        );
        assert_eq!(decode_chunked_body(b"5\r\nhel", 64), Ok(None));
        assert_eq!(
            decode_chunked_body(b"5\r\nhello\r\n0\r\nX-Trailer: 1\r\n\r\n", 64),
            Ok(Some(b"hello".to_vec()))
        );
        assert_eq!(
            decode_chunked_body(b"5\r\nhello\r\n0\r\n\r\n", 4),
            Err("payload too large")
        );
        assert_eq!(
            decode_chunked_body(b"zz\r\nhello\r\n0\r\n\r\n", 64),
            Err("invalid chunked encoding")
        );

        assert!(is_loopback_peer_ip("127.0.0.1"));
        assert!(is_loopback_peer_ip("::1"));
        assert!(is_loopback_peer_ip("::ffff:127.0.0.1"));
        assert!(!is_loopback_peer_ip("192.168.1.50"));

        let empty_cors: Vec<String> = Vec::new();
        assert!(is_request_origin_allowed_with_forwarded(
            "POST",
            Some("127.0.0.1:1680"),
            Some("router.local"),
            Some("http://router.local"),
            None,
            &empty_cors,
        ));
        assert!(!is_request_origin_allowed_with_forwarded(
            "POST",
            Some("127.0.0.1:1680"),
            None,
            Some("http://router.local"),
            None,
            &empty_cors,
        ));
    }
}

async fn proxy_clash_websocket(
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
