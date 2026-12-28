//! Proxied application-layer probes: SOCKS5 TCP, MTProto Intermediate, Discord WSS RFC 6455, and YouTube googlevideo checks.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rand::RngCore;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::process::Command;

use crate::store::unix_now_secs;

use super::super::policy::{
    is_forbidden_hostname, is_forbidden_ip, is_obfuscated_ip_host, strip_ascii_prefix_ignore_case,
    validate_custom_probe_url,
};
use super::super::probe::{
    curl_via_proxy_custom_capped, parse_proxied_http_status_and_offset, wait_cancelled_or_deadline,
};
use super::super::types::{ScanControl, ServiceCheckRecord};
use super::ScanBudgetTracker;

// ---------------------------------------------------------------------------
// Native SOCKS5 CONNECT + MTProto req_pq_multi & WSS Upgrade Probes
// ---------------------------------------------------------------------------

pub(crate) fn build_mtproto_intermediate_req_pq(nonce: &[u8; 16], now_secs: u64) -> Vec<u8> {
    let msg_id: u64 = (now_secs << 32) & !3u64;
    let mut frame = Vec::with_capacity(4 + 20 + 20);
    frame.extend_from_slice(&[0xee, 0xee, 0xee, 0xee]);
    frame.extend_from_slice(&40u32.to_le_bytes()); // inner len = 8 + 8 + 4 + 4 + 16 = 40
    frame.extend_from_slice(&0u64.to_le_bytes()); // auth_key_id = 0
    frame.extend_from_slice(&msg_id.to_le_bytes());
    frame.extend_from_slice(&20u32.to_le_bytes()); // message_data_length
    frame.extend_from_slice(&0xBE7E_8EF1u32.to_le_bytes()); // req_pq_multi
    frame.extend_from_slice(nonce);
    frame
}

pub(crate) fn parse_mtproto_res_pq_payload(
    payload: &[u8],
    expected_nonce: &[u8; 16],
) -> Result<(), String> {
    if payload.len() < 40 {
        return Err(format!("truncated MTProto resPQ ({} bytes)", payload.len()));
    }
    if payload[0..8] != [0u8; 8] {
        return Err("non-zero MTProto auth_key_id".to_string());
    }
    let msg_len = u32::from_le_bytes([payload[16], payload[17], payload[18], payload[19]]) as usize;
    if msg_len < 20 || payload.len() < 20usize.saturating_add(msg_len) {
        return Err(format!("invalid MTProto message length {msg_len}"));
    }
    let ctor = u32::from_le_bytes([payload[20], payload[21], payload[22], payload[23]]);
    if ctor != 0x0516_2463 {
        return Err(format!("unexpected MTProto constructor 0x{ctor:08x}"));
    }
    if &payload[24..40] != expected_nonce {
        return Err("MTProto resPQ nonce mismatch".to_string());
    }
    Ok(())
}

pub(crate) fn validate_socks5_target(dst_host: &str, dst_port: u16) -> Result<String, String> {
    if dst_port == 0 {
        return Err("invalid port 0".to_string());
    }
    let host = dst_host.trim().trim_matches(|c| c == '[' || c == ']');
    if host.is_empty() || host.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("invalid socks5 target host".to_string());
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        if is_forbidden_ip(ip) {
            return Err("forbidden private/reserved target IP".to_string());
        }
        return Ok(ip.to_string());
    }
    if is_obfuscated_ip_host(host) {
        return Err("forbidden obfuscated IP host".to_string());
    }
    if is_forbidden_hostname(host) {
        return Err("forbidden internal hostname".to_string());
    }
    Ok(host.to_string())
}

async fn socks5_tcp_connect(
    proxy_port: u16,
    dst_host: &str,
    dst_port: u16,
    timeout: Duration,
) -> Result<TcpStream, String> {
    let clean_host = validate_socks5_target(dst_host, dst_port)?;
    let mut stream = tokio::time::timeout(timeout, TcpStream::connect(("127.0.0.1", proxy_port)))
        .await
        .map_err(|_| "proxy connect timeout".to_string())?
        .map_err(|e| format!("proxy connect failed: {e}"))?;

    tokio::time::timeout(timeout, stream.write_all(&[0x05, 0x01, 0x00]))
        .await
        .map_err(|_| "socks5 greeting timeout".to_string())?
        .map_err(|e| format!("socks5 write failed: {e}"))?;

    let mut greet = [0u8; 2];
    tokio::time::timeout(timeout, stream.read_exact(&mut greet))
        .await
        .map_err(|_| "socks5 greeting read timeout".to_string())?
        .map_err(|e| format!("socks5 greeting read failed: {e}"))?;
    if greet != [0x05, 0x00] {
        return Err(format!(
            "socks5 greeting rejected: [{:02x}, {:02x}]",
            greet[0], greet[1]
        ));
    }

    let mut req = vec![0x05, 0x01, 0x00];
    if let Ok(v4) = clean_host.parse::<Ipv4Addr>() {
        req.push(0x01);
        req.extend_from_slice(&v4.octets());
    } else if let Ok(v6) = clean_host.parse::<Ipv6Addr>() {
        req.push(0x04);
        req.extend_from_slice(&v6.octets());
    } else {
        let hb = clean_host.as_bytes();
        let len_u8 = u8::try_from(hb.len()).map_err(|_| "domain too long".to_string())?;
        req.push(0x03);
        req.push(len_u8);
        req.extend_from_slice(hb);
    }
    req.extend_from_slice(&dst_port.to_be_bytes());

    tokio::time::timeout(timeout, stream.write_all(&req))
        .await
        .map_err(|_| "socks5 connect timeout".to_string())?
        .map_err(|e| format!("socks5 connect write failed: {e}"))?;

    let mut hdr = [0u8; 4];
    tokio::time::timeout(timeout, stream.read_exact(&mut hdr))
        .await
        .map_err(|_| "socks5 reply timeout".to_string())?
        .map_err(|e| format!("socks5 reply read failed: {e}"))?;
    if hdr[1] != 0x00 {
        return Err(format!("socks5 connect rejected rep={}", hdr[1]));
    }
    match hdr[3] {
        0x01 => {
            let mut rest = [0u8; 6];
            let _ = tokio::time::timeout(timeout, stream.read_exact(&mut rest)).await;
        }
        0x03 => {
            let mut l = [0u8; 1];
            tokio::time::timeout(timeout, stream.read_exact(&mut l))
                .await
                .map_err(|_| "socks5 addr len timeout".to_string())?
                .map_err(|e| format!("socks5 addr len err: {e}"))?;
            let mut rest = vec![0u8; usize::from(l[0]) + 2];
            let _ = tokio::time::timeout(timeout, stream.read_exact(&mut rest)).await;
        }
        0x04 => {
            let mut rest = [0u8; 18];
            let _ = tokio::time::timeout(timeout, stream.read_exact(&mut rest)).await;
        }
        _ => return Err("invalid socks5 atyp".to_string()),
    }
    Ok(stream)
}

pub(super) async fn probe_mtproto_req_pq(
    proxy_port: u16,
    dc_ip: &str,
    port: u16,
    timeout_secs: u64,
    ctrl: Option<&Arc<ScanControl>>,
    deadline: Instant,
) -> (bool, usize, u32, String) {
    if let Some(c) = ctrl
        && c.is_cancelled()
    {
        return (false, 0, 1, "cancelled_by_user".to_string());
    }
    let rem = deadline.saturating_duration_since(Instant::now());
    let budget = Duration::from_secs(timeout_secs).min(rem.max(Duration::from_millis(50)));
    let started = Instant::now();
    let work = async {
        let mut stream = socks5_tcp_connect(proxy_port, dc_ip, port, budget)
            .await
            .map_err(|e| format!("tcp_connect_failed:{e}"))?;
        let mut nonce = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut nonce);
        let now_s = u64::try_from(unix_now_secs().max(0)).unwrap_or(0);
        let frame = build_mtproto_intermediate_req_pq(&nonce, now_s);
        stream
            .write_all(&frame)
            .await
            .map_err(|e| format!("tcp_ok_mtproto_failed:write:{e}"))?;

        let mut len_b = [0u8; 4];
        stream
            .read_exact(&mut len_b)
            .await
            .map_err(|e| format!("tcp_ok_mtproto_failed:len_read:{e}"))?;
        let resp_len = u32::from_le_bytes(len_b) as usize;
        if !(24..=4096).contains(&resp_len) {
            return Err(format!("tcp_ok_mtproto_failed:invalid_len:{resp_len}"));
        }
        let mut payload = vec![0u8; resp_len];
        stream
            .read_exact(&mut payload)
            .await
            .map_err(|e| format!("tcp_ok_mtproto_failed:payload_read:{e}"))?;
        parse_mtproto_res_pq_payload(&payload, &nonce)
            .map_err(|e| format!("tcp_ok_mtproto_failed:{e}"))?;
        Ok::<usize, String>(frame.len() + 4 + payload.len())
    };
    tokio::select! {
        r = tokio::time::timeout(budget, work) => {
            let ms = started.elapsed().as_millis().max(1) as u32;
            match r {
                Ok(Ok(bytes)) => (true, bytes, ms, String::new()),
                Ok(Err(e)) => (false, 0, ms, e),
                Err(_) => (false, 0, ms, "tcp_connect_failed:mtproto timeout".to_string()),
            }
        }
        reason = wait_cancelled_or_deadline(ctrl, deadline) => {
            (false, 0, started.elapsed().as_millis().max(1) as u32, reason.to_string())
        }
    }
}

pub(super) async fn probe_tcp_connect_via_proxy(
    proxy_port: u16,
    dst_host: &str,
    port: u16,
    timeout_secs: u64,
    ctrl: Option<&Arc<ScanControl>>,
    deadline: Instant,
) -> (bool, usize, u32, String) {
    if let Some(c) = ctrl
        && c.is_cancelled()
    {
        return (false, 0, 1, "cancelled_by_user".to_string());
    }
    let rem = deadline.saturating_duration_since(Instant::now());
    let budget = Duration::from_secs(timeout_secs).min(rem.max(Duration::from_millis(50)));
    let started = Instant::now();
    tokio::select! {
        r = socks5_tcp_connect(proxy_port, dst_host, port, budget) => {
            let ms = started.elapsed().as_millis().max(1) as u32;
            match r {
                Ok(_) => (true, 64, ms, String::new()),
                Err(e) => (false, 0, ms, e),
            }
        }
        reason = wait_cancelled_or_deadline(ctrl, deadline) => {
            (false, 0, started.elapsed().as_millis().max(1) as u32, reason.to_string())
        }
    }
}

pub(crate) fn parse_wss_upgrade_status_and_offset(raw: &[u8]) -> Option<(u16, usize)> {
    parse_proxied_http_status_and_offset(raw, false)
}

/// Extract the final upstream HTTP status code from `curl -i` output over an HTTP CONNECT proxy,
/// skipping leading `200 Connection established` and `100 Continue` header blocks while
/// preserving `101 Switching Protocols` as the target WebSocket upgrade response.
pub(crate) fn parse_wss_upgrade_status(raw: &[u8]) -> Option<u16> {
    parse_wss_upgrade_status_and_offset(raw).map(|(c, _)| c)
}

/// Parse an unmasked RFC 6455 server->client WebSocket frame payload after HTTP 101 headers.
pub(crate) fn parse_rfc6455_first_frame_payload(ws_bytes: &[u8]) -> Option<Vec<u8>> {
    if ws_bytes.len() < 2 {
        return None;
    }
    if (ws_bytes[0] & 0x70) != 0 {
        return None;
    }
    let opcode = ws_bytes[0] & 0x0F;
    if opcode != 1 && opcode != 2 {
        return None;
    }
    let masked = (ws_bytes[1] & 0x80) != 0;
    let len7 = (ws_bytes[1] & 0x7F) as usize;
    let (hdr_len, payload_len) = if len7 < 126 {
        (2usize, len7)
    } else if len7 == 126 {
        if ws_bytes.len() < 4 {
            return None;
        }
        let l = u16::from_be_bytes([ws_bytes[2], ws_bytes[3]]) as usize;
        (4usize, l)
    } else {
        return None;
    };
    if payload_len > 8192 {
        return None;
    }
    let mask_len = if masked { 4usize } else { 0usize };
    let total = hdr_len.checked_add(mask_len)?.checked_add(payload_len)?;
    if ws_bytes.len() < total {
        return None;
    }
    let raw_payload = &ws_bytes[hdr_len + mask_len..total];
    if !masked {
        return Some(raw_payload.to_vec());
    }
    let mask = &ws_bytes[hdr_len..hdr_len + 4];
    Some(
        raw_payload
            .iter()
            .enumerate()
            .map(|(i, b)| b ^ mask[i % 4])
            .collect(),
    )
}

/// Parse Discord Gateway `op: 10 Hello` JSON from the first WebSocket frame in `curl -i --no-buffer` output.
pub(crate) fn parse_discord_hello_frame(raw_http_and_ws: &[u8]) -> Option<u64> {
    let (code, body_off) = parse_wss_upgrade_status_and_offset(raw_http_and_ws)?;
    if code != 101 {
        return None;
    }
    let ws_slice = raw_http_and_ws.get(body_off..)?;
    let payload = parse_rfc6455_first_frame_payload(ws_slice)?;
    let val = serde_json::from_slice::<Value>(&payload).ok()?;
    if val.get("op").and_then(Value::as_u64) != Some(10) {
        return None;
    }
    val.pointer("/d/heartbeat_interval")
        .and_then(Value::as_u64)
        .filter(|&ms| ms > 0)
        .or(Some(1))
}

pub(super) async fn probe_wss_upgrade_via_proxy(
    proxy_port: u16,
    url: &str,
    timeout_secs: u64,
    max_read_bytes: usize,
    ctrl: Option<&Arc<ScanControl>>,
    deadline: Instant,
) -> (bool, u16, usize, u32, String) {
    if let Some(c) = ctrl
        && c.is_cancelled()
    {
        return (false, 0, 0, 1, "cancelled_by_user".to_string());
    }
    let px = format!("http://127.0.0.1:{proxy_port}");
    let t_str = timeout_secs.to_string();
    let mut cmd = Command::new(crate::diagnostics::resolve_curl_bin().await);
    cmd.args([
        "-sS",
        "-i",
        "--http1.1",
        "--no-buffer",
        "--proto",
        "=https",
        "--max-redirs",
        "0",
        "--proxy",
        &px,
        "--connect-timeout",
        "4",
        "--max-time",
        &t_str,
        "-H",
        "Connection: Upgrade",
        "-H",
        "Upgrade: websocket",
        "-H",
        "Sec-WebSocket-Version: 13",
        "-H",
        "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==",
        "--",
        url,
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .kill_on_drop(true);

    let started = Instant::now();
    let Ok(mut child) = cmd.spawn() else {
        return (false, 0, 0, 0, "curl spawn failed".to_string());
    };
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill().await;
        return (false, 0, 0, 0, "missing stdout".to_string());
    };
    let cap = max_read_bytes.clamp(1024, 8192);
    let mut buf = Vec::with_capacity(4096.min(cap));
    let mut chunk = [0u8; 1024];
    let rem = deadline.saturating_duration_since(Instant::now());
    let wait_budget = Duration::from_secs(timeout_secs + 1).min(rem.max(Duration::from_millis(50)));
    let read_fut = async {
        while buf.len() < cap {
            match stdout.read(&mut chunk).await {
                Ok(0) => break,
                Ok(n) => {
                    let take = n.min(cap - buf.len());
                    buf.extend_from_slice(&chunk[..take]);
                    if let Some((code, _)) = parse_wss_upgrade_status_and_offset(&buf)
                        && (code != 101 || parse_discord_hello_frame(&buf).is_some())
                    {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    };
    tokio::select! {
        _ = tokio::time::timeout(wait_budget, read_fut) => {}
        _ = wait_cancelled_or_deadline(ctrl, deadline) => {}
    }
    let _ = child.kill().await;
    let _ = child.wait().await;
    let ms = started.elapsed().as_millis().max(1) as u32;
    let code = parse_wss_upgrade_status(&buf).unwrap_or(0);
    let hello_hb = parse_discord_hello_frame(&buf);
    let ok = code == 101 && hello_hb.is_some();
    let err = if ok {
        String::new()
    } else if code == 101 {
        "WSS 101 without Gateway op:10 Hello".to_string()
    } else {
        format!("WSS HTTP {code}")
    };
    (ok, code, buf.len(), ms, err)
}

pub(crate) fn is_allowed_googlevideo_media_url(raw_url: &str) -> bool {
    let Ok(valid) = validate_custom_probe_url(raw_url) else {
        return false;
    };
    let Some(rest) = strip_ascii_prefix_ignore_case(&valid, "https://") else {
        return false;
    };
    let host_port = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host_port
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    !host.is_empty() && (host == "googlevideo.com" || host.ends_with(".googlevideo.com"))
}

pub(super) async fn probe_youtube_media_range_via_proxy(
    proxy_port: u16,
    scan_budget: &ScanBudgetTracker,
    cand_max_rem: usize,
    timeout_secs: u64,
    ctrl: Option<&Arc<ScanControl>>,
    deadline: Instant,
) -> (ServiceCheckRecord, usize) {
    const IOS_PLAYER_BODY: &str = r#"{"context":{"client":{"clientName":"IOS","clientVersion":"19.45.4","hl":"en","gl":"US"}},"videoId":"dQw4w9WgXcQ"}"#;
    if cand_max_rem < 16 * 1024 {
        return (
            ServiceCheckRecord {
                check_id: "youtube_ios_media_range".to_string(),
                ok: false,
                required: false,
                status_code: 0,
                elapsed_ms: 0,
                bytes_transferred: 0,
                confidence: "limited_auth".to_string(),
                error: "traffic_budget_exceeded".to_string(),
            },
            0,
        );
    }
    let Some(post_res) = scan_budget.try_reserve(1, cand_max_rem.min(256 * 1024), 16 * 1024) else {
        return (
            ServiceCheckRecord {
                check_id: "youtube_ios_media_range".to_string(),
                ok: false,
                required: false,
                status_code: 0,
                elapsed_ms: 0,
                bytes_transferred: 0,
                confidence: "limited_auth".to_string(),
                error: "traffic_budget_exceeded".to_string(),
            },
            0,
        );
    };
    let (ok, code, api_bytes, api_ms, body) = curl_via_proxy_custom_capped(
        proxy_port,
        "POST",
        "https://www.youtube.com/youtubei/v1/player?prettyPrint=false",
        &[
            "Content-Type: application/json",
            "User-Agent: com.google.ios.youtube/19.45.4 (iPhone16,2; U; CPU iOS 18_1 like Mac OS X)",
        ],
        Some(IOS_PLAYER_BODY),
        post_res.granted_bytes(),
        timeout_secs,
        ctrl,
        deadline,
    )
    .await;
    post_res.commit(api_bytes);

    let mut total_bytes = api_bytes;
    let mut total_ms = api_ms;
    let probes_used = 1usize;
    if !ok || code != 200 {
        return (
            ServiceCheckRecord {
                check_id: "youtube_ios_media_range".to_string(),
                ok: false,
                required: false,
                status_code: code,
                elapsed_ms: total_ms,
                bytes_transferred: total_bytes,
                confidence: "limited_auth".to_string(),
                error: "url_acquisition_bot_gated".to_string(),
            },
            probes_used,
        );
    }

    let Ok(val) = serde_json::from_str::<Value>(&body) else {
        return (
            ServiceCheckRecord {
                check_id: "youtube_ios_media_range".to_string(),
                ok: false,
                required: false,
                status_code: code,
                elapsed_ms: total_ms,
                bytes_transferred: total_bytes,
                confidence: "limited_auth".to_string(),
                error: "url_acquisition_bot_gated".to_string(),
            },
            probes_used,
        );
    };
    let play_status = val
        .pointer("/playabilityStatus/status")
        .and_then(Value::as_str)
        .unwrap_or("");
    let direct_url = val
        .pointer("/streamingData/adaptiveFormats")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .chain(
            val.pointer("/streamingData/formats")
                .and_then(Value::as_array)
                .into_iter()
                .flatten(),
        )
        .filter_map(|f| f.get("url").and_then(Value::as_str))
        .find(|u| is_allowed_googlevideo_media_url(u))
        .map(str::to_string);

    let Some(media_url) = (play_status == "OK").then_some(direct_url).flatten() else {
        return (
            ServiceCheckRecord {
                check_id: "youtube_ios_media_range".to_string(),
                ok: false,
                required: false,
                status_code: code,
                elapsed_ms: total_ms,
                bytes_transferred: total_bytes,
                confidence: "limited_auth".to_string(),
                error: format!("url_acquisition_bot_gated:{play_status}"),
            },
            probes_used,
        );
    };

    let rem_range = cand_max_rem.saturating_sub(total_bytes);
    if rem_range < 16_384 {
        return (
            ServiceCheckRecord {
                check_id: "youtube_ios_media_range".to_string(),
                ok: false,
                required: false,
                status_code: code,
                elapsed_ms: total_ms,
                bytes_transferred: total_bytes,
                confidence: "limited_auth".to_string(),
                error: "traffic_budget_exceeded".to_string(),
            },
            probes_used,
        );
    }
    let Some(range_res) = scan_budget.try_reserve(1, rem_range.min(68 * 1024), 16_384) else {
        return (
            ServiceCheckRecord {
                check_id: "youtube_ios_media_range".to_string(),
                ok: false,
                required: false,
                status_code: code,
                elapsed_ms: total_ms,
                bytes_transferred: total_bytes,
                confidence: "limited_auth".to_string(),
                error: "traffic_budget_exceeded".to_string(),
            },
            probes_used,
        );
    };

    let (m_ok, m_code, m_bytes, m_ms, _) = curl_via_proxy_custom_capped(
        proxy_port,
        "GET",
        &media_url,
        &["Range: bytes=0-65535"],
        None,
        range_res.granted_bytes(),
        timeout_secs,
        ctrl,
        deadline,
    )
    .await;
    range_res.commit(m_bytes);
    total_bytes = total_bytes.saturating_add(m_bytes);
    total_ms = total_ms.saturating_add(m_ms);
    let media_verified = m_ok && (m_code == 200 || m_code == 206) && m_bytes >= 16_384;
    (
        ServiceCheckRecord {
            check_id: "youtube_ios_media_range".to_string(),
            ok: media_verified,
            required: false,
            status_code: m_code,
            elapsed_ms: total_ms,
            bytes_transferred: total_bytes,
            confidence: if media_verified {
                "high".to_string()
            } else {
                "limited_auth".to_string()
            },
            error: if media_verified {
                String::new()
            } else {
                format!("media_transfer_failed:HTTP {m_code} bytes={m_bytes}")
            },
        },
        probes_used + 1,
    )
}
