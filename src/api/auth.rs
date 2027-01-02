use super::http::*;
use super::*;

pub(super) fn compute_request_body_end(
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

pub(super) fn extract_url_host_port(raw: &str) -> Option<&str> {
    let s = raw.trim();
    let rest = s
        .strip_prefix("http://")
        .or_else(|| s.strip_prefix("https://"))
        .unwrap_or(s);
    let host_port = rest.split(['/', '?', '#']).next()?.trim();
    (!host_port.is_empty()).then_some(host_port)
}

pub(super) fn is_valid_host_header(host: &str) -> bool {
    let t = host.trim();
    !t.is_empty() && !t.contains('/') && !t.chars().any(|c| c.is_whitespace() || c.is_control())
}

pub(super) fn host_matches_cors(candidate: &str, cors_origins: &[String]) -> bool {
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

pub(super) fn is_loopback_peer_ip(peer_ip: &str) -> bool {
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

pub(super) fn is_request_origin_allowed_with_forwarded(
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
pub(super) fn is_request_origin_allowed(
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

pub(super) fn mask_if_non_empty(obj: &mut serde_json::Map<String, Value>, key: &str) {
    if let Some(val) = obj.get_mut(key)
        && let Some(s) = val.as_str()
        && !s.trim().is_empty()
    {
        *val = json!("[REDACTED]");
    }
}

pub(super) fn redact_store_for_bootstrap(store: &RouterStoreData) -> Value {
    let mut val = crate::store::to_json_value_via_compact(store).unwrap_or_else(|_| json!({}));
    if let Some(settings) = val.get_mut("settings").and_then(Value::as_object_mut) {
        settings.remove("admin_pass_hash");
        settings.remove("admin_pass_salt");
        settings.remove("session_secret");
        for secret_key in [
            "clash_api_secret",
            "yacd_secret_key",
            "agent_api_token",
            "ai_doctor_api_key",
            "github_token",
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

pub(super) fn login_rate_limit_map()
-> &'static std::sync::Mutex<std::collections::HashMap<String, (u32, i64)>> {
    static LOGIN_FAILURES: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, (u32, i64)>>,
    > = std::sync::OnceLock::new();
    LOGIN_FAILURES.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

pub(super) fn check_login_rate_limit(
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

pub(super) fn record_login_attempt(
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

pub(super) async fn verify_luci_ubus_session(
    username: &str,
    password: &str,
) -> Result<bool, std::io::Error> {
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

pub(super) async fn verify_panel_credentials(
    state: &Arc<AppState>,
    username: &str,
    password: &str,
) -> bool {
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

pub(super) async fn handle_auth_status(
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

pub(super) async fn handle_logout(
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
    let cors_hdr = current_response_cors_headers();
    let head = format!(
        "HTTP/1.1 200 OK\r\n{cors_hdr}Content-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nSet-Cookie: tachyon_session=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body_bytes.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(&body_bytes).await?;
    Ok(())
}

pub(super) async fn handle_update_credentials(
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

pub(super) async fn handle_login(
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
    let Some(pass) = val.get("password").and_then(Value::as_str) else {
        return send_json(stream, 401, &json!({"error": "invalid credentials"})).await;
    };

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
    let cors_hdr = current_response_cors_headers();
    let head = format!(
        "HTTP/1.1 200 OK\r\n{cors_hdr}Content-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nSet-Cookie: tachyon_session={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={session_ttl}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body_bytes.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(&body_bytes).await?;
    Ok(())
}

pub(super) fn parse_peer_ip(ip: &str) -> Option<std::net::IpAddr> {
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

pub(super) fn is_cgnat_v4(v4: std::net::Ipv4Addr) -> bool {
    (u32::from(v4) & 0xffc0_0000) == 0x6440_0000
}

pub(super) fn is_tailscale_ula_v6(v6: std::net::Ipv6Addr) -> bool {
    let seg = v6.segments();
    seg[0] == 0xfd7a && seg[1] == 0x115c && seg[2] == 0xa1e0
}

pub(super) fn is_tailscale_ip_addr(addr: std::net::IpAddr) -> bool {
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

pub(super) fn is_trusted_lan_addr(addr: std::net::IpAddr) -> bool {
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
pub(super) fn normalize_ip_addr(addr: std::net::IpAddr) -> std::net::IpAddr {
    match addr {
        std::net::IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .map(std::net::IpAddr::V4)
            .unwrap_or(std::net::IpAddr::V6(v6)),
        other => other,
    }
}

#[cfg(feature = "parental")]
pub(super) fn is_guest_zero_trust_mode(gm: &crate::store::GuestModeConfig) -> bool {
    matches!(
        gm.mode.trim().to_ascii_lowercase().as_str(),
        "inverted" | "all"
    )
}

#[cfg(feature = "parental")]
pub(super) fn peer_matches_device_list(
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
pub(super) fn is_router_sub_authorized(sub_tok: &str, configured_token: &str) -> bool {
    !configured_token.is_empty() && crypto_gen::constant_time_eq(sub_tok, configured_token)
}

pub(super) fn is_safe_clash_connection_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !id.contains("..")
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '@' | '-'))
}

#[cfg(feature = "parental")]
pub(super) fn is_peer_blocked_by_guest_mode(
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
pub(super) fn resolve_peer_mac_from_tables(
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
pub(super) async fn resolve_peer_mac_if_needed(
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
pub(super) fn is_trusted_lan_ip(ip: &str) -> bool {
    let trimmed = ip.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.eq_ignore_ascii_case("localhost") {
        return true;
    }
    parse_peer_ip(trimmed).is_some_and(is_trusted_lan_addr)
}

pub(super) fn net_iface_is_up(iface: &str) -> bool {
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

pub(super) fn has_active_tailscale_interface(store: &crate::store::RouterStoreData) -> bool {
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

pub(super) fn has_tailscale_firewall_zone_in(firewall_cfg: Option<&str>) -> bool {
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

pub(super) fn has_tailscale_firewall_zone() -> bool {
    if crate::platform::is_entware() {
        return false;
    }
    let raw = std::fs::read_to_string("/etc/config/firewall").ok();
    has_tailscale_firewall_zone_in(raw.as_deref())
}

pub(super) fn is_tailscale_peer_trusted(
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

pub(super) fn is_valid_local_ipc(state: &AppState, local_ipc_hdr: &str, peer_ip: &str) -> bool {
    let is_loopback = peer_ip
        .parse::<std::net::IpAddr>()
        .is_ok_and(|ip| ip.is_loopback());
    is_loopback
        && !local_ipc_hdr.is_empty()
        && !state.local_ipc_token.is_empty()
        && crypto_gen::constant_time_eq(local_ipc_hdr, &state.local_ipc_token)
}

pub(super) async fn is_authenticated(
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
