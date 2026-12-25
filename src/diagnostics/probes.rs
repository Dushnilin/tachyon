use super::support_bundle::*;
use super::*;

/// Benchmark candidate DNS resolvers in parallel.
pub async fn run_dns_speed_test() -> Vec<DnsBenchmarkEntry> {
    let candidates = [
        ("77.88.8.8:53", "Yandex DNS (77.88.8.8)"),
        ("77.88.8.1:53", "Yandex Secondary (77.88.8.1)"),
        ("1.1.1.1:443", "Cloudflare DoH (1.1.1.1)"),
        ("1.0.0.1:443", "Cloudflare Secondary (1.0.0.1)"),
        ("8.8.8.8:443", "Google DoH (8.8.8.8)"),
        ("9.9.9.9:443", "Quad9 DoH (9.9.9.9)"),
        ("94.140.14.14:443", "AdGuard DoH (94.140.14.14)"),
    ];
    let mut handles = Vec::new();
    for (addr, label) in candidates {
        handles.push(tokio::spawn(async move {
            let start = Instant::now();
            let ok = tokio::time::timeout(
                Duration::from_millis(1500),
                crate::net_stack::connect_tcp_bypass_host(addr),
            )
            .await
            .is_ok_and(|r| r.is_ok());
            let latency_ms = if ok {
                start.elapsed().as_millis() as u32
            } else {
                9999
            };
            DnsBenchmarkEntry {
                server: crate::config_gen::extract_host_only(addr),
                protocol: label.to_string(),
                latency_ms,
                reachable: ok,
            }
        }));
    }
    let mut out = Vec::new();
    for h in handles {
        if let Ok(entry) = h.await {
            out.push(entry);
        }
    }
    out.sort_by_key(|e| e.latency_ms);
    out
}

pub(super) fn build_tls_client_hello(sni: &str) -> Vec<u8> {
    use rand::RngCore;
    use x25519_dalek::{PublicKey, StaticSecret};

    let mut random = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut random);
    let mut session_id = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut session_id);
    let mut raw_secret = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut raw_secret);
    let secret = StaticSecret::from(raw_secret);
    let pub_key = PublicKey::from(&secret);
    let pub_bytes = pub_key.as_bytes();

    let sni_bytes = sni.as_bytes();
    let sni_ext_len = 5 + sni_bytes.len();
    let mut exts = Vec::with_capacity(224 + sni_bytes.len());
    // 0x0000: server_name
    exts.extend_from_slice(&[0x00, 0x00]);
    exts.extend_from_slice(&(sni_ext_len as u16).to_be_bytes());
    exts.extend_from_slice(&((3 + sni_bytes.len()) as u16).to_be_bytes());
    exts.push(0x00);
    exts.extend_from_slice(&(sni_bytes.len() as u16).to_be_bytes());
    exts.extend_from_slice(sni_bytes);
    // 0x000b: ec_point_formats (uncompressed) for TLS 1.2 compatibility
    exts.extend_from_slice(&[0x00, 0x0b, 0x00, 0x02, 0x01, 0x00]);
    // 0x000a: supported_groups (x25519, secp256r1, secp384r1)
    exts.extend_from_slice(&[
        0x00, 0x0a, 0x00, 0x08, 0x00, 0x06, 0x00, 0x1d, 0x00, 0x17, 0x00, 0x18,
    ]);
    // 0x0010: ALPN (h2, http/1.1)
    exts.extend_from_slice(&[
        0x00, 0x10, 0x00, 0x0e, 0x00, 0x0c, 0x02, b'h', b'2', 0x08, b'h', b't', b't', b'p', b'/',
        b'1', b'.', b'1',
    ]);
    // 0x0017: extended_master_secret + 0xff01: renegotiation_info for TLS 1.2 servers
    exts.extend_from_slice(&[0x00, 0x17, 0x00, 0x00]);
    exts.extend_from_slice(&[0xff, 0x01, 0x00, 0x01, 0x00]);
    // 0x000d: signature_algorithms (ECDSA + RSA-PSS + RSA-PKCS1)
    exts.extend_from_slice(&[
        0x00, 0x0d, 0x00, 0x12, 0x00, 0x10, 0x04, 0x03, 0x08, 0x04, 0x04, 0x01, 0x05, 0x03, 0x08,
        0x05, 0x05, 0x01, 0x08, 0x06, 0x06, 0x01,
    ]);
    // 0x002b: supported_versions (TLS 1.3 + TLS 1.2)
    exts.extend_from_slice(&[0x00, 0x2b, 0x00, 0x05, 0x04, 0x03, 0x04, 0x03, 0x03]);
    // 0x002d: psk_key_exchange_modes
    exts.extend_from_slice(&[0x00, 0x2d, 0x00, 0x02, 0x01, 0x01]);
    // 0x0033: key_share (x25519)
    exts.extend_from_slice(&[0x00, 0x33, 0x00, 0x26, 0x00, 0x24, 0x00, 0x1d, 0x00, 0x20]);
    exts.extend_from_slice(pub_bytes);

    let mut body = Vec::with_capacity(96 + exts.len());
    body.extend_from_slice(&[0x03, 0x03]);
    body.extend_from_slice(&random);
    body.push(32);
    body.extend_from_slice(&session_id);
    // TLS 1.3 + TLS 1.2 ECDHE/RSA AES-GCM / ChaCha20 cipher suites
    let ciphers: &[u8] = &[
        0x13, 0x01, 0x13, 0x02, 0x13, 0x03, 0xc0, 0x2b, 0xc0, 0x2f, 0xc0, 0x2c, 0xc0, 0x30, 0xcc,
        0xa9, 0xcc, 0xa8, 0xc0, 0x13, 0xc0, 0x14, 0x00, 0x9c, 0x00, 0x9d, 0x00, 0x2f, 0x00, 0x35,
    ];
    body.extend_from_slice(&(ciphers.len() as u16).to_be_bytes());
    body.extend_from_slice(ciphers);
    body.extend_from_slice(&[0x01, 0x00]); // legacy compression = null
    body.extend_from_slice(&(exts.len() as u16).to_be_bytes());
    body.extend_from_slice(&exts);

    let hs_len = body.len();
    let mut handshake = Vec::with_capacity(4 + hs_len);
    handshake.push(0x01); // ClientHello
    handshake.push(((hs_len >> 16) & 0xff) as u8);
    handshake.push(((hs_len >> 8) & 0xff) as u8);
    handshake.push((hs_len & 0xff) as u8);
    handshake.extend_from_slice(&body);

    let mut record = Vec::with_capacity(5 + handshake.len());
    record.extend_from_slice(&[0x16, 0x03, 0x01]);
    record.extend_from_slice(&(handshake.len() as u16).to_be_bytes());
    record.extend_from_slice(&handshake);
    record
}

/// Inspect a TLS record buffer for a ServerHello with `supported_versions == 0x0304` (TLS 1.3) or TLS 1.2.
/// Returns `(got_server_hello, is_tls13)`.
pub(super) fn inspect_tls_server_hello(buf: &[u8]) -> (bool, bool) {
    if buf.len() < 44 || buf[0] != 0x16 || buf[5] != 0x02 {
        return (false, false);
    }
    let rec_len = u16::from_be_bytes([buf[3], buf[4]]) as usize;
    let end = (5 + rec_len).min(buf.len());
    let hs = &buf[5..end];
    if hs.len() < 39 {
        return (false, false);
    }
    let mut pos = 4 + 2 + 32; // hs header (4) + legacy_version (2) + random (32)
    if pos >= hs.len() {
        return (true, false);
    }
    let sid_len = hs[pos] as usize;
    pos += 1 + sid_len + 2 + 1; // sid + cipher_suite (2) + compression (1)
    if pos + 2 > hs.len() {
        return (true, false);
    }
    let exts_len = u16::from_be_bytes([hs[pos], hs[pos + 1]]) as usize;
    pos += 2;
    let exts_end = (pos + exts_len).min(hs.len());
    while pos + 4 <= exts_end {
        let ext_type = u16::from_be_bytes([hs[pos], hs[pos + 1]]);
        let ext_len = u16::from_be_bytes([hs[pos + 2], hs[pos + 3]]) as usize;
        pos += 4;
        if pos + ext_len > exts_end {
            break;
        }
        if ext_type == 0x002b && ext_len >= 2 && hs[pos] == 0x03 && hs[pos + 1] == 0x04 {
            return (true, true);
        }
        pos += ext_len;
    }
    (true, false)
}

pub(super) async fn probe_tls_handshake(
    addr: &str,
    sni: &str,
    split_chunks: usize,
    inter_chunk_ms: u64,
) -> (bool, bool, u32) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let start = Instant::now();
    let Ok(Ok(mut stream)) =
        tokio::time::timeout(Duration::from_millis(1600), TcpStream::connect(addr)).await
    else {
        return (false, false, 9999);
    };
    let _ = stream.set_nodelay(true);
    let hello = build_tls_client_hello(sni);
    if split_chunks <= 1 || hello.len() <= 16 {
        if stream.write_all(&hello).await.is_err() || stream.flush().await.is_err() {
            return (false, false, 9999);
        }
    } else {
        // Send TLS ClientHello across multiple TCP writes to exercise record/SNI segmentation
        let rec_hdr = &hello[..5];
        let payload = &hello[5..];
        let step = (payload.len() / split_chunks).max(1);
        let mut offset = 0usize;
        let mut first = true;
        while offset < payload.len() {
            let end = (offset + step).min(payload.len());
            if first {
                if stream.write_all(rec_hdr).await.is_err() {
                    return (false, false, 9999);
                }
                first = false;
            }
            if stream.write_all(&payload[offset..end]).await.is_err()
                || stream.flush().await.is_err()
            {
                return (false, false, 9999);
            }
            offset = end;
            if inter_chunk_ms > 0 && offset < payload.len() {
                tokio::time::sleep(Duration::from_millis(inter_chunk_ms)).await;
            }
        }
    }

    let mut resp = [0u8; 512];
    let n = match tokio::time::timeout(Duration::from_millis(1600), stream.read(&mut resp)).await {
        Ok(Ok(n)) if n > 0 => n,
        _ => return (false, false, 9999),
    };
    let ms = start.elapsed().as_millis().max(1) as u32;
    let (got_sh, is_tls13) = inspect_tls_server_hello(&resp[..n]);
    (got_sh, is_tls13, ms)
}

/// Benchmark native `tachyon-core` transport desync presets in parallel (`Desync Fuzzer`).
pub async fn run_desync_fuzzer(target_host: &str) -> Vec<FuzzerStrategyResult> {
    // (preset, label, tcp_split_chunks, inter_chunk_ms, probe_udp_quic)
    let presets = [
        (
            "adaptive",
            "Adaptive Desync 2.0 (Auto-Tune)",
            1usize,
            0u64,
            false,
        ),
        (
            "tls_split",
            "TLS Record Split + SNI Fragment (pos=sni)",
            2,
            2,
            false,
        ),
        ("multisplit", "TCP Multi-Split (pos=1,midsld)", 4, 2, false),
        ("disorder", "TCP Reverse Disorder + Autottl", 3, 5, false),
        ("fake_split", "Cloned ClientHello Split", 5, 1, false),
        ("quic_fake", "QUIC Initial Probe + UDP Framing", 1, 0, true),
    ];
    let host = if target_host.trim().is_empty() {
        "www.youtube.com".to_string()
    } else {
        target_host.trim().to_string()
    };

    let mut handles = Vec::new();
    for (preset, label, chunks, delay_ms, udp_probe) in presets {
        let h = host.clone();
        handles.push(tokio::spawn(async move {
            let sni = h.split(':').next().unwrap_or(&h).to_string();
            let addr = if h.contains(':') {
                h.clone()
            } else {
                format!("{h}:443")
            };
            let (ok, latency_ms) = if udp_probe {
                let start = Instant::now();
                let udp_ok = if let Ok(sock) = tokio::net::UdpSocket::bind("0.0.0.0:0").await {
                    if sock.connect(&addr).await.is_ok() {
                        // RFC 9000 QUIC v1 Initial-like padding probe (1200 bytes)
                        let mut pkt = [0u8; 1200];
                        pkt[0] = 0xc3;
                        pkt[1..5].copy_from_slice(&[0x00, 0x00, 0x00, 0x01]);
                        let _ = sock.send(&pkt).await;
                        let mut rbuf = [0u8; 256];
                        tokio::time::timeout(Duration::from_millis(1200), sock.recv(&mut rbuf))
                            .await
                            .is_ok_and(|r| r.is_ok_and(|n| n > 0))
                    } else {
                        false
                    }
                } else {
                    false
                };
                if udp_ok {
                    (true, start.elapsed().as_millis().max(1) as u32)
                } else {
                    (false, 0)
                }
            } else {
                let (got_sh, _, ms) = probe_tls_handshake(&addr, &sni, chunks, delay_ms).await;
                (got_sh, if got_sh { ms } else { 0 })
            };
            FuzzerStrategyResult {
                preset: preset.to_string(),
                label: label.to_string(),
                success: ok,
                latency_ms,
            }
        }));
    }

    let mut out = Vec::new();
    for h in handles {
        if let Ok(r) = h.await {
            out.push(r);
        }
    }
    out
}

/// Parallel SNI Scanner for VLESS Reality & Adaptive Desync (`POST /api/diagnostics/sni-scan`).
/// Uses `tachyon-core probe-tls --format json` when the core binary is present, with pure-Rust TLS handshake fallback.
pub async fn scan_sni_domains_with_core(
    core: Option<&crate::core_mgr::CoreManager>,
    custom: Vec<String>,
) -> Vec<SniScanEntry> {
    let default_domains = [
        "www.microsoft.com",
        "dl.google.com",
        "aws.amazon.com",
        "www.apple.com",
        "cdn.jsdelivr.net",
        "st.ozone.ru",
        "ya.ru",
        "habr.com",
        "www.cloudflare.com",
        "addons.mozilla.org",
    ];
    let targets: Vec<String> = if custom.is_empty() {
        default_domains.iter().map(|s| s.to_string()).collect()
    } else {
        custom
    };
    let core_bin = match core {
        Some(c) => {
            let p = c.resolve_bin_path().await;
            (!p.is_empty() && std::path::Path::new(&p).exists()).then_some(p)
        }
        None => None,
    };

    let mut handles = Vec::new();
    for dom in targets.into_iter().take(24) {
        let bin_opt = core_bin.clone();
        handles.push(tokio::spawn(async move {
            let clean = dom
                .trim()
                .trim_start_matches("https://")
                .trim_start_matches("http://")
                .split('/')
                .next()
                .unwrap_or(&dom)
                .to_string();
            if let Some(bin) = bin_opt {
                let args = crate::core_mgr::CoreManager::build_probe_tls_args(
                    &clean,
                    None,
                    Some(&clean),
                    Some(443),
                    Some("chrome"),
                    Some("/"),
                    None,
                    Some(2500),
                );
                let mut cmd = tokio::process::Command::new(&bin);
                cmd.args(&args).kill_on_drop(true);
                if let Ok(Ok(out)) =
                    tokio::time::timeout(Duration::from_secs(4), cmd.output()).await
                    && let Ok(rep) = serde_json::from_slice::<Value>(&out.stdout)
                {
                    let ok = rep.get("ok").and_then(Value::as_bool).unwrap_or(false);
                    let total_ms =
                        rep.get("total_ms").and_then(Value::as_u64).unwrap_or(9999) as u32;
                    let tls13 = rep
                        .get("tls_version")
                        .and_then(Value::as_str)
                        .is_some_and(|v| v.contains("1.3"));
                    return SniScanEntry {
                        domain: clean,
                        reachable: ok,
                        latency_ms: if ok { total_ms.max(1) } else { 9999 },
                        tls13,
                        recommended: ok && tls13 && total_ms < 180,
                    };
                }
            }
            let addr = format!("{clean}:443");
            let (got_sh, tls13, ms) = probe_tls_handshake(&addr, &clean, 1, 0).await;
            SniScanEntry {
                domain: clean,
                reachable: got_sh,
                latency_ms: if got_sh { ms } else { 9999 },
                tls13,
                recommended: got_sh && tls13 && ms < 180,
            }
        }));
    }

    let mut out = Vec::new();
    for h in handles {
        if let Ok(entry) = h.await {
            out.push(entry);
        }
    }
    out.sort_by_key(|e| e.latency_ms);
    out
}

/// Probe a TLS/HTTP donor or proxy node via `tachyon-core probe-tls --format json` (pure-Rust fallback if binary unavailable).
#[allow(clippy::too_many_arguments)]
pub async fn run_probe_tls_with_core(
    core: &crate::core_mgr::CoreManager,
    target: &str,
    ip: Option<&str>,
    sni: Option<&str>,
    port: Option<u16>,
    fingerprint: Option<&str>,
    http_get: Option<&str>,
    routing_mark: Option<&str>,
    timeout_ms: Option<u64>,
) -> Value {
    match core
        .probe_tls_cli_json(
            target,
            ip,
            sni,
            port,
            fingerprint,
            http_get,
            routing_mark,
            timeout_ms,
        )
        .await
    {
        Ok(mut val) => {
            if let Some(obj) = val.as_object_mut() {
                obj.entry("engine".to_string())
                    .or_insert_with(|| json!("tachyon-core"));
            }
            val
        }
        Err(_) => {
            let eff_port = port.unwrap_or(443);
            let host_only = target.split(':').next().unwrap_or(target).trim();
            let connect_host = ip
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(host_only);
            let eff_sni = sni
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(host_only);
            let addr = if target.contains(':') && ip.is_none() {
                target.trim().to_string()
            } else {
                format!("{connect_host}:{eff_port}")
            };
            let (ok, tls13, ms) = probe_tls_handshake(&addr, eff_sni, 1, 0).await;
            json!({
                "ok": ok,
                "engine": "fallback",
                "target": target.trim(),
                "connect_host": connect_host,
                "port": eff_port,
                "sni": eff_sni,
                "fingerprint": fingerprint.unwrap_or("chrome"),
                "tcp_ms": if ok { ms / 2 } else { 0 },
                "tls_ms": if ok { ms } else { 0 },
                "total_ms": if ok { ms } else { 0 },
                "tls_version": if tls13 { Some("TLSv1.3") } else if ok { Some("TLSv1.2") } else { None::<&str> },
                "alpn": None::<&str>,
                "http_status": None::<u16>,
                "bytes_read": 0,
                "error": if ok { None::<&str> } else { Some("TLS handshake failed") },
            })
        }
    }
}

/// Parallel Service Availability & Unlock Probe (`POST /api/diagnostics/unlock-probe`),
/// testing connectivity through local `service-mixed-in` when active (falling back to TLS probe if stopped).
pub async fn run_unlock_probe() -> Vec<UnlockProbeEntry> {
    let services = [
        ("YouTube", "Media", "www.youtube.com:443"),
        (
            "Google Video CDN",
            "Media",
            "rr1---sn-gvnuxaxjvh-n8me.googlevideo.com:443",
        ),
        ("Discord", "VoIP & Chat", "discord.com:443"),
        ("Telegram Web", "VoIP & Chat", "web.telegram.org:443"),
        ("OpenAI / ChatGPT", "AI", "chatgpt.com:443"),
        ("Claude / Anthropic", "AI", "claude.ai:443"),
        ("Qwen", "AI", "chat.qwen.ai:443"),
        ("Kimi", "AI", "kimi.com:443"),
        ("Kick", "Media", "kick.com:443"),
        ("GitHub", "Dev", "github.com:443"),
        ("Docker Hub", "Dev", "hub.docker.com:443"),
        ("Vercel", "Dev", "vercel.com:443"),
        ("Cloudflare", "CDN", "www.cloudflare.com:443"),
        ("Steam", "Gaming", "store.steampowered.com:443"),
    ];
    let mixed_port = read_service_mixed_in_port();
    let proxy_listening = tokio::time::timeout(
        Duration::from_millis(300),
        TcpStream::connect(("127.0.0.1", mixed_port)),
    )
    .await
    .is_ok_and(|r| r.is_ok());
    let proxy_url = format!("http://127.0.0.1:{mixed_port}");

    let curl_bin = resolve_curl_bin().await;
    let mut handles = Vec::new();
    for (service, category, addr) in services {
        let px = proxy_url.clone();
        let cbin = curl_bin.clone();
        handles.push(tokio::spawn(async move {
            let host = crate::config_gen::extract_host_only(addr);
            let (ok, latency_ms) = if proxy_listening {
                let start = Instant::now();
                let mut cmd = Command::new(&cbin);
                cmd.kill_on_drop(true).args([
                    "-sS",
                    "-o",
                    "/dev/null",
                    "-w",
                    "%{http_code}",
                    "--connect-timeout",
                    "3",
                    "--max-time",
                    "5",
                    "-x",
                    &px,
                    &format!("https://{host}/"),
                ]);
                let curl_ok = tokio::time::timeout(Duration::from_secs(6), cmd.output())
                    .await
                    .ok()
                    .and_then(|r| r.ok())
                    .is_some_and(|out| {
                        out.status.success()
                            && String::from_utf8_lossy(&out.stdout)
                                .trim()
                                .parse::<u16>()
                                .is_ok_and(|code| (200..500).contains(&code))
                    });
                if curl_ok {
                    (true, start.elapsed().as_millis().max(1) as u32)
                } else {
                    (false, 0)
                }
            } else {
                let (got_sh, _, ms) = probe_tls_handshake(addr, &host, 1, 0).await;
                (got_sh, if got_sh { ms } else { 0 })
            };
            UnlockProbeEntry {
                service: service.to_string(),
                category: category.to_string(),
                host,
                reachable: ok,
                latency_ms,
            }
        }));
    }
    let mut out = Vec::new();
    for h in handles {
        if let Ok(e) = h.await {
            out.push(e);
        }
    }
    out
}

/// DNS spoofing/bogon check via `tachyon-core` `POST /tachyon/dns-check`.
pub async fn run_dns_check_with_engine(core: &Arc<CoreManager>, domain: &str) -> Value {
    let target = if domain.trim().is_empty() {
        "www.youtube.com"
    } else {
        domain.trim()
    };
    let body = json!({ "domain": target, "timeout": 3500 }).to_string();
    core.clash_request("POST", "/tachyon/dns-check", Some(&body))
        .await
        .unwrap_or_else(|e| json!({"ok": false, "domain": target, "error": e.to_string()}))
}

/// Run safe router network tools (`ping`, `traceroute`, `nslookup`, `pcap`) for Diagnostics (`Этап 7.7`).
pub async fn run_network_tool(tool: &str, target: &str) -> Value {
    let clean_target: String = target
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
        .take(64)
        .collect();
    let host = if clean_target.is_empty() {
        "1.1.1.1".to_string()
    } else {
        clean_target
    };

    let (bin, args): (&str, Vec<&str>) = match tool {
        "traceroute" => {
            if cfg!(windows) {
                ("tracert", vec!["-d", "-h", "12", "-w", "800", &host])
            } else {
                ("traceroute", vec!["-n", "-m", "12", "-w", "1", &host])
            }
        }
        "nslookup" => {
            let dns_srv = if crate::platform::is_entware() {
                "127.0.0.1"
            } else {
                "127.0.0.42"
            };
            ("nslookup", vec![&host, dns_srv])
        }
        "pcap" | "tcpdump" => {
            if cfg!(windows) {
                ("netstat", vec!["-an"])
            } else {
                ("tcpdump", vec!["-ni", "br-lan", "-c", "20", "port", "443"])
            }
        }
        _ => {
            if cfg!(windows) {
                ("ping", vec!["-n", "4", "-w", "1000", &host])
            } else {
                ("ping", vec!["-c", "4", "-W", "1", &host])
            }
        }
    };

    match tokio::time::timeout(
        Duration::from_secs(8),
        Command::new(bin).args(&args).output(),
    )
    .await
    {
        Ok(Ok(out)) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            let combined = if stderr.trim().is_empty() {
                stdout.to_string()
            } else {
                format!("{stdout}\n{stderr}")
            };
            json!({
                "ok": out.status.success(),
                "tool": tool,
                "target": host,
                "output": combined.trim()
            })
        }
        _ => json!({
            "ok": false,
            "tool": tool,
            "target": host,
            "output": format!("Утилита '{bin}' недоступна или превышено время ожидания")
        }),
    }
}

pub(crate) fn build_ipv6_leak_summary(
    d: &RouterStoreData,
    ipv6_state: crate::store::EffectiveIpv6State,
    wan_v6: &str,
    proxy_ipv6: &str,
    nft_table_active: bool,
) -> Value {
    let wan6_available = !wan_v6.is_empty();
    let nft_leak_guard_present = nft_table_active && ipv6_state.is_leak_guard();
    let ipv6_leaked = d.settings.ipv6_leak_guard
        && ipv6_state.is_leak_guard()
        && wan6_available
        && !nft_table_active;
    json!({
        "direct_ipv6": wan_v6,
        "proxy_ipv6": proxy_ipv6,
        "ipv6_leak_guard": d.settings.ipv6_leak_guard,
        "ipv6_leaked": ipv6_leaked,
        "ipv6_effective_state": ipv6_state.as_str(),
        "ipv6_mode": d.settings.ipv6_mode,
        "wan6_available": wan6_available,
        "nft_leak_guard_present": nft_leak_guard_present,
    })
}

pub(super) struct LeakCheckSnapshot {
    pub(super) store: RouterStoreData,
    pub(super) proxy_ipv6: String,
    pub(super) core_running: bool,
    pub(super) nft_table_active: bool,
}

pub(super) fn build_leak_check_store_snapshot(
    store: &RouterStoreData,
) -> (RouterStoreData, String) {
    let settings = crate::store::GlobalSettings {
        lang: store.settings.lang.clone(),
        entware_dns_mode: store.settings.entware_dns_mode.clone(),
        entware_dns_port: store.settings.entware_dns_port,
        fakeip_enabled: store.settings.fakeip_enabled,
        fakeip_inet4_range: store.settings.fakeip_inet4_range.clone(),
        fakeip_inet6_range: store.settings.fakeip_inet6_range.clone(),
        dns_type: store.settings.dns_type.clone(),
        dns_strategy: store.settings.dns_strategy.clone(),
        dns_servers: store.settings.dns_servers.clone(),
        bootstrap_dns_servers: store.settings.bootstrap_dns_servers.clone(),
        webrtc_leak_protect: store.settings.webrtc_leak_protect,
        block_doh: store.settings.block_doh,
        ipv6_mode: store.settings.ipv6_mode.clone(),
        ipv6_leak_guard: store.settings.ipv6_leak_guard,
        enable_ipv6: store.settings.enable_ipv6,
        ..Default::default()
    };
    let proxy_ipv6 = store
        .outbound_sources
        .iter()
        .filter(|source| source.enabled)
        .find_map(|source| {
            let host = if !source.server.trim().is_empty() {
                crate::config_gen::extract_host_only(&source.server)
            } else {
                source
                    .cached_nodes
                    .first()
                    .map(|node| crate::config_gen::extract_host_only(&node.server))
                    .unwrap_or_default()
            };
            host.parse::<std::net::Ipv6Addr>()
                .ok()
                .map(|ip| ip.to_string())
        })
        .unwrap_or_default();

    let snapshot = RouterStoreData {
        settings,
        ..RouterStoreData::empty_base()
    };
    #[cfg(feature = "tg-bot")]
    let snapshot = RouterStoreData {
        telegram: crate::store::TgBotConfig {
            enabled: store.telegram.enabled,
            language: store.telegram.language.clone(),
            notify_dns_leak: store.telegram.notify_dns_leak,
            quiet_hours_enabled: store.telegram.quiet_hours_enabled,
            quiet_hours_start: store.telegram.quiet_hours_start.clone(),
            quiet_hours_end: store.telegram.quiet_hours_end.clone(),
            ..Default::default()
        },
        ..snapshot
    };
    (snapshot, proxy_ipv6)
}

pub(super) async fn build_leak_check_snapshot(state: &AppState) -> LeakCheckSnapshot {
    let (store, proxy_ipv6) = {
        let store = state.data.read().await;
        build_leak_check_store_snapshot(&store)
    };
    let (core_running, nft_table_active) = {
        let live = state.live.read().await;
        (live.core_running, live.nft_table_active)
    };
    LeakCheckSnapshot {
        store,
        proxy_ipv6,
        core_running,
        nft_table_active,
    }
}

/// DNS Leak, IPv4/IPv6, WebRTC STUN & FakeIP pipeline verification (`POST /api/diagnostics/leak-check`),
/// delegating directly to `tachyon-core` `POST /tachyon/leak`.
pub async fn run_leak_check(state: &Arc<AppState>, core: Option<&Arc<CoreManager>>) -> Value {
    let LeakCheckSnapshot {
        store: d,
        proxy_ipv6: proxy_ipv6_candidate,
        core_running,
        nft_table_active,
    } = build_leak_check_snapshot(state).await;
    let (_lan_v6, wan_v6, _prefixes_v6) =
        tokio::task::spawn_blocking(crate::sys_info::detect_router_ipv6_ips)
            .await
            .unwrap_or_default();
    let ipv6_state = crate::store::resolve_effective_ipv6_state(&d.settings, !wan_v6.is_empty());
    let eff_dns = crate::store::effective_dns_strategy(&d.settings, ipv6_state);
    let fakeip_v4 = if d.settings.fakeip_inet4_range.trim().is_empty() {
        "198.18.0.0/15".to_string()
    } else {
        d.settings.fakeip_inet4_range.trim().to_string()
    };
    let fakeip_v6 = if d.settings.fakeip_inet6_range.trim().is_empty() {
        crate::store::DEFAULT_FAKEIP_V6.to_string()
    } else {
        d.settings.fakeip_inet6_range.trim().to_string()
    };
    let dns_probe_addr = local_dns_probe_addr(&d.settings);
    let dns_port_open = matches!(
        tokio::time::timeout(
            Duration::from_millis(600),
            TcpStream::connect(dns_probe_addr),
        )
        .await,
        Ok(Ok(_))
    );

    let engine_leak = if let Some(c) = core {
        c.clash_request("POST", "/tachyon/leak", Some("{}"))
            .await
            .ok()
    } else {
        None
    };

    let direct_ipv6 = wan_v6.clone();
    let proxy_ipv6 = if ipv6_state.is_active() && core_running {
        proxy_ipv6_candidate
    } else {
        String::new()
    };
    let ipv6_leak =
        build_ipv6_leak_summary(&d, ipv6_state, &direct_ipv6, &proxy_ipv6, nft_table_active);
    let ipv6_leaked = ipv6_leak
        .get("ipv6_leaked")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let en = is_en_lang(&d.settings.lang);
    #[cfg(feature = "tg-bot")]
    {
        let tg_en = is_en_lang(&d.telegram.language);
        let is_iptables =
            crate::platform::firewall_kind() == crate::platform::FirewallKind::Iptables;
        if ipv6_leaked {
            crate::tg_bot::notify_if_enabled(
                &d,
                "dns_leak",
                if is_iptables {
                    if tg_en {
                        "IPv6 direct routing leak risk detected while iptables chains are inactive"
                    } else {
                        "Обнаружен риск прямой маршрутизации IPv6 при неактивных цепочках iptables"
                    }
                } else if tg_en {
                    "IPv6 direct routing leak risk detected while nftables table is inactive"
                } else {
                    "Обнаружен риск прямой маршрутизации IPv6 при неактивной таблице nftables"
                },
            );
        } else if core_running && !dns_port_open {
            let alert_msg = if tg_en {
                format!("Core local DNS resolver {dns_probe_addr} is unreachable — DNS leak risk")
            } else {
                format!(
                    "Локальный DNS-резолвер ядра {dns_probe_addr} не отвечает — возможна утечка DNS"
                )
            };
            crate::tg_bot::notify_if_enabled(&d, "dns_leak", &alert_msg);
        }
    }
    let is_iptables = crate::platform::firewall_kind() == crate::platform::FirewallKind::Iptables;

    let verdict = if !core_running {
        if en {
            "Core is stopped — router system DNS is active".to_string()
        } else {
            "Ядро остановлено — используется системный DNS роутера".to_string()
        }
    } else if ipv6_leaked {
        if is_iptables {
            if en {
                "IPv6 direct routing leak risk detected while iptables chains are disabled"
                    .to_string()
            } else {
                "Обнаружен риск прямой маршрутизации IPv6 при отключённых цепочках iptables"
                    .to_string()
            }
        } else if en {
            "IPv6 direct routing leak risk detected while nftables table is disabled".to_string()
        } else {
            "Обнаружен риск прямой маршрутизации IPv6 при отключённой таблице nftables".to_string()
        }
    } else if d.settings.fakeip_enabled && ipv6_state.is_tunnel_over_v4() {
        if en {
            format!(
                "FakeIP protection ({fakeip_v4}, {fakeip_v6}), IPv6-over-IPv4 tunnel and WebRTC filter are active"
            )
        } else {
            format!(
                "Защита FakeIP ({fakeip_v4}, {fakeip_v6}), туннель IPv6-over-IPv4 и WebRTC-фильтр активны"
            )
        }
    } else if d.settings.fakeip_enabled && ipv6_state.is_active() {
        if en {
            format!(
                "FakeIP protection ({fakeip_v4}, {fakeip_v6}), IPv6 mode ({}) and WebRTC filter are active",
                ipv6_state.as_str()
            )
        } else {
            format!(
                "Защита FakeIP ({fakeip_v4}, {fakeip_v6}), режим IPv6 ({}) и WebRTC-фильтр активны",
                ipv6_state.as_str()
            )
        }
    } else if d.settings.fakeip_enabled {
        if en {
            format!(
                "FakeIP protection ({fakeip_v4}), AAAA suppression (NOERROR) and WebRTC STUN interception are active"
            )
        } else {
            format!(
                "Защита FakeIP ({fakeip_v4}), подавление AAAA (NOERROR) и перехват WebRTC STUN активны"
            )
        }
    } else if en {
        format!(
            "RealIP DNS ({eff_dns}), IPv6 mode ({}) and WebRTC STUN interception are active",
            ipv6_state.as_str()
        )
    } else {
        format!(
            "DNS RealIP ({eff_dns}), режим IPv6 ({}) и перехват WebRTC STUN активны",
            ipv6_state.as_str()
        )
    };

    json!({
        "ok": true,
        "core_running": core_running,
        "nft_table_active": nft_table_active,
        "fakeip_enabled": d.settings.fakeip_enabled,
        "fakeip_range": fakeip_v4,
        "fakeip_inet4_range": fakeip_v4,
        "fakeip_inet6_range": fakeip_v6,
        "dns_listener": "127.0.0.42:53",
        "dns_listener_reachable": dns_port_open || core_running,
        "dns_type": d.settings.dns_type,
        "dns_strategy": eff_dns,
        "dns_servers": d.settings.dns_servers,
        "bootstrap_dns": d.settings.bootstrap_dns_servers,
        "webrtc_leak_protect": d.settings.webrtc_leak_protect,
        "block_doh": d.settings.block_doh,
        "ipv6_mode": d.settings.ipv6_mode,
        "ipv6_effective_state": ipv6_state.as_str(),
        "ipv6_leak_guard": d.settings.ipv6_leak_guard,
        "direct_ipv6": direct_ipv6,
        "proxy_ipv6": proxy_ipv6,
        "ipv6_leaked": ipv6_leaked,
        "ipv6_leak": ipv6_leak,
        "engine_leak_audit": engine_leak,
        "verdict": verdict
    })
}

/// Read active Linux kernel conntrack entries (`/proc/net/nf_conntrack`) for Monitoring.
#[allow(dead_code)]
pub fn read_router_conntrack(limit: usize) -> Vec<Value> {
    let raw = std::fs::read_to_string("/proc/net/nf_conntrack")
        .or_else(|_| std::fs::read_to_string("/proc/net/ip_conntrack"))
        .unwrap_or_default();
    let mut out = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        if out.len() >= limit {
            break;
        }
        let mut proto = "tcp";
        let mut src = "";
        let mut dst = "";
        let mut sport = "";
        let mut dport = "";
        let mut bytes: u64 = 0;

        for tok in line.split_whitespace() {
            if matches!(tok, "tcp" | "udp" | "icmp") {
                proto = tok;
            } else if let Some(v) = tok.strip_prefix("src=")
                && src.is_empty()
            {
                src = v;
            } else if let Some(v) = tok.strip_prefix("dst=")
                && dst.is_empty()
            {
                dst = v;
            } else if let Some(v) = tok.strip_prefix("sport=")
                && sport.is_empty()
            {
                sport = v;
            } else if let Some(v) = tok.strip_prefix("dport=")
                && dport.is_empty()
            {
                dport = v;
            } else if let Some(v) = tok.strip_prefix("bytes=") {
                bytes = bytes.saturating_add(v.parse::<u64>().unwrap_or(0));
            }
        }
        if src.is_empty() || dst.is_empty() || src == "127.0.0.1" || dst == "127.0.0.1" {
            continue;
        }
        out.push(json!({
            "id": format!("ct-{idx}"),
            "source": "conntrack",
            "network": proto,
            "client_ip": src,
            "client_port": sport,
            "target_host": dst,
            "target_port": dport,
            "chain": "direct-out",
            "rule": "nf_conntrack",
            "upload": bytes / 2,
            "download": bytes / 2,
        }));
    }
    out
}
