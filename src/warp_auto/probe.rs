//! Candidate endpoint generation and isolated tachyon-core SOCKS5 verification probes.

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rand::seq::SliceRandom;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

use crate::core_mgr::{CoreManager, WarpAccountBundle};
use crate::crypto_gen::write_bytes_with_mode_if_changed;
use crate::store::{OutboundSource, unix_now_secs};

use super::policy::{
    candidate_matches_all_checks, matches_geo_filters, slot_matches_current_policy,
    strip_pem_armour, validate_custom_probe_url,
};
use super::types::*;

pub fn expand_custom_target_entries(raw_targets: &[String]) -> Vec<(String, Option<u16>)> {
    let mut out = Vec::new();
    for raw in raw_targets {
        for tok in raw.split([',', ';', ' ', '\t', '\n', '\r']) {
            let t = tok.trim();
            if t.is_empty() {
                continue;
            }
            if let Ok(ip) = t.parse::<IpAddr>() {
                out.push((ip.to_string(), None));
                continue;
            }
            if let Some((ip_part, port_part)) = t.rsplit_once(':')
                && let Ok(port) = port_part.parse::<u16>()
                && !ip_part.contains('/')
            {
                let host = ip_part.trim_matches(['[', ']']);
                if host.parse::<IpAddr>().is_ok() {
                    out.push((host.to_string(), Some(port)));
                    continue;
                }
            }
            if let Some((net_s, prefix_s)) = t.split_once('/')
                && let (Ok(IpAddr::V4(v4)), Ok(prefix)) =
                    (net_s.parse::<IpAddr>(), prefix_s.parse::<u8>())
                && (20..=32).contains(&prefix)
            {
                let host_bits = 32 - u32::from(prefix);
                let total = 1u32 << host_bits;
                let base = u32::from(v4) & (!0u32).checked_shl(host_bits).unwrap_or(0);
                let step = (total / 4).max(1);
                let mut offset = if prefix < 31 { 1 } else { 0 };
                let mut count = 0usize;
                while offset < total && count < 6 {
                    let ip = Ipv4Addr::from(base + offset);
                    out.push((ip.to_string(), None));
                    offset += step;
                    count += 1;
                }
            }
        }
    }
    out
}

pub fn generate_candidate_endpoints(
    src: &OutboundSource,
    limit_per_proto: usize,
) -> Vec<CandidateEndpoint> {
    let proto = WarpAutoProtocol::parse(&src.warp_auto_protocol);
    let sni = resolve_effective_masque_sni(src);
    let protos: Vec<&str> = match proto {
        WarpAutoProtocol::Auto => vec!["awg31", "masque", "masque-h2"],
        WarpAutoProtocol::Awg20 => vec!["awg20"],
        WarpAutoProtocol::Awg31 => vec!["awg31"],
        WarpAutoProtocol::Masque => vec!["masque"],
        WarpAutoProtocol::MasqueH2 => vec!["masque-h2"],
        WarpAutoProtocol::Wg => vec!["wg"],
    };

    let custom = expand_custom_target_entries(&src.warp_auto_custom_targets);
    let mut rng = rand::thread_rng();
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for p in protos {
        let mut batch = Vec::new();
        for (host, opt_port) in &custom {
            let port = opt_port.unwrap_or(if p.starts_with("masque") { 443 } else { 2408 });
            let ep = format_endpoint(host, port);
            if seen.insert(format!("{p}:{ep}")) {
                batch.push(CandidateEndpoint {
                    protocol: p.to_string(),
                    endpoint: ep,
                    host: host.clone(),
                    port,
                    sni: if is_masque_protocol(p) {
                        sni.clone()
                    } else {
                        String::new()
                    },
                });
            }
        }
        match p {
            "masque" => {
                // Prioritize :443 and :8443 across all H3 anycast IPs before dead fallback ports.
                let mut ordered_ports: Vec<u16> = vec![443, 8443];
                for &port in BUILTIN_MASQUE_PORTS {
                    if !ordered_ports.contains(&port) {
                        ordered_ports.push(port);
                    }
                }
                for port in ordered_ports {
                    for &ip in BUILTIN_MASQUE_H3_IPS {
                        let ep = format_endpoint(ip, port);
                        if seen.insert(format!("{p}:{ep}")) {
                            batch.push(CandidateEndpoint {
                                protocol: p.to_string(),
                                endpoint: ep,
                                host: ip.to_string(),
                                port,
                                sni: sni.clone(),
                            });
                        }
                    }
                }
            }
            "masque-h2" => {
                let mut h2_ips = Vec::new();
                for cidr in BUILTIN_MASQUE_H2_CIDRS {
                    let expanded = expand_custom_target_entries(&[cidr.to_string()]);
                    for (ip, _) in expanded {
                        h2_ips.push(ip);
                    }
                }
                h2_ips.shuffle(&mut rng);
                let sampled: Vec<String> = h2_ips.into_iter().take(6).collect();
                for &port in &[443u16, 8443, 4443, 1701, 8095] {
                    for ip in &sampled {
                        let ep = format_endpoint(ip, port);
                        if seen.insert(format!("{p}:{ep}")) {
                            batch.push(CandidateEndpoint {
                                protocol: p.to_string(),
                                endpoint: ep,
                                host: ip.clone(),
                                port,
                                sni: sni.clone(),
                            });
                        }
                    }
                }
            }
            _ => {
                let mut cidrs: Vec<&str> = BUILTIN_WG_CIDRS.to_vec();
                cidrs.shuffle(&mut rng);
                for cidr in cidrs {
                    if let Some((net_s, _)) = cidr.split_once('/')
                        && let Ok(IpAddr::V4(v4)) = net_s.parse::<IpAddr>()
                    {
                        let o = v4.octets();
                        let host_octet: u8 = (rand::random::<u8>() % 200).saturating_add(1);
                        let ip = format!("{}.{}.{}.{}", o[0], o[1], o[2], host_octet);
                        let port = *BUILTIN_WG_PORTS.choose(&mut rng).unwrap_or(&2408);
                        let ep = format_endpoint(&ip, port);
                        if seen.insert(format!("{p}:{ep}")) {
                            batch.push(CandidateEndpoint {
                                protocol: p.to_string(),
                                endpoint: ep,
                                host: ip,
                                port,
                                sni: String::new(),
                            });
                        }
                    }
                }
            }
        }
        batch.truncate(limit_per_proto);
        out.extend(batch);
    }
    out
}

pub(super) fn format_endpoint(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

pub(super) fn pick_ephemeral_port() -> anyhow::Result<u16> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    Ok(listener.local_addr()?.port())
}

pub(super) struct ProbeChildGuard(Option<tokio::process::Child>);

impl ProbeChildGuard {
    async fn kill_and_wait(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill().await;
            let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
        }
    }

    fn take(&mut self) -> Option<tokio::process::Child> {
        self.0.take()
    }
}

impl Drop for ProbeChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.start_kill();
        }
    }
}

pub fn cleanup_stale_warp_probe_artifacts() {
    if !active_scans_map()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_empty()
    {
        return;
    }

    #[cfg(target_os = "linux")]
    if let Ok(entries) = std::fs::read_dir("/proc") {
        let self_pid = std::process::id();
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(pid_str) = name.to_str() else {
                continue;
            };
            let Ok(pid) = pid_str.parse::<u32>() else {
                continue;
            };
            if pid == 0 || pid == self_pid {
                continue;
            }
            let Ok(raw_cmd) = std::fs::read(entry.path().join("cmdline")) else {
                continue;
            };
            let cmd = String::from_utf8_lossy(&raw_cmd).replace('\0', " ");
            if cmd.contains("tachyon_warp_probe_") && cmd.contains("probe.json") {
                let _ = std::process::Command::new("kill")
                    .args(["-9", pid_str])
                    .status();
            }
        }
    }

    let Ok(base) = warp_auto_runtime_tmpfs_dir() else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(&base) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if name_str.starts_with("tachyon_warp_probe_") {
            let _ = std::fs::remove_dir_all(entry.path());
        } else if name_str.starts_with("scan-progress-") && name_str.ends_with(".json") {
            let _ = cleanup_if_stale_progress_file(&entry.path());
        }
    }
}

pub(super) struct TempDirGuard {
    pub(super) path: PathBuf,
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

pub(super) async fn wait_cancelled_or_deadline(
    ctrl: Option<&Arc<ScanControl>>,
    deadline: Instant,
) -> &'static str {
    let now = Instant::now();
    let rem = deadline.saturating_duration_since(now);
    let sleep_fut = tokio::time::sleep(rem);
    if let Some(c) = ctrl {
        if c.is_cancelled() {
            return "cancelled_by_user";
        }
        tokio::select! {
            _ = c.cancel_notify.notified() => "cancelled_by_user",
            _ = sleep_fut => "scan_timeout",
        }
    } else {
        sleep_fut.await;
        "scan_timeout"
    }
}

pub(super) async fn run_cancellable_cmd(
    mut cmd: Command,
    timeout: Duration,
    ctrl: Option<&Arc<ScanControl>>,
    deadline: Instant,
) -> Result<std::process::Output, &'static str> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|_| "spawn_failed")?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let read_out = async move {
        const MAX_CMD_STDOUT: u64 = 4 * 1024 * 1024;
        const MAX_CMD_STDERR: u64 = 64 * 1024;
        let out_fut = async {
            let mut out_buf = Vec::new();
            if let Some(s) = stdout {
                let _ = s.take(MAX_CMD_STDOUT).read_to_end(&mut out_buf).await;
            }
            out_buf
        };
        let err_fut = async {
            let mut err_buf = Vec::new();
            if let Some(s) = stderr {
                let _ = s.take(MAX_CMD_STDERR).read_to_end(&mut err_buf).await;
            }
            err_buf
        };
        tokio::join!(out_fut, err_fut)
    };
    let rem = deadline.saturating_duration_since(Instant::now());
    let wait_budget = timeout.min(rem.max(Duration::from_millis(50)));
    if let Some(c) = ctrl
        && c.is_cancelled()
    {
        let _ = child.kill().await;
        let _ = child.wait().await;
        return Err("cancelled_by_user");
    }
    let res = tokio::select! {
        r = tokio::time::timeout(wait_budget, async {
            let (out_buf, err_buf) = read_out.await;
            let status = child.wait().await;
            (status, out_buf, err_buf)
        }) => match r {
            Ok((Ok(status), stdout, stderr)) => Ok(std::process::Output { status, stdout, stderr }),
            _ => Err("timeout"),
        },
        reason = wait_cancelled_or_deadline(ctrl, deadline) => Err(reason),
    };
    if res.is_err() {
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
    res
}

pub(super) async fn curl_via_proxy(
    proxy_port: u16,
    url: &str,
    referer: Option<&str>,
    max_filesize: Option<u64>,
    timeout_secs: u64,
    ctrl: Option<&Arc<ScanControl>>,
    deadline: Instant,
) -> (bool, u16, usize, u32, String) {
    let px = format!("http://127.0.0.1:{proxy_port}");
    let mut args = vec![
        "-sS".to_string(),
        "--proto".to_string(),
        "=http,https".to_string(),
        "--max-redirs".to_string(),
        "0".to_string(),
        "--proxy".to_string(),
        px,
        "--connect-timeout".to_string(),
        "4".to_string(),
        "--max-time".to_string(),
        timeout_secs.to_string(),
        "-w".to_string(),
        "\n__HTTP:%{http_code}\n__SIZE:%{size_download}".to_string(),
    ];
    if let Some(ref_val) = referer {
        args.push("-H".to_string());
        args.push(format!("Referer: {ref_val}"));
    }
    if let Some(max_b) = max_filesize {
        args.push("--max-filesize".to_string());
        args.push(max_b.to_string());
    }
    args.push("--".to_string());
    args.push(url.to_string());

    let started = Instant::now();
    let mut cmd = Command::new(crate::diagnostics::resolve_curl_bin().await);
    cmd.args(&args);
    let out = match run_cancellable_cmd(cmd, Duration::from_secs(timeout_secs + 2), ctrl, deadline)
        .await
    {
        Ok(o) => o,
        Err(reason) => {
            return (
                false,
                0,
                0,
                started.elapsed().as_millis().max(1) as u32,
                reason.to_string(),
            );
        }
    };
    let elapsed_ms = started.elapsed().as_millis().max(1) as u32;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut code = 0u16;
    let mut size = 0usize;
    let mut body_lines = Vec::new();
    for line in stdout.lines() {
        if let Some(v) = line.strip_prefix("__HTTP:") {
            code = v.trim().parse().unwrap_or(0);
        } else if let Some(v) = line.strip_prefix("__SIZE:") {
            size = v.trim().parse().unwrap_or(0);
        } else {
            body_lines.push(line);
        }
    }
    let body = body_lines.join("\n");
    if !out.status.success() && code == 0 {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return (false, 0, 0, elapsed_ms, err);
    }
    (out.status.success(), code, size, elapsed_ms, body)
}

pub(super) fn find_header_end(buf: &[u8]) -> Option<(usize, usize)> {
    let crlf = buf.windows(4).position(|w| w == b"\r\n\r\n");
    let lf = buf.windows(2).position(|w| w == b"\n\n");
    match (crlf, lf) {
        (Some(a), Some(b)) => {
            if a <= b {
                Some((a, 4))
            } else {
                Some((b, 2))
            }
        }
        (Some(a), None) => Some((a, 4)),
        (None, Some(b)) => Some((b, 2)),
        (None, None) => None,
    }
}

/// Parses `curl -sS -i --no-buffer` output when routed via an HTTP proxy
/// (which emits `HTTP/1.1 200 Connection established` before origin headers).
#[cfg(test)]
pub(crate) fn parse_proxied_curl_include_response(raw: &[u8]) -> Option<(u16, String)> {
    let (code, next_pos) = parse_proxied_curl_include_offset(raw)?;
    let body = String::from_utf8_lossy(raw.get(next_pos..).unwrap_or(&[])).into_owned();
    Some((code, body))
}

pub(crate) fn is_valid_googlevideo_report_mapping(code: u16, body: &str) -> bool {
    if code != 200 || body.len() < 32 {
        return false;
    }
    body.lines().any(|line| {
        if let Some((_, rhs)) = line.split_once("=>") {
            let cluster = rhs.trim().split([' ', '(', '\t']).next().unwrap_or("");
            cluster.len() >= 4
                && cluster
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-')
        } else {
            false
        }
    })
}

/// Parses HTTP status code and payload byte offset from `curl -i` output over a proxy CONNECT tunnel.
/// Skips leading `200 Connection established` and either all `1xx` (`skip_all_1xx = true`) or `100 Continue` only.
pub(super) fn parse_proxied_http_status_and_offset(
    raw: &[u8],
    skip_all_1xx: bool,
) -> Option<(u16, usize)> {
    let mut pos = 0usize;
    for _ in 0..4 {
        let slice = raw.get(pos..)?;
        let (hdr_end, sep_len) = find_header_end(slice)?;
        let hdr_text = String::from_utf8_lossy(&slice[..hdr_end]);
        let first_line = hdr_text.lines().next().unwrap_or("").trim();
        if !first_line.starts_with("HTTP/") {
            return None;
        }
        let code = first_line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(0);
        let lower_line = first_line.to_ascii_lowercase();
        let next_pos = pos + hdr_end + sep_len;
        let skip_1xx = if skip_all_1xx {
            (100..200).contains(&code)
        } else {
            code == 100
        };
        if lower_line.contains("connection established") || skip_1xx {
            pos = next_pos;
            continue;
        }
        return Some((code, next_pos));
    }
    None
}

fn parse_proxied_curl_include_offset(raw: &[u8]) -> Option<(u16, usize)> {
    parse_proxied_http_status_and_offset(raw, true)
}

/// Streams a response through the HTTP proxy up to `max_body_bytes` and kills curl early.
/// Enforces `--proto =http,https --max-redirs 0` and stops promptly on cancel/deadline.
pub(super) async fn curl_via_proxy_capped(
    proxy_port: u16,
    url: &str,
    max_body_bytes: usize,
    timeout_secs: u64,
    ctrl: Option<&Arc<ScanControl>>,
    deadline: Instant,
) -> (bool, u16, usize, u32, String) {
    curl_via_proxy_custom_capped(
        proxy_port,
        "GET",
        url,
        &[],
        None,
        max_body_bytes,
        timeout_secs,
        ctrl,
        deadline,
    )
    .await
}

/// Streams a custom HTTP request (method, extra headers, optional public body) through the proxy
/// while enforcing a hard streaming byte ceiling on `stdout`.
#[allow(clippy::too_many_arguments)]
pub(super) async fn curl_via_proxy_custom_capped(
    proxy_port: u16,
    method: &str,
    url: &str,
    extra_headers: &[&str],
    body_payload: Option<&str>,
    max_body_bytes: usize,
    timeout_secs: u64,
    ctrl: Option<&Arc<ScanControl>>,
    deadline: Instant,
) -> (bool, u16, usize, u32, String) {
    let px = format!("http://127.0.0.1:{proxy_port}");
    let t_str = timeout_secs.to_string();
    let mut cmd = Command::new(crate::diagnostics::resolve_curl_bin().await);
    cmd.args([
        "-sS",
        "-i",
        "--no-buffer",
        "--proto",
        "=http,https",
        "--max-redirs",
        "0",
        "--proxy",
        &px,
        "--connect-timeout",
        "4",
        "--max-time",
        &t_str,
    ]);
    if !method.eq_ignore_ascii_case("GET") {
        cmd.args(["-X", method]);
    }
    for h in extra_headers {
        cmd.args(["-H", *h]);
    }
    if let Some(payload) = body_payload {
        cmd.args(["-d", payload]);
    }
    cmd.arg("--")
        .arg(url)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let started = Instant::now();
    if let Some(c) = ctrl
        && c.is_cancelled()
    {
        return (false, 0, 0, 1, "cancelled_by_user".to_string());
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return (false, 0, 0, 0, format!("curl spawn error: {e}")),
    };
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill().await;
        return (false, 0, 0, 0, "missing curl stdout".to_string());
    };

    let cap_bytes = max_body_bytes.max(1);
    let max_raw = cap_bytes.saturating_add(12_288);
    let mut raw_buf: Vec<u8> = Vec::with_capacity(max_raw.min(65_536));
    let mut chunk = [0u8; 4096];
    let read_fut = async {
        while raw_buf.len() < max_raw {
            match stdout.read(&mut chunk).await {
                Ok(0) => break,
                Ok(n) => {
                    raw_buf.extend_from_slice(&chunk[..n]);
                    if let Some((code, body_off)) = parse_proxied_curl_include_offset(&raw_buf) {
                        let body_len = raw_buf.len().saturating_sub(body_off);
                        // Stop once we hit the hard app-layer read ceiling or receive a non-2xx error body.
                        if body_len >= cap_bytes || (!(200..300).contains(&code) && body_len >= 512)
                        {
                            break;
                        }
                    }
                }
                Err(_) => break,
            }
        }
    };

    let mut aborted_reason: Option<&'static str> = None;
    let rem = deadline.saturating_duration_since(Instant::now());
    let wait_budget = Duration::from_secs(timeout_secs + 1).min(rem.max(Duration::from_millis(50)));
    tokio::select! {
        r = tokio::time::timeout(wait_budget, read_fut) => {
            if r.is_err() {
                aborted_reason = Some("probe timeout");
            }
        }
        reason = wait_cancelled_or_deadline(ctrl, deadline) => {
            aborted_reason = Some(reason);
        }
    }
    let _ = child.kill().await;
    let _ = child.wait().await;
    let elapsed_ms = started.elapsed().as_millis().max(1) as u32;

    if let Some((code, body_off)) = parse_proxied_curl_include_offset(&raw_buf)
        && aborted_reason != Some("cancelled_by_user")
    {
        let raw_body = raw_buf.get(body_off..).unwrap_or(&[]);
        let body_len = raw_body.len().min(cap_bytes);
        let body = String::from_utf8_lossy(&raw_body[..body_len]).into_owned();
        return (true, code, body_len, elapsed_ms, body);
    }
    if let Some(reason) = aborted_reason {
        (false, 0, 0, elapsed_ms, reason.to_string())
    } else {
        (
            false,
            0,
            0,
            elapsed_ms,
            "incomplete HTTP response".to_string(),
        )
    }
}

pub(crate) const MISSING_CURL_ERROR_MSG: &str = "curl не найден (установите пакет curl)";

pub(super) async fn check_curl_available_with_bin(bin: &str) -> bool {
    let mut cmd = Command::new(bin);
    cmd.arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    matches!(
        tokio::time::timeout(Duration::from_secs(2), cmd.status()).await,
        Ok(Ok(status)) if status.success()
    )
}

pub(super) async fn check_curl_available() -> bool {
    check_curl_available_with_bin("curl").await
}

pub(super) async fn check_tcp_wan_probe(addrs: &[SocketAddr], timeout: Duration) -> bool {
    for &addr in addrs {
        if let Ok(Ok(_stream)) =
            tokio::time::timeout(timeout, crate::net_stack::connect_tcp_bypass(addr)).await
        {
            return true;
        }
    }
    false
}

pub(super) async fn check_direct_wan_reachable() -> bool {
    // Pure-Rust bypass-marked TCP check runs first (<100ms even when TUN/TProxy tunnel is down).
    let wan_tcp_targets: [SocketAddr; 2] = [
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), 443),
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)), 443),
    ];
    if check_tcp_wan_probe(&wan_tcp_targets, Duration::from_secs(2)).await {
        return true;
    }
    const WAN_CHECK_URLS: [&str; 2] = [
        "https://speed.cloudflare.com/__down?bytes=16",
        "https://www.gstatic.com/generate_204",
    ];
    if check_curl_available().await {
        for url in WAN_CHECK_URLS {
            let mut cmd = Command::new("curl");
            cmd.args([
                "-sS",
                "--proto",
                "=http,https",
                "--max-redirs",
                "0",
                "-o",
                "/dev/null",
                "-w",
                "%{http_code}",
                "--connect-timeout",
                "3",
                "--max-time",
                "5",
                url,
            ])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
            if let Ok(Ok(out)) = tokio::time::timeout(Duration::from_secs(6), cmd.output()).await
                && out.status.success()
            {
                let code: u16 = String::from_utf8_lossy(&out.stdout)
                    .trim()
                    .parse()
                    .unwrap_or(0);
                if (200..400).contains(&code) {
                    return true;
                }
            }
        }
    } else {
        // Stock OpenWrt ships `uclient-fetch` instead of `curl` by default.
        for url in WAN_CHECK_URLS {
            let mut cmd = Command::new("uclient-fetch");
            cmd.args(["-q", "-T", "4", "-O", "/dev/null", url])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true);
            if let Ok(Ok(status)) = tokio::time::timeout(Duration::from_secs(5), cmd.status()).await
                && status.success()
            {
                return true;
            }
        }
    }
    false
}

pub(super) fn build_probe_node_json(
    cand: &CandidateEndpoint,
    tag: &str,
    bundle: &WarpAccountBundle,
    awg_profile: Option<&ResolvedWarpAutoAwgProfile>,
) -> (bool, Value) {
    if cand.protocol == "masque" || cand.protocol == "masque-h2" {
        let vhttp = if cand.protocol == "masque-h2" {
            "h2"
        } else {
            "h3"
        };
        let ip4 = if bundle.masque_ipv4.contains('/') {
            bundle.masque_ipv4.clone()
        } else if !bundle.masque_ipv4.is_empty() {
            format!("{}/32", bundle.masque_ipv4)
        } else {
            "172.16.0.2/32".to_string()
        };
        let mut obj = Map::new();
        obj.insert("type".into(), json!("masque"));
        obj.insert("tag".into(), json!(tag));
        obj.insert("server".into(), json!(cand.host));
        obj.insert("server_port".into(), json!(cand.port));
        obj.insert("profile".into(), json!("cloudflare"));
        obj.insert("vhttp".into(), json!(vhttp));
        obj.insert(
            "private_key".into(),
            json!(strip_pem_armour(&bundle.masque_private_key)),
        );
        obj.insert(
            "public_key".into(),
            json!(strip_pem_armour(&bundle.masque_peer_public_key)),
        );
        obj.insert("ip".into(), json!(ip4));
        if !bundle.masque_ipv6.is_empty() {
            let ip6 = if bundle.masque_ipv6.contains('/') {
                bundle.masque_ipv6.clone()
            } else {
                format!("{}/128", bundle.masque_ipv6)
            };
            obj.insert("ipv6".into(), json!(ip6));
        }
        obj.insert("mtu".into(), json!(WARP_AUTO_FIXED_MTU));
        obj.insert(
            "tls".into(),
            json!({ "enabled": true, "server_name": cand.sni }),
        );
        (false, Value::Object(obj))
    } else {
        let ip4 = if bundle.wg_ipv4.contains('/') {
            bundle.wg_ipv4.clone()
        } else if !bundle.wg_ipv4.is_empty() {
            format!("{}/32", bundle.wg_ipv4)
        } else {
            "172.16.0.2/32".to_string()
        };
        let mut addrs = vec![ip4];
        if !bundle.wg_ipv6.is_empty() {
            let ip6 = if bundle.wg_ipv6.contains('/') {
                bundle.wg_ipv6.clone()
            } else {
                format!("{}/128", bundle.wg_ipv6)
            };
            addrs.push(ip6);
        }
        let mut peer = Map::new();
        peer.insert("address".into(), json!(cand.host));
        peer.insert("port".into(), json!(cand.port));
        peer.insert("public_key".into(), json!(bundle.wg_peer_public_key));
        peer.insert("allowed_ips".into(), json!(["0.0.0.0/0", "::/0"]));
        if bundle.wg_reserved.len() == 3 {
            peer.insert("reserved".into(), json!(bundle.wg_reserved));
        }
        let mut obj = Map::new();
        obj.insert("type".into(), json!("wireguard"));
        obj.insert("tag".into(), json!(tag));
        obj.insert("address".into(), json!(addrs));
        obj.insert("private_key".into(), json!(bundle.wg_private_key));
        obj.insert("mtu".into(), json!(WARP_AUTO_FIXED_MTU));
        obj.insert("peers".into(), json!([Value::Object(peer)]));
        if let Some(profile) = awg_profile {
            profile.apply_to_outbound_json(&mut obj);
        }
        (true, Value::Object(obj))
    }
}

pub(super) struct BatchProbeStats {
    pub(super) verified: Vec<VerifiedCandidate>,
    pub(super) meta_failed_endpoints: HashSet<String>,
    pub(super) filtered_geo: usize,
    pub(super) filtered_data: usize,
    pub(super) filtered_apps: usize,
    pub(super) observed_geo_samples: Vec<String>,
    pub(super) app_reject_reasons: HashMap<String, usize>,
    pub(super) probes_sent: usize,
    pub(super) bytes_downloaded: usize,
    pub(super) probed_count: usize,
    pub(super) meta_ok_count: usize,
    pub(super) aborted_reason: Option<String>,
    pub(super) startup_error: Option<String>,
}

pub(super) fn batch_verify_concurrency() -> usize {
    if is_low_ram_host() { 2 } else { 4 }
}

pub(super) fn reuse_service_eval_flag(
    svc_outcome: Option<&super::service_discovery::ServiceBatchEvalOutcome>,
    service_id: &str,
) -> Option<bool> {
    svc_outcome
        .and_then(|o| o.evaluations.get(service_id))
        .map(|e| super::service_discovery::is_service_eval_passing(e, 0))
}

pub(super) fn should_run_legacy_app_check(
    flag_enabled: bool,
    svc_outcome: Option<&super::service_discovery::ServiceBatchEvalOutcome>,
    service_id: &str,
) -> bool {
    flag_enabled && reuse_service_eval_flag(svc_outcome, service_id).is_none()
}

pub(super) fn summarize_candidate_app_rejection(
    src: &OutboundSource,
    cand: &VerifiedCandidate,
) -> Vec<String> {
    let mut reasons = Vec::new();
    let req_services = super::service_discovery::normalize_service_ids(&src.warp_auto_services);
    for sid in &req_services {
        if let Some(ev) = cand.service_evaluations.get(sid)
            && !super::service_discovery::is_service_eval_passing(ev, 0)
            && ev.status != super::service_discovery::STATUS_NOT_TESTED
        {
            let short_reason = ev
                .failure_reason
                .split(';')
                .next()
                .map(str::trim)
                .unwrap_or("");
            let tag = if short_reason.is_empty() {
                format!("{sid}:{}", ev.status)
            } else {
                format!("{sid} ({short_reason})")
            };
            if !reasons.contains(&tag) {
                reasons.push(tag);
            }
        }
    }
    if src.warp_auto_check_youtube
        && cand.youtube_ok != Some(true)
        && !cand.service_evaluations.contains_key("youtube")
    {
        reasons.push("youtube:failed".to_string());
    }
    if src.warp_auto_check_discord
        && cand.discord_ok != Some(true)
        && !cand.service_evaluations.contains_key("discord")
    {
        reasons.push("discord:failed".to_string());
    }
    if src.warp_auto_check_telegram
        && cand.telegram_ok != Some(true)
        && !cand.service_evaluations.contains_key("telegram")
    {
        reasons.push("telegram:failed".to_string());
    }
    if !src.warp_auto_check_custom_url.trim().is_empty() && cand.custom_url_ok != Some(true) {
        reasons.push("custom_url:failed".to_string());
    }
    reasons
}

pub(super) fn is_low_ram_host() -> bool {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|raw| {
                raw.lines()
                    .find_map(|l| l.strip_prefix("MemTotal:"))
                    .and_then(|rest| rest.split_whitespace().next())
                    .and_then(|s| s.parse::<u64>().ok())
            })
            .is_some_and(|kb| kb < 393_216)
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ProbeCoreRouteSettings {
    pub(crate) default_mark: u32,
    pub(crate) auto_detect_interface: bool,
    pub(crate) default_interface: Option<String>,
}

impl Default for ProbeCoreRouteSettings {
    fn default() -> Self {
        Self {
            default_mark: crate::net_stack::BYPASS_FWMARK_U32,
            auto_detect_interface: true,
            default_interface: None,
        }
    }
}

impl ProbeCoreRouteSettings {
    pub(crate) fn from_settings(settings: &crate::store::GlobalSettings) -> Self {
        let default_mark = if settings.proxy_mode == "tun" {
            8226
        } else {
            crate::net_stack::BYPASS_FWMARK_U32
        };
        let out_iface = settings.output_network_interface.trim();
        let bind_default_iface = !settings.mwan3_compat
            && settings.enable_output_network_interface
            && !out_iface.is_empty();
        Self {
            default_mark,
            auto_detect_interface: !bind_default_iface && !settings.mwan3_compat,
            default_interface: bind_default_iface.then(|| out_iface.to_string()),
        }
    }
}

/// Returns whether `core_version` reliably handles UDP DNS detoured through a `masque` outbound.
/// Older `tachyon-core` (< 0.7.4, e.g. 0.7.3) times out on MASQUE-detoured UDP DNS, so MASQUE probes
/// fall back directly to the resilient `dns-local` resolver group.
pub(crate) fn core_supports_masque_tunnel_dns(core_version: &str) -> bool {
    let trimmed = core_version.trim();
    if trimmed.is_empty() {
        return true;
    }
    let stripped = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let numeric = stripped
        .split(['-', '+', ' ', '\t'])
        .next()
        .unwrap_or("")
        .trim();
    if numeric.is_empty() {
        return true;
    }
    let mut parts = numeric.split('.');
    let (Some(maj_s), Some(min_s)) = (parts.next(), parts.next()) else {
        return true;
    };
    let (Ok(maj), Ok(min)) = (maj_s.parse::<u32>(), min_s.parse::<u32>()) else {
        return true;
    };
    let pat = match parts.next() {
        Some(p) => match p.parse::<u32>() {
            Ok(v) => v,
            Err(_) => return true,
        },
        None => 0,
    };
    (maj, min, pat) >= (0, 7, 4)
}

fn ssrf_reject_rules() -> [Value; 2] {
    [
        json!({ "ip_is_private": true, "action": "reject" }),
        json!({
            "ip_cidr": [
                "0.0.0.0/8",
                "127.0.0.0/8",
                "10.0.0.0/8",
                "172.16.0.0/12",
                "192.168.0.0/16",
                "100.64.0.0/10",
                "169.254.0.0/16",
                "192.0.0.0/24",
                "192.0.2.0/24",
                "198.18.0.0/15",
                "198.51.100.0/24",
                "203.0.113.0/24",
                "224.0.0.0/4",
                "240.0.0.0/4",
                "::/128",
                "::1/128",
                "100::/64",
                "2001:db8::/32",
                "fc00::/7",
                "fe80::/10",
                "ff00::/8",
                "64:ff9b::/96",
                "64:ff9b:1::/48",
                "::ffff:0.0.0.0/104",
                "::ffff:127.0.0.0/104",
                "::ffff:10.0.0.0/104",
                "::ffff:100.64.0.0/106",
                "::ffff:169.254.0.0/112",
                "::ffff:172.16.0.0/108",
                "::ffff:192.168.0.0/112",
                "::ffff:198.18.0.0/111"
            ],
            "action": "reject"
        }),
    ]
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn build_temp_probe_core_config(
    inbounds: Vec<Value>,
    endpoints: Vec<Value>,
    outbounds: Vec<Value>,
    inbound_rules: Vec<Value>,
    clash_port: u16,
) -> Value {
    build_temp_probe_core_config_with_route(
        inbounds,
        endpoints,
        outbounds,
        inbound_rules,
        clash_port,
        &ProbeCoreRouteSettings::default(),
    )
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn build_temp_probe_core_config_with_route(
    inbounds: Vec<Value>,
    endpoints: Vec<Value>,
    outbounds: Vec<Value>,
    inbound_rules: Vec<Value>,
    clash_port: u16,
    route_settings: &ProbeCoreRouteSettings,
) -> Value {
    build_temp_probe_core_config_with_options(
        inbounds,
        endpoints,
        outbounds,
        inbound_rules,
        &[],
        clash_port,
        route_settings,
    )
}

/// Builds the temporary `tachyon-core` config with a resilient `dns-local` fallback group, optional
/// per-inbound tunnel-internal DNS resolution, and pre/post-resolve SSRF IP guards.
pub(crate) fn build_temp_probe_core_config_with_options(
    inbounds: Vec<Value>,
    mut endpoints: Vec<Value>,
    mut outbounds: Vec<Value>,
    inbound_rules: Vec<Value>,
    tunnel_dns_pairs: &[(String, String)],
    clash_port: u16,
    route_settings: &ProbeCoreRouteSettings,
) -> Value {
    let mut rules = vec![json!({ "action": "sniff" })];
    rules.extend(ssrf_reject_rules());
    if !tunnel_dns_pairs.is_empty() {
        for (in_tag, out_tag) in tunnel_dns_pairs {
            rules.push(json!({
                "inbound": [in_tag],
                "action": "resolve",
                "server": format!("dns-{out_tag}")
            }));
        }
        // Re-check resolved IP addresses after tunnel DNS to preserve SSRF anti-rebinding protection.
        rules.extend(ssrf_reject_rules());
    }
    rules.extend(inbound_rules);

    let mut dns_servers = vec![
        json!({
            "tag": "dns-local-doh-cf",
            "type": "https",
            "server": "1.1.1.1",
            "server_port": 443,
            "path": "/dns-query",
            "tls": { "enabled": true, "server_name": "cloudflare-dns.com" },
            "detour": "direct"
        }),
        json!({
            "tag": "dns-local-doh-gg",
            "type": "https",
            "server": "8.8.8.8",
            "server_port": 443,
            "path": "/dns-query",
            "tls": { "enabled": true, "server_name": "dns.google" },
            "detour": "direct"
        }),
        json!({
            "tag": "dns-local-doh-q9",
            "type": "https",
            "server": "9.9.9.9",
            "server_port": 443,
            "path": "/dns-query",
            "tls": { "enabled": true, "server_name": "dns.quad9.net" },
            "detour": "direct"
        }),
        json!({
            "tag": "dns-local-doh",
            "type": "group",
            "mode": "parallel",
            "error_ttl": "30s",
            "timeout": "3s",
            "servers": ["dns-local-doh-cf", "dns-local-doh-gg", "dns-local-doh-q9"]
        }),
        json!({
            "tag": "dns-local-udp",
            "type": "udp",
            "server": "1.1.1.1",
            "server_port": 53,
            "detour": "direct"
        }),
        json!({
            "tag": "dns-local-udp2",
            "type": "udp",
            "server": "8.8.8.8",
            "server_port": 53,
            "detour": "direct"
        }),
        json!({
            "tag": "dns-local",
            "type": "group",
            "mode": "stable",
            "error_ttl": "30s",
            "timeout": "3s",
            "servers": ["dns-local-doh", "dns-local-udp", "dns-local-udp2"]
        }),
    ];
    for (_, out_tag) in tunnel_dns_pairs {
        // Must use UDP (not TCP) inside the tunnel detour so subsequent CONNECT dials succeed.
        // Group CF + Google UDP DNS in parallel so an intermittent upstream doesn't stall probes.
        let cf_tag = format!("dns-{out_tag}-cf");
        let gg_tag = format!("dns-{out_tag}-gg");
        dns_servers.push(json!({
            "tag": cf_tag,
            "type": "udp",
            "server": "1.1.1.1",
            "server_port": 53,
            "detour": out_tag
        }));
        dns_servers.push(json!({
            "tag": gg_tag,
            "type": "udp",
            "server": "8.8.8.8",
            "server_port": 53,
            "detour": out_tag
        }));
        dns_servers.push(json!({
            "tag": format!("dns-{out_tag}"),
            "type": "group",
            "mode": "parallel",
            "timeout": "3s",
            "servers": [cf_tag, gg_tag]
        }));
        let resolver_tag = format!("dns-{out_tag}");
        for item in endpoints.iter_mut().chain(outbounds.iter_mut()) {
            if item.get("tag").and_then(Value::as_str) == Some(out_tag.as_str())
                && let Some(map) = item.as_object_mut()
            {
                map.entry("domain_resolver".to_string())
                    .or_insert_with(|| Value::String(resolver_tag.clone()));
            }
        }
    }

    let mut route_obj = json!({
        "rules": rules,
        "final": "direct",
        "auto_detect_interface": route_settings.auto_detect_interface,
        "default_mark": route_settings.default_mark,
        "default_domain_resolver": "dns-local"
    });
    if let Some(ref iface) = route_settings.default_interface {
        route_obj["default_interface"] = json!(iface);
    }
    json!({
        "log": { "level": "warn", "timestamp": false },
        "dns": {
            "servers": dns_servers,
            "final": "dns-local",
            "strategy": "ipv4_only"
        },
        "endpoints": endpoints,
        "inbounds": inbounds,
        "outbounds": outbounds,
        "route": route_obj,
        "experimental": {
            "clash_api": { "external_controller": format!("127.0.0.1:{clash_port}") },
            "cache_file": { "enabled": false }
        }
    })
}

pub(super) struct BatchProbeParams<'a> {
    pub(super) core_bin: &'a str,
    pub(super) src: &'a OutboundSource,
    pub(super) batch: &'a [CandidateEndpoint],
    pub(super) bundle: &'a WarpAccountBundle,
    pub(super) early_stop_at: usize,
    pub(super) base_checked: usize,
    pub(super) total_candidates: usize,
    pub(super) base_found: usize,
    pub(super) ctrl: Option<&'a Arc<ScanControl>>,
    pub(super) deadline: Instant,
    pub(super) data_dir: &'a Path,
    pub(super) core_version: &'a str,
    pub(super) route_settings: &'a ProbeCoreRouteSettings,
    pub(super) net_ctx: &'a super::service_discovery::ScanNetworkContext,
    pub(super) scan_budget: &'a Arc<super::service_discovery::ScanBudgetTracker>,
    pub(super) matrix: &'a Arc<std::sync::Mutex<super::service_discovery::CompatibilityMatrix>>,
}

async fn poll_temp_core_health(clash_port: u16) -> bool {
    let fut = async {
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", clash_port))
            .await
            .ok()?;
        let req = format!(
            "GET /tachyon/health HTTP/1.1\r\nHost: 127.0.0.1:{clash_port}\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(req.as_bytes()).await.ok()?;
        let mut buf = [0u8; 512];
        let n = stream.read(&mut buf).await.ok()?;
        let head = String::from_utf8_lossy(&buf[..n]);
        let status_line = head.lines().next().unwrap_or("");
        let code = status_line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(0);
        Some((200..300).contains(&code))
    };
    matches!(
        tokio::time::timeout(Duration::from_secs(1), fut).await,
        Ok(Some(true))
    )
}

fn format_redacted_stderr_snippet(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw);
    let redacted = crate::crypto_gen::redact_string(&text);
    let single: String = redacted
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let trimmed = single.split_whitespace().collect::<Vec<_>>().join(" ");
    trimmed.chars().take(200).collect()
}

pub(super) async fn verify_candidates_batch_isolated(
    params: BatchProbeParams<'_>,
) -> BatchProbeStats {
    let BatchProbeParams {
        core_bin,
        src,
        batch,
        bundle,
        early_stop_at,
        base_checked,
        total_candidates,
        base_found,
        ctrl,
        deadline,
        data_dir,
        core_version,
        route_settings,
        net_ctx,
        scan_budget,
        matrix,
    } = params;
    let mut stats = BatchProbeStats {
        verified: Vec::new(),
        meta_failed_endpoints: HashSet::new(),
        filtered_geo: 0,
        filtered_data: 0,
        filtered_apps: 0,
        observed_geo_samples: Vec::new(),
        app_reject_reasons: HashMap::new(),
        probes_sent: 0,
        bytes_downloaded: 0,
        probed_count: 0,
        meta_ok_count: 0,
        aborted_reason: None,
        startup_error: None,
    };
    if batch.is_empty() || core_bin.trim().is_empty() {
        return stats;
    }
    if let Some(c) = ctrl
        && c.is_cancelled()
    {
        stats.aborted_reason = Some("cancelled_by_user".to_string());
        return stats;
    }
    if Instant::now() >= deadline {
        stats.aborted_reason = Some("scan_timeout".to_string());
        return stats;
    }

    let clash_port = match pick_ephemeral_port() {
        Ok(p) => p,
        Err(_) => return stats,
    };
    let awg20_prof = ResolvedWarpAutoAwgProfile::resolve_for_protocol(src, "awg20");
    let awg31_prof = ResolvedWarpAutoAwgProfile::resolve_for_protocol(src, "awg31");
    let i1_val = awg31_prof
        .as_ref()
        .map_or_else(|| DEFAULT_AWG_I1.to_string(), |p| p.i1.clone());

    let masque_tunnel_dns_ok = core_supports_masque_tunnel_dns(core_version);
    let mut inbounds = Vec::new();
    let mut endpoints = Vec::new();
    let mut outbounds = Vec::new();
    let mut rules = Vec::new();
    let mut tunnel_dns_pairs = Vec::new();
    let mut items = Vec::new();

    for (idx, cand) in batch.iter().enumerate() {
        let Ok(mixed_port) = pick_ephemeral_port() else {
            continue;
        };
        let tag = format!("wprobe-{idx}");
        let in_tag = format!("in-wprobe-{idx}");
        inbounds.push(json!({
            "type": "mixed",
            "tag": in_tag,
            "listen": "127.0.0.1",
            "listen_port": mixed_port,
        }));
        let is_masque = cand.protocol == "masque" || cand.protocol == "masque-h2";
        if !is_masque || masque_tunnel_dns_ok {
            tunnel_dns_pairs.push((in_tag.clone(), tag.clone()));
        }
        rules.push(json!({ "inbound": [in_tag], "outbound": tag }));
        let awg_prof = match cand.protocol.as_str() {
            "awg31" => awg31_prof.as_ref(),
            "awg20" => awg20_prof.as_ref(),
            _ => None,
        };
        let (is_ep, node_val) = build_probe_node_json(cand, &tag, bundle, awg_prof);
        if is_ep {
            endpoints.push(node_val);
        } else {
            outbounds.push(node_val);
        }
        items.push((cand.clone(), mixed_port));
    }
    outbounds.push(json!({ "type": "direct", "tag": "direct" }));

    let cfg = build_temp_probe_core_config_with_options(
        inbounds,
        endpoints,
        outbounds,
        rules,
        &tunnel_dns_pairs,
        clash_port,
        route_settings,
    );

    let Ok(td) = create_private_temp_dir("tachyon_warp_probe") else {
        return stats;
    };
    let _guard = TempDirGuard { path: td.clone() };
    let cfg_path = td.join("probe.json");
    if write_bytes_with_mode_if_changed(&cfg_path, cfg.to_string().as_bytes(), 0o600).is_err() {
        return stats;
    }

    let mut cmd = Command::new(core_bin);
    cmd.args(["run", "-c", &cfg_path.to_string_lossy()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    #[cfg(target_os = "linux")]
    unsafe {
        unsafe extern "C" {
            fn prctl(
                option: core::ffi::c_int,
                arg2: core::ffi::c_ulong,
                arg3: core::ffi::c_ulong,
                arg4: core::ffi::c_ulong,
                arg5: core::ffi::c_ulong,
            ) -> core::ffi::c_int;
        }
        const PR_SET_PDEATHSIG: core::ffi::c_int = 1;
        const SIGKILL: core::ffi::c_ulong = 9;
        cmd.pre_exec(|| {
            let _ = prctl(PR_SET_PDEATHSIG, SIGKILL, 0, 0, 0);
            Ok(())
        });
    }
    let Ok(mut child) = cmd.spawn() else {
        stats.startup_error = Some("failed to spawn tachyon-core".to_string());
        return stats;
    };

    const MAX_CORE_STDERR_BYTES: usize = 8192;
    let stderr_buf = Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
    let stderr_task = child.stderr.take().map(|mut err_pipe| {
        let buf_ref = Arc::clone(&stderr_buf);
        tokio::spawn(async move {
            let mut tmp = [0u8; 1024];
            loop {
                match err_pipe.read(&mut tmp).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if let Ok(mut g) = buf_ref.lock()
                            && g.len() < MAX_CORE_STDERR_BYTES
                        {
                            let take = n.min(MAX_CORE_STDERR_BYTES - g.len());
                            g.extend_from_slice(&tmp[..take]);
                        }
                    }
                }
            }
        })
    });
    let mut child_guard = ProbeChildGuard(Some(child));

    let mut ready = false;
    let mut exited_early: Option<std::process::ExitStatus> = None;
    for _ in 0..40 {
        if let Some(c) = ctrl
            && c.is_cancelled()
        {
            stats.aborted_reason = Some("cancelled_by_user".to_string());
            child_guard.kill_and_wait().await;
            return stats;
        }
        if Instant::now() >= deadline {
            stats.aborted_reason = Some("scan_timeout".to_string());
            child_guard.kill_and_wait().await;
            return stats;
        }
        if let Some(ref mut ch) = child_guard.0
            && let Ok(Some(status)) = ch.try_wait()
        {
            exited_early = Some(status);
            let _ = child_guard.take();
            break;
        }
        if poll_temp_core_health(clash_port).await {
            ready = true;
            break;
        }
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(120)) => {}
            reason = wait_cancelled_or_deadline(ctrl, deadline) => {
                stats.aborted_reason = Some(reason.to_string());
                child_guard.kill_and_wait().await;
                return stats;
            }
        }
    }
    if !ready {
        if exited_early.is_none() {
            child_guard.kill_and_wait().await;
        }
        if let Some(task) = stderr_task {
            let _ = tokio::time::timeout(Duration::from_millis(150), task).await;
        }
        let detail = stderr_buf
            .lock()
            .ok()
            .map(|g| format_redacted_stderr_snippet(&g))
            .unwrap_or_default();
        let msg = if let Some(status) = exited_early {
            if detail.is_empty() {
                format!("tachyon-core exited early ({status})")
            } else {
                format!("tachyon-core exited early ({status}): {detail}")
            }
        } else if detail.is_empty() {
            "tachyon-core readiness timeout".to_string()
        } else {
            format!("tachyon-core readiness timeout: {detail}")
        };
        stats.startup_error = Some(msg);
        return stats;
    }

    let min_bytes = usize::try_from(effective_min_data_kb(src)).unwrap_or(64) * 1024;
    let dl_url = format!("https://speed.cloudflare.com/__down?bytes={min_bytes}");
    let custom_url_valid = validate_custom_probe_url(&src.warp_auto_check_custom_url)
        .ok()
        .unwrap_or_default();

    // Stage 1: Tunnel /meta concurrently across all batch items (<= 6 endpoints)
    let mut stage1_passed = Vec::new();
    if early_stop_at > 0 && !items.is_empty() {
        let mut stage1_handles = Vec::with_capacity(items.len());
        for (cand, port) in items {
            let ctrl_c = ctrl.cloned();
            stage1_handles.push(tokio::spawn(async move {
                let res = curl_via_proxy(
                    port,
                    "https://speed.cloudflare.com/meta",
                    Some("https://speed.cloudflare.com"),
                    Some(8192),
                    6,
                    ctrl_c.as_ref(),
                    deadline,
                )
                .await;
                (cand, port, res)
            }));
        }
        let mut handle_iter = stage1_handles.into_iter();
        while let Some(h) = handle_iter.next() {
            let Ok((cand, port, (meta_ok, meta_code, meta_sz, meta_ms, meta_body))) = h.await
            else {
                continue;
            };
            stats.probed_count += 1;
            stats.probes_sent += 1;
            stats.bytes_downloaded += meta_sz;
            if let Some(c) = ctrl {
                c.set_counts(
                    base_checked + stats.probed_count,
                    total_candidates,
                    base_found + stats.verified.len(),
                );
            }
            if let Some(c) = ctrl
                && c.is_cancelled()
            {
                stats.aborted_reason = Some("cancelled_by_user".to_string());
                for rem in handle_iter {
                    rem.abort();
                }
                break;
            }
            if Instant::now() >= deadline {
                stats.aborted_reason = Some("scan_timeout".to_string());
                for rem in handle_iter {
                    rem.abort();
                }
                break;
            }
            if !meta_ok || meta_code != 200 {
                stats.meta_failed_endpoints.insert(cand.endpoint);
                continue;
            }
            let Ok(mj) = serde_json::from_str::<Value>(&meta_body) else {
                stats.meta_failed_endpoints.insert(cand.endpoint);
                continue;
            };
            stats.meta_ok_count += 1;
            stage1_passed.push((cand, port, meta_ms, meta_sz, mj));
        }
    }

    // Stage 2: Cheap synchronous Geo Filter Gate before concurrent Stage 3 + Stage 4 verification.
    struct Stage2Candidate {
        cand: CandidateEndpoint,
        port: u16,
        meta_ms: u32,
        meta_sz: usize,
        colo: String,
        colo_cc: String,
        exit_cc: String,
        egress_ip_hash: String,
    }

    let mut stage2_passed = Vec::new();
    for (cand, port, meta_ms, meta_sz, mj) in stage1_passed {
        if stats.aborted_reason.is_some() {
            break;
        }
        if let Some(c) = ctrl
            && c.is_cancelled()
        {
            stats.aborted_reason = Some("cancelled_by_user".to_string());
            break;
        }
        if Instant::now() >= deadline {
            stats.aborted_reason = Some("scan_timeout".to_string());
            break;
        }
        let colo = mj
            .pointer("/colo/iata")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        let colo_cc = mj
            .pointer("/colo/cca2")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        let exit_cc = mj
            .get("country")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        let client_ip = mj
            .get("clientIp")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let egress_ip_hash = if client_ip.is_empty() {
            String::new()
        } else {
            crate::crypto_gen::sha256_bytes_hex(client_ip.as_bytes())[..12].to_string()
        };

        if !matches_geo_filters(src, &colo, &colo_cc, &exit_cc) {
            stats.filtered_geo += 1;
            let sample = if !colo.is_empty() && !exit_cc.is_empty() {
                format!("{colo}/{exit_cc}")
            } else if !exit_cc.is_empty() {
                exit_cc.clone()
            } else if !colo.is_empty() {
                colo.clone()
            } else {
                colo_cc.clone()
            };
            if !sample.is_empty()
                && !stats.observed_geo_samples.contains(&sample)
                && stats.observed_geo_samples.len() < 4
            {
                stats.observed_geo_samples.push(sample);
            }
            continue;
        }

        stage2_passed.push(Stage2Candidate {
            cand,
            port,
            meta_ms,
            meta_sz,
            colo,
            colo_cc,
            exit_cc,
            egress_ip_hash,
        });
    }

    // Stage 3 + Stage 4: Run data transfer, durability burst, and service checks concurrently
    // across stage2_passed with bounded parallelism (2 on low RAM, 4 on standard RAM).
    enum Stage34Outcome {
        FilteredData {
            probes_sent: usize,
            bytes_downloaded: usize,
        },
        FilteredApps {
            probes_sent: usize,
            bytes_downloaded: usize,
            reject_reasons: Vec<String>,
        },
        Verified {
            probes_sent: usize,
            bytes_downloaded: usize,
            candidate: Box<VerifiedCandidate>,
        },
    }

    if stats.aborted_reason.is_none()
        && stats.verified.len() < early_stop_at
        && !stage2_passed.is_empty()
    {
        let max_conc = batch_verify_concurrency().max(1);
        let sem = Arc::new(tokio::sync::Semaphore::new(max_conc));
        let mut join_set: tokio::task::JoinSet<Stage34Outcome> = tokio::task::JoinSet::new();
        let mut pending = stage2_passed.into_iter();

        let src_arc = Arc::new(src.clone());
        let net_ctx_arc = Arc::new(net_ctx.clone());
        let data_dir_arc = Arc::new(data_dir.to_path_buf());
        let core_ver_arc = Arc::new(core_version.to_string());
        let dl_url_arc = Arc::new(dl_url);
        let i1_arc = Arc::new(i1_val);
        let custom_url_arc = Arc::new(custom_url_valid);
        let req_services_arc = Arc::new(super::service_discovery::normalize_service_ids(
            &src.warp_auto_services,
        ));

        loop {
            while join_set.len() < max_conc
                && stats.verified.len() < early_stop_at
                && stats.aborted_reason.is_none()
            {
                if let Some(c) = ctrl
                    && c.is_cancelled()
                {
                    stats.aborted_reason = Some("cancelled_by_user".to_string());
                    break;
                }
                if Instant::now() >= deadline {
                    stats.aborted_reason = Some("scan_timeout".to_string());
                    break;
                }
                let Some(item) = pending.next() else {
                    break;
                };
                let Ok(permit) = Arc::clone(&sem).try_acquire_owned() else {
                    break;
                };
                let src_c = Arc::clone(&src_arc);
                let net_ctx_c = Arc::clone(&net_ctx_arc);
                let data_dir_c = Arc::clone(&data_dir_arc);
                let core_ver_c = Arc::clone(&core_ver_arc);
                let dl_url_c = Arc::clone(&dl_url_arc);
                let i1_c = Arc::clone(&i1_arc);
                let custom_url_c = Arc::clone(&custom_url_arc);
                let req_services_c = Arc::clone(&req_services_arc);
                let scan_budget_c = Arc::clone(scan_budget);
                let matrix_c = Arc::clone(matrix);
                let ctrl_c = ctrl.cloned();

                join_set.spawn(async move {
                    let _permit = permit;
                    let mut local_probes = 0usize;
                    let mut local_bytes = 0usize;
                    let Stage2Candidate {
                        cand,
                        port,
                        meta_ms,
                        meta_sz,
                        colo,
                        colo_cc,
                        exit_cc,
                        egress_ip_hash,
                    } = item;

                    // Stage 3: Real Data Transfer + 3x generate_204 durability burst
                    local_probes += 1;
                    let (dl_ok, dl_code, dl_size, dl_ms, _) = curl_via_proxy(
                        port,
                        &dl_url_c,
                        Some("https://speed.cloudflare.com"),
                        Some((min_bytes + 4096) as u64),
                        7,
                        ctrl_c.as_ref(),
                        deadline,
                    )
                    .await;
                    local_bytes += dl_size;
                    if !dl_ok || dl_code != 200 || dl_size < min_bytes {
                        return Stage34Outcome::FilteredData {
                            probes_sent: local_probes,
                            bytes_downloaded: local_bytes,
                        };
                    }

                    let mut burst_lat = Vec::new();
                    for b_idx in 0..3 {
                        if ctrl_c.as_ref().is_some_and(|c| c.is_cancelled())
                            || Instant::now() >= deadline
                        {
                            break;
                        }
                        if b_idx > 0 {
                            tokio::time::sleep(Duration::from_millis(120)).await;
                        }
                        local_probes += 1;
                        let (bok, bcode, bsz, bms, _) = curl_via_proxy(
                            port,
                            "https://www.gstatic.com/generate_204",
                            None,
                            Some(1024),
                            4,
                            ctrl_c.as_ref(),
                            deadline,
                        )
                        .await;
                        local_bytes += bsz;
                        if bok && (200..400).contains(&bcode) {
                            burst_lat.push(bms);
                        }
                    }
                    let burst_ok = burst_lat.len();
                    let torn = burst_ok == 0;
                    let loss_pct = ((3 - burst_ok) as f32 / 3.0) * 100.0;
                    let jitter_ms = if burst_lat.len() >= 2 {
                        let min_v = *burst_lat.iter().min().unwrap_or(&meta_ms);
                        let max_v = *burst_lat.iter().max().unwrap_or(&meta_ms);
                        max_v.saturating_sub(min_v)
                    } else {
                        0
                    };
                    let avg_latency = if !burst_lat.is_empty() {
                        (burst_lat.iter().sum::<u32>() + meta_ms) / (burst_lat.len() as u32 + 1)
                    } else {
                        meta_ms
                    };
                    if torn {
                        return Stage34Outcome::FilteredData {
                            probes_sent: local_probes,
                            bytes_downloaded: local_bytes,
                        };
                    }

                    let svc_outcome = if !req_services_c.is_empty() {
                        let base_used = meta_sz + dl_size + (burst_ok * 512);
                        scan_budget_c.record_app(0, base_used);
                        let out = super::service_discovery::evaluate_candidate_services_native(
                            port,
                            &src_c,
                            &cand,
                            &i1_c,
                            &colo,
                            &colo_cc,
                            &exit_cc,
                            &egress_ip_hash,
                            base_used,
                            jitter_ms,
                            loss_pct,
                            &core_ver_c,
                            &net_ctx_c,
                            &data_dir_c,
                            &scan_budget_c,
                            &matrix_c,
                            ctrl_c.as_ref(),
                            deadline,
                        )
                        .await;
                        local_probes += out.probes_sent;
                        local_bytes += out.bytes_downloaded;
                        Some(out)
                    } else {
                        None
                    };

                    let svc_already_rejected = svc_outcome.as_ref().is_some_and(|o| {
                        let mode = super::service_discovery::normalize_match_mode(
                            &src_c.warp_auto_match_mode,
                        );
                        !super::service_discovery::recompute_service_compatibility(
                            &req_services_c,
                            &mode,
                            &o.evaluations,
                            0,
                        )
                        .matched
                    });

                    // Stage 4: Optional legacy application checks (reuse svc_outcome when already evaluated)
                    let youtube_ok = if let Some(reused) =
                        reuse_service_eval_flag(svc_outcome.as_ref(), "youtube")
                    {
                        Some(reused)
                    } else if should_run_legacy_app_check(
                        src_c.warp_auto_check_youtube,
                        svc_outcome.as_ref(),
                        "youtube",
                    ) && !svc_already_rejected
                    {
                        local_probes += 1;
                        let (ok, code, size, _, body) = curl_via_proxy(
                            port,
                            "https://www.youtube.com/robots.txt",
                            None,
                            Some(32_768),
                            5,
                            ctrl_c.as_ref(),
                            deadline,
                        )
                        .await;
                        local_bytes += size;
                        let ctrl_ok = ok && code == 200 && size > 50 && body.contains("User-agent");
                        if ctrl_ok {
                            local_probes += 1;
                            let (cdn_ok, cdn_code, cdn_sz, _, cdn_body) = curl_via_proxy_capped(
                                port,
                                "https://redirector.googlevideo.com/report_mapping",
                                24_576,
                                6,
                                ctrl_c.as_ref(),
                                deadline,
                            )
                            .await;
                            local_bytes += cdn_sz;
                            Some(cdn_ok && is_valid_googlevideo_report_mapping(cdn_code, &cdn_body))
                        } else {
                            Some(false)
                        }
                    } else {
                        None
                    };

                    let discord_ok = if let Some(reused) =
                        reuse_service_eval_flag(svc_outcome.as_ref(), "discord")
                    {
                        Some(reused)
                    } else if should_run_legacy_app_check(
                        src_c.warp_auto_check_discord,
                        svc_outcome.as_ref(),
                        "discord",
                    ) && !svc_already_rejected
                    {
                        local_probes += 1;
                        let (ok, code, sz, _, body) = curl_via_proxy(
                            port,
                            "https://discord.com/api/v10/gateway",
                            None,
                            Some(16_384),
                            5,
                            ctrl_c.as_ref(),
                            deadline,
                        )
                        .await;
                        local_bytes += sz;
                        Some(ok && code == 200 && body.contains("gateway.discord.gg"))
                    } else {
                        None
                    };

                    let telegram_ok = if let Some(reused) =
                        reuse_service_eval_flag(svc_outcome.as_ref(), "telegram")
                    {
                        Some(reused)
                    } else if should_run_legacy_app_check(
                        src_c.warp_auto_check_telegram,
                        svc_outcome.as_ref(),
                        "telegram",
                    ) && !svc_already_rejected
                    {
                        local_probes += 1;
                        let (ok, code, size, _, _) = curl_via_proxy(
                            port,
                            "https://web.telegram.org/",
                            None,
                            Some(65_536),
                            5,
                            ctrl_c.as_ref(),
                            deadline,
                        )
                        .await;
                        local_bytes += size;
                        Some(ok && (200..400).contains(&code) && size >= 512)
                    } else {
                        None
                    };

                    let custom_url_ok = if !custom_url_c.is_empty() && !svc_already_rejected {
                        local_probes += 1;
                        let (ok, code, sz, _, _) = curl_via_proxy(
                            port,
                            &custom_url_c,
                            None,
                            Some(262_144),
                            6,
                            ctrl_c.as_ref(),
                            deadline,
                        )
                        .await;
                        local_bytes += sz;
                        Some(ok && (200..300).contains(&code))
                    } else {
                        None
                    };

                    let cand_is_masque = is_masque_protocol(&cand.protocol);
                    let cand_is_awg31 = cand.protocol == "awg31";
                    let cand_res = VerifiedCandidate {
                        protocol: cand.protocol,
                        endpoint: cand.endpoint,
                        host: cand.host,
                        port: cand.port,
                        sni: if cand_is_masque {
                            cand.sni
                        } else {
                            String::new()
                        },
                        i1: if cand_is_awg31 {
                            (*i1_c).clone()
                        } else {
                            String::new()
                        },
                        colo,
                        colo_country: colo_cc,
                        exit_country: exit_cc,
                        latency_ms: avg_latency.max(dl_ms / 4),
                        jitter_ms,
                        loss_pct,
                        torn,
                        data_ok: true,
                        data_bytes: dl_size,
                        youtube_ok,
                        discord_ok,
                        telegram_ok,
                        custom_url_ok,
                        service_evaluations: svc_outcome
                            .as_ref()
                            .map(|o| o.evaluations.clone())
                            .unwrap_or_default(),
                        service_match_mode: svc_outcome
                            .as_ref()
                            .map(|o| o.match_mode.clone())
                            .unwrap_or_default(),
                        service_and_matched: svc_outcome.as_ref().is_some_and(|o| o.and_matched),
                        service_any_matched: svc_outcome.as_ref().is_some_and(|o| o.any_matched),
                        verified_unix: unix_now_secs(),
                    };

                    if !candidate_matches_all_checks(&src_c, &cand_res) {
                        let reject_reasons = summarize_candidate_app_rejection(&src_c, &cand_res);
                        Stage34Outcome::FilteredApps {
                            probes_sent: local_probes,
                            bytes_downloaded: local_bytes,
                            reject_reasons,
                        }
                    } else {
                        Stage34Outcome::Verified {
                            probes_sent: local_probes,
                            bytes_downloaded: local_bytes,
                            candidate: Box::new(cand_res),
                        }
                    }
                });
            }

            if stats.verified.len() >= early_stop_at || stats.aborted_reason.is_some() {
                join_set.abort_all();
                break;
            }
            if join_set.is_empty() {
                break;
            }

            let next_res = tokio::select! {
                joined = join_set.join_next() => joined,
                reason = wait_cancelled_or_deadline(ctrl, deadline) => {
                    stats.aborted_reason = Some(reason.to_string());
                    join_set.abort_all();
                    break;
                }
            };
            let Some(joined) = next_res else {
                break;
            };
            let Ok(outcome) = joined else {
                continue;
            };

            if let Some(c) = ctrl
                && c.is_cancelled()
            {
                stats.aborted_reason = Some("cancelled_by_user".to_string());
                join_set.abort_all();
                break;
            }

            match outcome {
                Stage34Outcome::FilteredData {
                    probes_sent,
                    bytes_downloaded,
                } => {
                    stats.probes_sent += probes_sent;
                    stats.bytes_downloaded += bytes_downloaded;
                    if Instant::now() >= deadline {
                        stats.aborted_reason = Some("scan_timeout".to_string());
                        join_set.abort_all();
                        break;
                    }
                    stats.filtered_data += 1;
                }
                Stage34Outcome::FilteredApps {
                    probes_sent,
                    bytes_downloaded,
                    reject_reasons,
                } => {
                    stats.probes_sent += probes_sent;
                    stats.bytes_downloaded += bytes_downloaded;
                    if Instant::now() >= deadline {
                        stats.aborted_reason = Some("scan_timeout".to_string());
                        join_set.abort_all();
                        break;
                    }
                    stats.filtered_apps += 1;
                    for reason in reject_reasons {
                        *stats.app_reject_reasons.entry(reason).or_insert(0) += 1;
                    }
                }
                Stage34Outcome::Verified {
                    probes_sent,
                    bytes_downloaded,
                    candidate,
                } => {
                    stats.probes_sent += probes_sent;
                    stats.bytes_downloaded += bytes_downloaded;
                    stats.verified.push(*candidate);
                    if let Some(c) = ctrl {
                        c.set_counts(
                            base_checked + stats.probed_count,
                            total_candidates,
                            base_found + stats.verified.len(),
                        );
                    }
                    if stats.verified.len() >= early_stop_at {
                        join_set.abort_all();
                        break;
                    }
                    if Instant::now() >= deadline {
                        stats.aborted_reason = Some("scan_timeout".to_string());
                        join_set.abort_all();
                        break;
                    }
                }
            }
        }
        join_set.abort_all();
    }

    child_guard.kill_and_wait().await;
    stats
}

pub(super) async fn check_primary_core_slot_delay(
    core: &CoreManager,
    tag: &str,
) -> Result<u32, String> {
    let encoded_tag = crate::store::url_encode_component(tag);
    let backoff_ms: [u64; 3] = [0, 800, 1500];
    let mut last_err = "delay probe did not run".to_string();
    for (attempt, delay_ms) in backoff_ms.iter().enumerate() {
        if *delay_ms > 0 {
            tokio::time::sleep(Duration::from_millis(*delay_ms)).await;
        }
        let probe_url = if attempt % 2 == 0 {
            "https%3A%2F%2Fwww.cloudflare.com%2Fcdn-cgi%2Ftrace"
        } else {
            "https%3A%2F%2Fwww.gstatic.com%2Fgenerate_204"
        };
        let path = format!("/proxies/{encoded_tag}/delay?url={probe_url}&timeout=4000");
        match core.clash_request("GET", &path, None).await {
            Ok(resp) => {
                if let Some(delay) = resp.get("delay").and_then(Value::as_u64)
                    && delay > 0
                {
                    return Ok(delay.min(u64::from(u32::MAX)) as u32);
                }
                last_err = "zero/missing delay".to_string();
            }
            Err(e) => {
                last_err = crate::crypto_gen::redact_string(&e.to_string());
            }
        }
    }
    Err(last_err)
}

pub(super) fn should_retry_post_apply_404(reason: &str) -> bool {
    reason.contains("HTTP 404")
}

pub(super) fn core_proxies_contains_tag(proxies_opt: Option<&Value>, tag: &str) -> bool {
    proxies_opt
        .and_then(|v| v.get("proxies"))
        .and_then(Value::as_object)
        .is_some_and(|m| m.contains_key(tag))
}

pub(super) fn count_slots_needing_replacement(
    src: &OutboundSource,
    slots: &[WarpSlotState],
    now_unix: i64,
    cooldown_secs: i64,
    force_bypass_cooldown: bool,
    manually_selected_tags: &HashSet<String>,
    failover_bound_tags: &HashSet<String>,
) -> usize {
    let target_count = effective_pool_count(src);
    let expected_proto = WarpAutoProtocol::parse(&src.warp_auto_protocol);
    let mut needed = 0usize;
    for slot_idx in 1..=target_count {
        let Some(slot) = slots.iter().find(|s| s.slot == slot_idx) else {
            needed += 1;
            continue;
        };
        if slot.health == SlotHealthState::Empty || slot.endpoint.trim().is_empty() {
            needed += 1;
            continue;
        }
        let is_pinned = slot.pinned || src.warp_auto_pinned_slots.contains(&slot_idx);
        if is_pinned {
            continue;
        }
        let proto_ok = match expected_proto {
            WarpAutoProtocol::Auto => true,
            other => slot.protocol == other.as_str(),
        };
        let policy_ok = proto_ok && slot_matches_current_policy(src, slot);
        let is_unreachable = slot.health == SlotHealthState::Unreachable || slot.fail_streak >= 2;
        let is_degraded_replaceable = src.warp_auto_replace_degraded
            && slot.health == SlotHealthState::Degraded
            && slot.degraded_streak >= 2;
        let is_protected_working = !is_unreachable
            && (manually_selected_tags.contains(&slot.tag)
                || failover_bound_tags.contains(&slot.tag));
        let cooldown_ok = force_bypass_cooldown
            || slot.last_replaced_unix == 0
            || now_unix.saturating_sub(slot.last_replaced_unix) >= cooldown_secs;
        if !is_protected_working
            && (!policy_ok || ((is_unreachable || is_degraded_replaceable) && cooldown_ok))
        {
            needed += 1;
        }
    }
    needed
}
