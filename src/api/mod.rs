//! Lightweight pure-Rust HTTP/1.1 API server for `tachyon` (Router Control Panel & REST/MCP).
//!
//! Built directly on `tokio::net::TcpListener` with zero web framework dependencies and
//! bounded concurrency semaphore (`256`).

pub(super) use std::sync::Arc;
pub(super) use std::time::Duration;

pub(super) use serde_json::{Value, json};
pub(super) use tokio::io::{AsyncReadExt, AsyncWriteExt};
pub(super) use tokio::net::{TcpListener, TcpStream};

#[cfg(feature = "ai-doctor")]
pub(super) use crate::ai_doctor;
pub(super) use crate::config_gen;
#[cfg(feature = "config-history")]
pub(super) use crate::config_history;
pub(super) use crate::core_mgr::CoreManager;
pub(super) use crate::crypto_gen;
pub(super) use crate::device_enroll;
pub(super) use crate::diagnostics;
#[cfg(feature = "mcp")]
pub(super) use crate::mcp;
pub(super) use crate::net_stack;
pub(super) use crate::snapshots;
#[cfg(feature = "server-inbounds")]
pub(super) use crate::store::InboundServer;
#[cfg(feature = "tg-bot")]
pub(super) use crate::store::TgBotConfig;
pub(super) use crate::store::{
    AppState, BalancerConfig, MAX_SESSIONS, OutboundGroup, OutboundSource, RouterStoreData,
    RoutingSection, TrafficCondition, unix_now_secs,
};
#[cfg(feature = "parental")]
pub(super) use crate::store::{GuestModeConfig, ParentalProfile, ScheduleRule};
pub(super) use crate::sys_info;
#[cfg(feature = "tg-bot")]
pub(super) use crate::tg_bot;
pub(super) use crate::transaction;
pub(super) use crate::ubus_bridge;
pub(super) use crate::ui_static;
pub(super) use crate::watchdog;

#[allow(dead_code)]
pub(super) async fn send_requires_full(stream: &mut TcpStream) -> anyhow::Result<()> {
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

pub(super) const MAX_REQ_BYTES: usize = 2 * 1024 * 1024;
pub(super) const SESSION_TTL_SECS: i64 = 86400;

pub(super) fn should_use_dual_stack_v6_bind(
    listen_addr: &str,
    bindv6only_content: Option<&str>,
) -> bool {
    listen_addr.trim() == "0.0.0.0" && bindv6only_content.map(str::trim) == Some("0")
}

pub(super) fn resolve_v2_redirect_location(path: &str, query: &str) -> Option<String> {
    let rest = if path == "/v2" {
        ""
    } else {
        path.strip_prefix("/v2/")?
    };
    let mut loc = format!("/{rest}");
    if !query.is_empty() {
        loc.push('?');
        loc.push_str(query);
    }
    Some(loc)
}

pub(super) fn percent_decode_query_val(raw: &str) -> String {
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

pub(super) fn parse_exit_country_query(query: &str) -> (bool, Option<String>) {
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

pub(super) async fn bind_panel_listener(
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

pub(super) const PANEL_BIND_MAX_ATTEMPTS: usize = 30;
pub(super) const PANEL_BIND_RETRY_DELAY: Duration = Duration::from_millis(500);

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

pub(super) async fn bind_panel_listener_with_retry_config(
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
    let conn_sem = Arc::new(tokio::sync::Semaphore::new(64));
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
                Box::pin(handle_conn(stream, &state, &core, &peer_ip, local_ip)),
            )
            .await;
        });
    }
}

pub(super) fn discovery_router_name(d: &RouterStoreData) -> Option<String> {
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

pub(super) async fn handle_conn(
    mut stream: TcpStream,
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    peer_ip: &str,
    local_ip: Option<std::net::IpAddr>,
) -> anyhow::Result<()> {
    let mut buf = vec![0u8; 4096];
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
        let req_headers = parse_header(&head_str, "access-control-request-headers")
            .unwrap_or("")
            .to_ascii_lowercase();
        let wants_auth = req_headers.contains("authorization");
        let allowed_origin = {
            let d = state.data.read().await;
            origin_hdr
                .map(str::trim)
                .filter(|o| {
                    !o.is_empty() && (wants_auth || host_matches_cors(o, &d.settings.cors_origins))
                })
                .map(str::to_string)
        };
        return send_empty_cors(&mut stream, allowed_origin.as_deref()).await;
    }

    let resp_cors_origin: Option<String> = {
        let (cors_origins, agent_tok) = {
            let d = state.data.read().await;
            (
                d.settings.cors_origins.clone(),
                d.settings.agent_api_token.clone(),
            )
        };
        let bearer_tok = extract_bearer_token(&head_str);
        let valid_bearer_agent = !bearer_tok.is_empty()
            && !agent_tok.is_empty()
            && crypto_gen::constant_time_eq(bearer_tok, &agent_tok);
        let forwarded_host = if is_loopback_peer_ip(peer_ip) {
            parse_header(&head_str, "x-forwarded-host")
                .and_then(|v| v.split(',').next())
                .map(str::trim)
                .filter(|s| !s.is_empty() && is_valid_host_header(s))
        } else {
            None
        };
        if !valid_bearer_agent
            && !is_request_origin_allowed_with_forwarded(
                method,
                host_hdr,
                forwarded_host,
                origin_hdr,
                referer_hdr,
                &cors_origins,
            )
        {
            return send_json(
                &mut stream,
                403,
                &json!({"error": "cross-origin request rejected"}),
            )
            .await;
        }
        origin_hdr
            .map(str::trim)
            .filter(|o| {
                !o.is_empty() && (valid_bearer_agent || host_matches_cors(o, &cors_origins))
            })
            .map(|o| {
                o.chars()
                    .filter(|c| *c != '\r' && *c != '\n')
                    .collect::<String>()
            })
            .filter(|o| !o.is_empty())
    };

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
                let is_api_or_cgi = path.starts_with("/api/") || path.starts_with("/mcp");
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

    // Public static assets and standalone Preact UI served at `/`.
    if method == "GET" || method == "HEAD" {
        let head_only = method == "HEAD";
        let userscript_ticket = if path == "/api/extensions/tachyon-helper.user.js" {
            Some(None)
        } else {
            path.strip_prefix("/api/extensions/")
                .and_then(|rest| rest.strip_suffix("/tachyon-helper.user.js"))
                .filter(|t| !t.is_empty() && !t.contains('/'))
                .map(Some)
        };
        if let Some(maybe_ticket) = userscript_ticket {
            let embedded_tok = match maybe_ticket {
                None => None,
                Some(ticket) => {
                    if !extensions::validate_userscript_ticket(ticket) {
                        return send_json(
                            &mut stream,
                            403,
                            &json!({"error": "invalid or expired userscript install ticket"}),
                        )
                        .await;
                    }
                    let tok = state.data.read().await.settings.agent_api_token.clone();
                    (!tok.trim().is_empty()).then_some(tok)
                }
            };
            let proto = if is_loopback_peer_ip(peer_ip)
                && parse_header(&head_str, "x-forwarded-proto")
                    .is_some_and(|p| p.trim().eq_ignore_ascii_case("https"))
            {
                "https"
            } else {
                "http"
            };
            let origin = host_hdr
                .map(str::trim)
                .filter(|h| !h.is_empty() && is_valid_host_header(h))
                .map(|h| format!("{proto}://{h}"))
                .unwrap_or_default();
            let js = extensions::render_userscript_js(&origin, embedded_tok.as_deref());
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/javascript; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                js.len()
            );
            stream.write_all(head.as_bytes()).await?;
            if !head_only {
                stream.write_all(js.as_bytes()).await?;
            }
            return Ok(());
        }
        if let Some(loc) = resolve_v2_redirect_location(path, query) {
            let resp = format!(
                "HTTP/1.1 302 Found\r\nLocation: {loc}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            stream.write_all(resp.as_bytes()).await?;
            return Ok(());
        }
        if path == "/favicon.svg" || path == "/favicon.ico" {
            let etag = "\"tachyon-favicon-v1\"";
            let cache_ctrl = if query.contains("v=") {
                "public, max-age=31536000, immutable"
            } else {
                "public, max-age=86400"
            };
            let inm = parse_header(&head_str, "if-none-match");
            if inm == Some(etag) {
                return send_not_modified(&mut stream, etag, cache_ctrl).await;
            }
            return send_cached_bytes_opt(
                &mut stream,
                "image/svg+xml; charset=utf-8",
                ubus_bridge::TACHYON_FAVICON_SVG.as_bytes(),
                etag,
                cache_ctrl,
                head_only,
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
                            return send_not_modified(&mut stream, &etag, "public, max-age=300")
                                .await;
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
        let is_non_ui_route = path.starts_with("/api/")
            || path == "/api"
            || path.starts_with("/sub/")
            || path.starts_with("/cgi-bin/tachyon-sub")
            || path.starts_with("/mcp");
        if !is_non_ui_route {
            let rel = path.trim_start_matches('/');
            let accept_gzip = parse_header(&head_str, "accept-encoding")
                .is_some_and(|v| v.to_ascii_lowercase().contains("gzip"));
            #[cfg(test)]
            let resolved = {
                let ov = state.ui_dir_override.read().ok().and_then(|g| g.clone());
                ui_static::resolve_ui_asset_with_override(ov.as_deref(), rel, accept_gzip)
            };
            #[cfg(not(test))]
            let resolved = ui_static::resolve_ui_asset(rel, accept_gzip);
            if let Some(asset) = resolved {
                let cache_ctrl = if asset.is_immutable {
                    "public, max-age=31536000, immutable"
                } else {
                    "no-cache"
                };
                let inm = parse_header(&head_str, "if-none-match");
                if inm == Some(asset.etag.as_str()) {
                    return send_not_modified(&mut stream, &asset.etag, cache_ctrl).await;
                }
                if asset.needs_decompress {
                    return stream_decompressed_gzip_asset(
                        &mut stream,
                        &asset.path,
                        asset.content_type,
                        &asset.etag,
                        cache_ctrl,
                        head_only,
                    )
                    .await;
                }
                return stream_static_file_encoded_opt(
                    &mut stream,
                    &asset.path,
                    asset.content_type,
                    asset.size,
                    &asset.etag,
                    cache_ctrl,
                    asset.is_gzip,
                    head_only,
                )
                .await;
            }
            if rel.starts_with("assets/") || rel.starts_with("fonts/") || rel.starts_with("i18n/") {
                return send_json(&mut stream, 404, &json!({"error": "asset not found"})).await;
            }
            return send_bytes(
                &mut stream,
                503,
                "text/html; charset=utf-8",
                b"<!doctype html><meta charset=\"utf-8\"><title>Tachyon</title><p>UI assets are not installed.</p>",
            )
            .await;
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

    RESPONSE_CORS_ORIGIN
        .scope(resp_cors_origin, async {
            // Public discovery, auth status, login, and logout endpoints
            if method == "GET" && path == "/api/discovery" {
                let (
                    router_name,
                    fakeip_enabled,
                    fakeip_inet4_range,
                    fakeip_inet6_range,
                    listen_port,
                ) = {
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
            if method == "GET" && path == "/api/panel/meta" {
                let (lang, router_name, auth_enabled, auth_mode_raw, platform_json) = {
                    let d = state.data.read().await;
                    (
                        d.settings.lang.clone(),
                        discovery_router_name(&d),
                        d.settings.panel_auth_enabled,
                        d.settings.panel_auth_mode.clone(),
                        ubus_bridge::build_platform_info_json(&d),
                    )
                };
                let router_name = router_name.unwrap_or_else(crate::sys_info::read_router_model);
                let auth_mode = crate::store::effective_panel_auth_mode(&auth_mode_raw);
                return send_json(
                    &mut stream,
                    200,
                    &json!({
                        "ok": true,
                        "version": crate::store::TACHYON_VERSION,
                        "commit": crate::store::TACHYON_COMMIT_SHA,
                        "edition": crate::store::TACHYON_EDITION,
                        "edition_capabilities": crate::store::edition_capabilities_json(),
                        "platform": platform_json,
                        "lang": lang,
                        "router_name": router_name,
                        "auth_enabled": auth_enabled,
                        "auth_mode": auth_mode,
                    }),
                )
                .await;
            }
            if method == "GET" && path == "/api/auth/status" {
                return handle_auth_status(
                    &mut stream,
                    state,
                    token,
                    local_ipc_hdr,
                    peer_ip,
                    local_ip,
                )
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

            if method == "POST" && path == "/api/internal/cli-exec" {
                if !auth::is_valid_local_ipc(state, local_ipc_hdr, peer_ip) {
                    return send_json(
                        &mut stream,
                        403,
                        &json!({"error": "forbidden: local IPC token required"}),
                    )
                    .await;
                }
                #[derive(serde::Deserialize)]
                struct CliExecReq {
                    args: Vec<String>,
                }
                let Ok(req) = serde_json::from_slice::<CliExecReq>(body) else {
                    return send_json(&mut stream, 400, &json!({"error": "invalid json"})).await;
                };
                if req.args.is_empty() {
                    return send_json(&mut stream, 400, &json!({"error": "empty args"})).await;
                }
                let (code, stdout, stderr) =
                    Box::pin(ubus_bridge::execute_tachyon_cli(&req.args, state, core)).await;
                return send_json(
                    &mut stream,
                    200,
                    &json!({
                        "code": code,
                        "stdout": stdout,
                        "stderr": stderr,
                    }),
                )
                .await;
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
                        return send_json(&mut stream, 400, &json!({"error": "invalid json"}))
                            .await;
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
        })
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

pub(super) async fn run_route_trace_checked(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    body: &[u8],
) -> Result<Value, (u16, Value)> {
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
    let mut d = state.data.read().await.clone();
    if let Some(draft) = val.get("draft_condition").filter(|v| !v.is_null())
        && let Err(err) = apply_draft_condition_to_store(&mut d, draft)
    {
        return Err((400, json!({"ok": false, "error": err})));
    }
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
    Ok(res)
}

pub(super) fn fuzzer_response(results: &[diagnostics::FuzzerStrategyResult]) -> Value {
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
pub(super) fn parse_config_plan_candidate(
    method: &str,
    body: &[u8],
) -> Result<Option<crate::store::RouterStoreData>, ()> {
    if method != "POST" || body.is_empty() {
        return Ok(None);
    }
    if let Ok(candidate) =
        crate::store::from_json_slice_via_value::<crate::store::RouterStoreData>(body)
    {
        return Ok(Some(candidate));
    }
    let mut value: Value = serde_json::from_slice(body).map_err(|_| ())?;
    if value.as_object().is_some_and(|object| object.is_empty()) {
        return Ok(None);
    }
    let candidate = value.get_mut("candidate").map(Value::take).ok_or(())?;
    serde_json::from_value(candidate).map(Some).map_err(|_| ())
}

pub(super) async fn handle_config_plan(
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

mod auth;
mod dispatch;
mod extensions;
mod helpers;
mod http;
mod parity;
mod payloads;
mod section_rebuild;
#[cfg(feature = "server-inbounds")]
mod server_batch;

#[cfg(test)]
mod tests;

use auth::*;
use dispatch::dispatch_api;
use http::*;
use payloads::*;

#[cfg(test)]
pub(crate) async fn dispatch_test_execute_remediation_plan(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    val: &Value,
) -> Value {
    dispatch::execute_remediation_plan(state, core, val).await
}
