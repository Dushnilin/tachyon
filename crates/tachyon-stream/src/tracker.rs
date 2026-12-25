//! Pure-Rust BitTorrent HTTP (BEP-3) and UDP (BEP-15) tracker announce clients.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use anyhow::{Result, bail};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::lookup_host;

use crate::bencode::{self, BValue};
use crate::net_mark::{bind_udp_marked, connect_tcp_host_marked, connect_tcp_via_proxy};

fn url_encode_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 3);
    for &b in bytes {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Check if an IP address is private, loopback, link-local, CGNAT, multicast, or unspecified.
pub fn is_disallowed_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let oct = v4.octets();
            let is_cgnat = oct[0] == 100 && (oct[1] & 0xC0) == 64;
            let is_benchmark = oct[0] == 198 && (oct[1] == 18 || oct[1] == 19);
            let is_reserved_192_0_0 = oct[0] == 192 && oct[1] == 0 && oct[2] == 0;
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_multicast()
                || v4.is_unspecified()
                || is_cgnat
                || is_benchmark
                || is_reserved_192_0_0
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_disallowed_ip(IpAddr::V4(v4));
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
        }
    }
}

fn parse_http_host_and_port(url: &str) -> Result<(String, u16)> {
    let trimmed = url.trim();
    let (default_port, rest) = if let Some(r) = trimmed.strip_prefix("http://") {
        (80u16, r)
    } else if let Some(r) = trimmed.strip_prefix("https://") {
        (443u16, r)
    } else {
        bail!("unsupported URL scheme: expected http:// or https://");
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("").trim();
    if authority.is_empty() {
        bail!("URL host is empty");
    }
    let host_port = authority
        .rsplit_once('@')
        .map(|(_, hp)| hp)
        .unwrap_or(authority);
    if let Some(after_bracket) = host_port.strip_prefix('[') {
        let Some((ipv6_host, tail)) = after_bracket.split_once(']') else {
            bail!("invalid IPv6 URL host");
        };
        let port = if let Some(p_str) = tail.strip_prefix(':') {
            p_str
                .parse::<u16>()
                .map_err(|_| anyhow::anyhow!("invalid URL port"))?
        } else if tail.is_empty() {
            default_port
        } else {
            bail!("invalid URL authority suffix");
        };
        if ipv6_host.is_empty() {
            bail!("empty IPv6 URL host");
        }
        return Ok((ipv6_host.to_string(), port));
    }
    if let Some((host, p_str)) = host_port.rsplit_once(':')
        && !host.contains(':')
    {
        let port = p_str
            .parse::<u16>()
            .map_err(|_| anyhow::anyhow!("invalid URL port"))?;
        if host.is_empty() {
            bail!("empty URL host");
        }
        return Ok((host.to_string(), port));
    }
    Ok((host_port.to_string(), default_port))
}

/// Reject private/loopback/link-local targets before fetching remote metadata or tracker lists.
pub async fn validate_public_http_url(url: &str) -> Result<()> {
    let (host, port) = parse_http_host_and_port(url)?;
    let host_clean = host.trim_end_matches('.');
    if host_clean.eq_ignore_ascii_case("localhost")
        || host_clean.to_ascii_lowercase().ends_with(".localhost")
        || host_clean.to_ascii_lowercase().ends_with(".local")
        || host_clean.to_ascii_lowercase().ends_with(".internal")
    {
        bail!("refusing local hostname '{host}'");
    }
    if let Ok(ip) = host_clean.parse::<IpAddr>() {
        if is_disallowed_ip(ip) {
            bail!("refusing non-public IP address {ip}");
        }
        return Ok(());
    }
    let resolved: Vec<SocketAddr> =
        tokio::time::timeout(Duration::from_secs(4), lookup_host((host_clean, port)))
            .await
            .map_err(|_| anyhow::anyhow!("DNS resolution timeout for {host}"))??
            .collect();
    if resolved.is_empty() {
        bail!("DNS resolution returned no addresses for {host}");
    }
    for addr in resolved {
        if is_disallowed_ip(addr.ip()) {
            bail!("refusing non-public resolved address {}", addr.ip());
        }
    }
    Ok(())
}

pub fn parse_compact_peers_v4(raw: &[u8]) -> Vec<SocketAddr> {
    let mut out = Vec::with_capacity(raw.len() / 6);
    for chunk in raw.as_chunks::<6>().0 {
        let ip = Ipv4Addr::new(chunk[0], chunk[1], chunk[2], chunk[3]);
        let port = u16::from_be_bytes([chunk[4], chunk[5]]);
        if port > 0 && !ip.is_unspecified() {
            out.push(SocketAddr::new(IpAddr::V4(ip), port));
        }
    }
    out
}

pub fn parse_compact_peers_v6(raw: &[u8]) -> Vec<SocketAddr> {
    let mut out = Vec::with_capacity(raw.len() / 18);
    for chunk in raw.as_chunks::<18>().0 {
        let mut octs = [0u8; 16];
        octs.copy_from_slice(&chunk[..16]);
        let ip = Ipv6Addr::from(octs);
        let port = u16::from_be_bytes([chunk[16], chunk[17]]);
        if port > 0 && !ip.is_unspecified() {
            out.push(SocketAddr::new(IpAddr::V6(ip), port));
        }
    }
    out
}

pub fn parse_tracker_bencode_peers(body: &[u8]) -> Result<Vec<SocketAddr>> {
    let root = bencode::decode(body)?;
    if let Some(fail) = root.get("failure reason").and_then(BValue::as_str) {
        bail!("tracker error: {fail}");
    }
    let mut peers = Vec::new();
    if let Some(p_val) = root.get("peers") {
        if let Some(raw) = p_val.as_bytes() {
            peers.extend(parse_compact_peers_v4(raw));
        } else if let Some(list) = p_val.as_list() {
            for item in list {
                if let (Some(ip_s), Some(port_i)) = (
                    item.get("ip").and_then(BValue::as_str),
                    item.get("port").and_then(BValue::as_int),
                ) && let Ok(ip) = ip_s.parse::<IpAddr>()
                    && let Ok(port) = u16::try_from(port_i)
                    && port > 0
                {
                    peers.push(SocketAddr::new(ip, port));
                }
            }
        }
    }
    if let Some(raw6) = root.get("peers6").and_then(BValue::as_bytes) {
        peers.extend(parse_compact_peers_v6(raw6));
    }
    Ok(peers)
}

pub(crate) fn decode_http_chunked(mut body: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let crlf = body.windows(2).position(|w| w == b"\r\n")?;
        let size_line = std::str::from_utf8(&body[..crlf]).ok()?.trim();
        let size_hex = size_line.split(';').next()?.trim();
        let size = usize::from_str_radix(size_hex, 16).ok()?;
        body = &body[crlf + 2..];
        if size == 0 {
            return Some(out);
        }
        if body.len() < size + 2 || &body[size..size + 2] != b"\r\n" {
            return None;
        }
        out.extend_from_slice(&body[..size]);
        body = &body[size + 2..];
    }
}

pub(crate) fn extract_http_header_value<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().skip(1).find_map(|line| {
        let (k, v) = line.split_once(':')?;
        if k.trim().eq_ignore_ascii_case(name) {
            Some(v.trim())
        } else {
            None
        }
    })
}

pub(crate) fn validate_curl_proxy_url(raw: &str) -> Result<String> {
    if raw.bytes().any(|b| b.is_ascii_control()) {
        bail!("proxy_url contains control characters");
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("proxy_url is empty");
    }
    let supported = trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("socks5://")
        || trimmed.starts_with("socks5h://");
    if !supported {
        bail!("unsupported proxy_url scheme: {trimmed}");
    }
    Ok(trimmed.to_string())
}

pub(crate) async fn fetch_url_via_curl_with_proxy(
    url: &str,
    timeout_secs: u64,
    proxy_url: Option<&str>,
) -> Result<Vec<u8>> {
    let url_owned = url.to_string();
    let max_time = timeout_secs.clamp(3, 20).to_string();
    let proxy_owned = match proxy_url {
        Some(raw) if !raw.trim().is_empty() => Some(validate_curl_proxy_url(raw)?),
        _ => None,
    };
    tokio::task::spawn_blocking(move || {
        let mut cmd = std::process::Command::new("curl");
        cmd.args([
            "-fsSL",
            "--max-redirs",
            "5",
            "--max-time",
            &max_time,
            "--max-filesize",
            "4194304",
            "-A",
            "tachyon-stream/0.1",
        ]);
        if let Some(ref proxy) = proxy_owned {
            cmd.args(["-x", proxy]);
        }
        cmd.arg(&url_owned);
        let out = cmd.output().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                anyhow::anyhow!(
                    "curl binary is missing (required for HTTPS tracker/URL fetch): {e}"
                )
            } else {
                anyhow::anyhow!("curl execution failed: {e}")
            }
        })?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            bail!("curl fetch failed ({}): {}", out.status, stderr.trim());
        }
        Ok(out.stdout)
    })
    .await
    .map_err(|e| anyhow::anyhow!("curl task join failed: {e}"))?
}

fn build_http_tracker_query_url(
    base_url: &str,
    info_hash: &[u8; 20],
    peer_id: &[u8; 20],
    listen_port: u16,
    downloaded: usize,
    left: u64,
) -> String {
    let sep = if base_url.contains('?') { '&' } else { '?' };
    format!(
        "{base_url}{sep}info_hash={}&peer_id={}&port={listen_port}&uploaded=0&downloaded={downloaded}&left={left}&compact=1&numwant=50",
        url_encode_bytes(info_hash),
        url_encode_bytes(peer_id),
    )
}

#[allow(clippy::too_many_arguments)]
async fn announce_http(
    url: &str,
    info_hash: &[u8; 20],
    peer_id: &[u8; 20],
    listen_port: u16,
    downloaded: usize,
    left: u64,
    direct_bypass: bool,
    proxy_url: Option<&str>,
) -> Result<Vec<SocketAddr>> {
    let mut current_url =
        build_http_tracker_query_url(url, info_hash, peer_id, listen_port, downloaded, left);

    for _redirect in 0..4u8 {
        if current_url.starts_with("https://") {
            let body = fetch_url_via_curl_with_proxy(&current_url, 8, proxy_url).await?;
            return parse_tracker_bencode_peers(&body);
        }
        let rest = current_url
            .strip_prefix("http://")
            .ok_or_else(|| anyhow::anyhow!("unsupported http scheme"))?;
        let (host_port, req_path) = match rest.split_once('/') {
            Some((hp, p)) => (hp, format!("/{p}")),
            None => (rest, "/announce".to_string()),
        };
        let connect_target = if host_port.starts_with('[') {
            if host_port.contains("]:") {
                host_port.to_string()
            } else {
                format!("{host_port}:80")
            }
        } else if host_port.contains(':') {
            host_port.to_string()
        } else {
            format!("{host_port}:80")
        };

        let req = format!(
            "GET {req_path} HTTP/1.1\r\nHost: {host_port}\r\nUser-Agent: tachyon-stream/0.1\r\nConnection: close\r\n\r\n"
        );

        let mut stream = if let Some(proxy) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) {
            connect_tcp_via_proxy(
                &connect_target,
                proxy,
                direct_bypass,
                Duration::from_secs(4),
            )
            .await?
        } else {
            connect_tcp_host_marked(&connect_target, direct_bypass, Duration::from_secs(4)).await?
        };
        tokio::time::timeout(Duration::from_secs(3), stream.write_all(req.as_bytes())).await??;

        let mut raw = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut raw)).await?;
        let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
            bail!("malformed HTTP tracker response");
        };
        let head = String::from_utf8_lossy(&raw[..pos]);
        let status_code = head
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse::<u16>().ok())
            .unwrap_or(0);
        if matches!(status_code, 301 | 302 | 303 | 307 | 308)
            && let Some(loc) = extract_http_header_value(&head, "location")
        {
            if loc.starts_with("http://") || loc.starts_with("https://") {
                current_url = loc.to_string();
            } else if loc.starts_with('/') {
                current_url = format!("http://{host_port}{loc}");
            } else {
                bail!("unsupported relative redirect location: {loc}");
            }
            continue;
        }
        if status_code != 200 {
            bail!("HTTP tracker returned non-200 status ({status_code})");
        }
        let raw_body = &raw[pos + 4..];
        let is_chunked = extract_http_header_value(&head, "transfer-encoding")
            .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
        let decoded;
        let body = if is_chunked {
            decoded = decode_http_chunked(raw_body)
                .ok_or_else(|| anyhow::anyhow!("invalid chunked HTTP tracker body"))?;
            decoded.as_slice()
        } else {
            raw_body
        };
        return parse_tracker_bencode_peers(body);
    }

    bail!("too many HTTP tracker redirects")
}

async fn announce_https(
    url: &str,
    info_hash: &[u8; 20],
    peer_id: &[u8; 20],
    listen_port: u16,
    downloaded: usize,
    left: u64,
    proxy_url: Option<&str>,
) -> Result<Vec<SocketAddr>> {
    let query_url =
        build_http_tracker_query_url(url, info_hash, peer_id, listen_port, downloaded, left);
    let body = fetch_url_via_curl_with_proxy(&query_url, 8, proxy_url).await?;
    parse_tracker_bencode_peers(&body)
}

async fn announce_udp_addr(
    addr: SocketAddr,
    info_hash: &[u8; 20],
    peer_id: &[u8; 20],
    listen_port: u16,
    downloaded: usize,
    left: u64,
    direct_bypass: bool,
) -> Result<Vec<SocketAddr>> {
    let bind_addr = if addr.is_ipv6() {
        "[::]:0"
    } else {
        "0.0.0.0:0"
    };
    let sock = bind_udp_marked(bind_addr, direct_bypass)?;
    sock.connect(addr).await?;

    // BEP-15 step 1: Connect
    let tx_id = rand::random::<u32>();
    let mut conn_req = [0u8; 16];
    conn_req[..8].copy_from_slice(&0x0000_0417_2710_1980u64.to_be_bytes());
    conn_req[8..12].copy_from_slice(&0u32.to_be_bytes()); // action = connect (0)
    conn_req[12..16].copy_from_slice(&tx_id.to_be_bytes());

    sock.send(&conn_req).await?;
    let mut buf = vec![0u8; 2048];
    let n = tokio::time::timeout(Duration::from_secs(3), sock.recv(&mut buf)).await??;
    if n < 16 {
        bail!("short UDP tracker connect response");
    }
    let action = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]);
    let rx_tx = u32::from_be_bytes([buf[4], buf[5], buf[6], buf[7]]);
    if action != 0 || rx_tx != tx_id {
        bail!("invalid UDP tracker connect response");
    }
    let conn_id = &buf[8..16];

    // BEP-15 step 2: Announce
    let tx_id2 = rand::random::<u32>();
    let mut ann_req = Vec::with_capacity(98);
    ann_req.extend_from_slice(conn_id);
    ann_req.extend_from_slice(&1u32.to_be_bytes()); // action = announce (1)
    ann_req.extend_from_slice(&tx_id2.to_be_bytes());
    ann_req.extend_from_slice(info_hash);
    ann_req.extend_from_slice(peer_id);
    ann_req.extend_from_slice(&(downloaded as u64).to_be_bytes());
    ann_req.extend_from_slice(&left.to_be_bytes());
    ann_req.extend_from_slice(&0u64.to_be_bytes()); // uploaded
    ann_req.extend_from_slice(&0u32.to_be_bytes()); // event = none
    ann_req.extend_from_slice(&0u32.to_be_bytes()); // ip = 0
    ann_req.extend_from_slice(&rand::random::<u32>().to_be_bytes()); // key
    ann_req.extend_from_slice(&50i32.to_be_bytes()); // num_want
    ann_req.extend_from_slice(&listen_port.to_be_bytes());

    sock.send(&ann_req).await?;
    let n2 = tokio::time::timeout(Duration::from_secs(3), sock.recv(&mut buf)).await??;
    if n2 < 20 {
        bail!("short UDP tracker announce response");
    }
    let act2 = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]);
    let rx_tx2 = u32::from_be_bytes([buf[4], buf[5], buf[6], buf[7]]);
    if act2 != 1 || rx_tx2 != tx_id2 {
        bail!("invalid UDP tracker announce response");
    }
    if addr.is_ipv6() {
        Ok(parse_compact_peers_v6(&buf[20..n2]))
    } else {
        Ok(parse_compact_peers_v4(&buf[20..n2]))
    }
}

#[allow(clippy::too_many_arguments)]
async fn announce_udp(
    url: &str,
    info_hash: &[u8; 20],
    peer_id: &[u8; 20],
    listen_port: u16,
    downloaded: usize,
    left: u64,
    direct_bypass: bool,
    enable_ipv6: bool,
) -> Result<Vec<SocketAddr>> {
    let rest = url
        .strip_prefix("udp://")
        .ok_or_else(|| anyhow::anyhow!("not udp tracker"))?;
    let host_port = rest.split('/').next().unwrap_or(rest);
    let mut addrs: Vec<SocketAddr> = lookup_host(host_port).await?.collect();
    if !enable_ipv6 {
        addrs.retain(|a| a.is_ipv4());
    }
    if addrs.is_empty() {
        bail!("tracker DNS returned no matching addresses");
    }
    addrs.sort_by_key(|a| u8::from(!a.is_ipv4()));

    let mut last_err = None;
    for addr in addrs.into_iter().take(2) {
        match announce_udp_addr(
            addr,
            info_hash,
            peer_id,
            listen_port,
            downloaded,
            left,
            direct_bypass,
        )
        .await
        {
            Ok(peers) => return Ok(peers),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("udp tracker announce failed")))
}

#[allow(clippy::too_many_arguments)]
pub async fn announce_tracker_with_proxy(
    url: &str,
    info_hash: &[u8; 20],
    peer_id: &[u8; 20],
    listen_port: u16,
    downloaded: usize,
    left: u64,
    direct_bypass: bool,
    enable_ipv6: bool,
    proxy_url: Option<&str>,
) -> Result<Vec<SocketAddr>> {
    let trimmed = url.trim();
    let proxy_active = proxy_url.is_some_and(|p| !p.trim().is_empty());
    let mut peers = if trimmed.starts_with("udp://") {
        if proxy_active {
            bail!("UDP tracker disabled while proxy_url is configured");
        }
        announce_udp(
            trimmed,
            info_hash,
            peer_id,
            listen_port,
            downloaded,
            left,
            direct_bypass,
            enable_ipv6,
        )
        .await?
    } else if trimmed.starts_with("http://") {
        announce_http(
            trimmed,
            info_hash,
            peer_id,
            listen_port,
            downloaded,
            left,
            direct_bypass,
            proxy_url,
        )
        .await?
    } else if trimmed.starts_with("https://") {
        announce_https(
            trimmed,
            info_hash,
            peer_id,
            listen_port,
            downloaded,
            left,
            proxy_url,
        )
        .await?
    } else {
        bail!("unsupported tracker scheme: {trimmed}")
    };
    if !enable_ipv6 {
        peers.retain(|p| p.is_ipv4());
    }
    Ok(peers)
}

#[allow(clippy::too_many_arguments)]
pub async fn announce_tracker_with_ipv6(
    url: &str,
    info_hash: &[u8; 20],
    peer_id: &[u8; 20],
    listen_port: u16,
    downloaded: usize,
    left: u64,
    direct_bypass: bool,
    enable_ipv6: bool,
) -> Result<Vec<SocketAddr>> {
    announce_tracker_with_proxy(
        url,
        info_hash,
        peer_id,
        listen_port,
        downloaded,
        left,
        direct_bypass,
        enable_ipv6,
        None,
    )
    .await
}

pub async fn announce_tracker(
    url: &str,
    info_hash: &[u8; 20],
    peer_id: &[u8; 20],
    listen_port: u16,
    downloaded: usize,
    left: u64,
    direct_bypass: bool,
) -> Result<Vec<SocketAddr>> {
    announce_tracker_with_ipv6(
        url,
        info_hash,
        peer_id,
        listen_port,
        downloaded,
        left,
        direct_bypass,
        false,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn http_and_udp_tracker_clients_parse_compact_peers() {
        // 1. Mock HTTP tracker
        let http_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let http_addr = http_listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut s, _)) = http_listener.accept().await {
                let mut req = vec![0u8; 1024];
                let _ = s.read(&mut req).await;
                let mut dict = BTreeMap::new();
                dict.insert(b"interval".to_vec(), BValue::Int(60));
                dict.insert(
                    b"peers".to_vec(),
                    BValue::Bytes(vec![127, 0, 0, 1, 0x1A, 0xE1]), // 127.0.0.1:6881
                );
                let body = bencode::encode(&BValue::Dict(dict));
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(head.as_bytes()).await;
                let _ = s.write_all(&body).await;
            }
        });

        let hash = [0xAA; 20];
        let pid = [0xBB; 20];
        let peers_http = announce_tracker(
            &format!("http://{http_addr}/announce"),
            &hash,
            &pid,
            6881,
            0,
            1000,
            false,
        )
        .await
        .unwrap();
        assert_eq!(peers_http, vec!["127.0.0.1:6881".parse().unwrap()]);

        // 2. Mock UDP tracker (BEP-15)
        let udp_sock = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let udp_addr = udp_sock.local_addr().unwrap();
        tokio::spawn(async move {
            let mut buf = vec![0u8; 256];
            if let Ok((_n, peer)) = udp_sock.recv_from(&mut buf).await {
                let tx = &buf[12..16];
                let mut resp = Vec::new();
                resp.extend_from_slice(&0u32.to_be_bytes());
                resp.extend_from_slice(tx);
                resp.extend_from_slice(&0x1122_3344_5566_7788u64.to_be_bytes());
                let _ = udp_sock.send_to(&resp, peer).await;
            }
            if let Ok((_n, peer)) = udp_sock.recv_from(&mut buf).await {
                let tx = &buf[12..16];
                let mut resp = Vec::new();
                resp.extend_from_slice(&1u32.to_be_bytes());
                resp.extend_from_slice(tx);
                resp.extend_from_slice(&60u32.to_be_bytes());
                resp.extend_from_slice(&1u32.to_be_bytes());
                resp.extend_from_slice(&2u32.to_be_bytes());
                resp.extend_from_slice(&[10, 0, 0, 5, 0x1F, 0x90]); // 10.0.0.5:8080
                let _ = udp_sock.send_to(&resp, peer).await;
            }
        });

        let peers_udp = announce_tracker(
            &format!("udp://{udp_addr}/announce"),
            &hash,
            &pid,
            6881,
            0,
            1000,
            false,
        )
        .await
        .unwrap();
        assert_eq!(peers_udp, vec!["10.0.0.5:8080".parse().unwrap()]);
    }

    #[tokio::test]
    async fn http_tracker_follows_redirect_and_decodes_chunked_body() {
        let target_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_addr = target_listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut s, _)) = target_listener.accept().await {
                let mut req = vec![0u8; 1024];
                let _ = s.read(&mut req).await;
                let mut dict = BTreeMap::new();
                dict.insert(b"interval".to_vec(), BValue::Int(60));
                dict.insert(
                    b"peers".to_vec(),
                    BValue::Bytes(vec![10, 0, 0, 9, 0x1A, 0xE5]), // 10.0.0.9:6885
                );
                let body = bencode::encode(&BValue::Dict(dict));
                let mid = body.len() / 2;
                let mut chunked = Vec::new();
                chunked.extend_from_slice(format!("{:x}\r\n", mid).as_bytes());
                chunked.extend_from_slice(&body[..mid]);
                chunked.extend_from_slice(b"\r\n");
                chunked.extend_from_slice(format!("{:x}\r\n", body.len() - mid).as_bytes());
                chunked.extend_from_slice(&body[mid..]);
                chunked.extend_from_slice(b"\r\n0\r\n\r\n");
                let head =
                    "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
                let _ = s.write_all(head.as_bytes()).await;
                let _ = s.write_all(&chunked).await;
            }
        });

        let redir_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let redir_addr = redir_listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut s, _)) = redir_listener.accept().await {
                let mut req = vec![0u8; 1024];
                let _ = s.read(&mut req).await;
                let head = format!(
                    "HTTP/1.1 302 Found\r\nLocation: http://{target_addr}/announce\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = s.write_all(head.as_bytes()).await;
            }
        });

        let hash = [0xCC; 20];
        let pid = [0xDD; 20];
        let peers = announce_tracker(
            &format!("http://{redir_addr}/announce"),
            &hash,
            &pid,
            6881,
            0,
            1000,
            false,
        )
        .await
        .unwrap();
        assert_eq!(peers, vec!["10.0.0.9:6885".parse().unwrap()]);
    }

    #[tokio::test]
    async fn ssrf_guard_blocks_private_loopback_cgnat_and_ula_ips() {
        assert!(is_disallowed_ip("127.0.0.1".parse().unwrap()));
        assert!(is_disallowed_ip("10.0.0.1".parse().unwrap()));
        assert!(is_disallowed_ip("172.16.5.1".parse().unwrap()));
        assert!(is_disallowed_ip("192.168.1.1".parse().unwrap()));
        assert!(is_disallowed_ip("169.254.10.1".parse().unwrap()));
        assert!(is_disallowed_ip("100.64.0.5".parse().unwrap()));
        assert!(is_disallowed_ip("::1".parse().unwrap()));
        assert!(is_disallowed_ip("fc00::1".parse().unwrap()));
        assert!(is_disallowed_ip("fe80::1".parse().unwrap()));
        assert!(is_disallowed_ip("::ffff:127.0.0.1".parse().unwrap()));
        assert!(!is_disallowed_ip("1.1.1.1".parse().unwrap()));
        assert!(!is_disallowed_ip("2606:4700:4700::1111".parse().unwrap()));

        assert!(
            validate_public_http_url("http://127.0.0.1/test.torrent")
                .await
                .is_err()
        );
        assert!(
            validate_public_http_url("http://192.168.1.10/test.torrent")
                .await
                .is_err()
        );
        assert!(
            validate_public_http_url("http://[::1]:8080/test")
                .await
                .is_err()
        );
        assert!(
            validate_public_http_url("file:///etc/passwd")
                .await
                .is_err()
        );
        assert!(
            validate_public_http_url("https://1.1.1.1/file.torrent")
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn announce_tracker_with_proxy_rejects_udp_when_proxy_configured() {
        let hash = [0x11; 20];
        let pid = [0x22; 20];
        let err = announce_tracker_with_proxy(
            "udp://127.0.0.1:9/announce",
            &hash,
            &pid,
            6881,
            0,
            1000,
            false,
            false,
            Some("socks5h://127.0.0.1:1080"),
        )
        .await
        .expect_err("UDP tracker must be rejected when proxy_url is configured");
        assert!(
            err.to_string().contains("UDP tracker disabled"),
            "unexpected error: {err}"
        );
    }

    #[tokio::test]
    async fn curl_proxy_validation_fails_closed_on_bad_scheme_or_control_chars() {
        assert_eq!(
            validate_curl_proxy_url("  socks5h://127.0.0.1:1080  ").unwrap(),
            "socks5h://127.0.0.1:1080"
        );
        assert!(validate_curl_proxy_url("socks5://127.0.0.1:1080").is_ok());
        assert!(validate_curl_proxy_url("http://127.0.0.1:8080").is_ok());
        assert!(validate_curl_proxy_url("https://proxy.example:443").is_ok());

        for bad in [
            "",
            "   ",
            "socks4://127.0.0.1:1080",
            "ftp://127.0.0.1:21",
            "127.0.0.1:1080",
            "http://127.0.0.1:8080\n--output",
            "http://127.0.0.1:8080\r\n",
            "socks5h://127.0.0.1:1080\0",
        ] {
            assert!(
                validate_curl_proxy_url(bad).is_err(),
                "expected error for proxy_url {bad:?}"
            );
        }

        // fetch_url_via_curl_with_proxy must fail closed instead of falling back to direct dial.
        let err = fetch_url_via_curl_with_proxy(
            "http://127.0.0.1:9/announce",
            3,
            Some("socks4://127.0.0.1:1080"),
        )
        .await
        .expect_err("invalid scheme must fail closed");
        assert!(err.to_string().contains("unsupported proxy_url scheme"));

        let err_ctrl = fetch_url_via_curl_with_proxy(
            "http://127.0.0.1:9/announce",
            3,
            Some("http://127.0.0.1:8080\nX"),
        )
        .await
        .expect_err("control chars must fail closed");
        assert!(err_ctrl.to_string().contains("control characters"));
    }
}
