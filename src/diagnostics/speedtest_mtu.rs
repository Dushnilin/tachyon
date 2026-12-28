use super::*;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SpeedtestStatusSnapshot {
    pub running: bool,
    pub done: bool,
    pub cancelled: bool,
    pub size_mb: u64,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub elapsed_ms: u64,
    pub mbps: f64,
    pub mode: String,
    pub section: String,
    pub mirror: String,
    pub error: String,
}

pub(super) static SPEEDTEST_STATE: std::sync::OnceLock<std::sync::Mutex<SpeedtestStatusSnapshot>> =
    std::sync::OnceLock::new();
pub(super) static SPEEDTEST_CANCEL: std::sync::OnceLock<
    std::sync::Mutex<Option<Arc<std::sync::atomic::AtomicBool>>>,
> = std::sync::OnceLock::new();

pub(super) fn speedtest_state() -> &'static std::sync::Mutex<SpeedtestStatusSnapshot> {
    SPEEDTEST_STATE.get_or_init(|| std::sync::Mutex::new(SpeedtestStatusSnapshot::default()))
}

pub(super) fn speedtest_cancel_slot()
-> &'static std::sync::Mutex<Option<Arc<std::sync::atomic::AtomicBool>>> {
    SPEEDTEST_CANCEL.get_or_init(|| std::sync::Mutex::new(None))
}

pub fn get_speedtest_status() -> Value {
    let snap = speedtest_state()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    crate::store::to_json_value_via_compact(&snap).unwrap_or_else(|_| json!({}))
}

pub fn cancel_speedtest_job() -> Value {
    if let Ok(guard) = speedtest_cancel_slot().lock()
        && let Some(flag) = guard.as_ref()
    {
        flag.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    if let Ok(mut st) = speedtest_state().lock()
        && st.running
    {
        st.cancelled = true;
    }
    json!({ "ok": true })
}

pub fn speedtest_mirror_url(mirror: &str, bytes: u64) -> String {
    match mirror.trim().to_ascii_lowercase().as_str() {
        "hetzner" => "https://fsn1-speed.hetzner.com/100MB.bin".to_string(),
        "cachefly" => "https://cachefly.cachefly.net/100mb.test".to_string(),
        "cloudflare" => format!("https://speed.cloudflare.com/__down?bytes={bytes}"),
        _ => "https://speedtest.selectel.ru/100MB".to_string(),
    }
}

pub(super) fn format_speedtest_curl_error(code: i32, mirror: &str, stderr_tail: &str) -> String {
    let base = match code {
        6 => format!("Ошибка DNS при подключении к зеркалу {mirror} (curl 6)"),
        7 => format!("Отказ соединения при подключении к зеркалу {mirror} (curl 7)"),
        28 => format!(
            "Таймаут подключения или потока от зеркала {mirror} (curl 28) — попробуйте Selectel, CacheFly или другой канал"
        ),
        35 | 56 | 52 | 18 => {
            format!("Соединение прервано на маршруте к зеркалу {mirror} (curl {code})")
        }
        _ => format!("Зеркало {mirror} вернуло ошибку (curl {code})"),
    };
    let clean_tail = stderr_tail.trim();
    if clean_tail.is_empty() {
        base
    } else {
        format!("{base}: {clean_tail}")
    }
}

pub async fn start_speedtest_job(
    state: &Arc<AppState>,
    size_mb: u64,
    section: &str,
    mirror: &str,
) -> Value {
    let clamped_mb = match size_mb {
        0..=15 => 10,
        16..=35 => 25,
        36..=75 => 50,
        _ => 100,
    };
    let total_bytes = clamped_mb * 1024 * 1024;
    let sec_trimmed = section.trim().to_string();
    let is_direct = sec_trimmed.is_empty() || sec_trimmed.eq_ignore_ascii_case("direct");
    let is_core = sec_trimmed.eq_ignore_ascii_case("core");
    let mirror_name = if mirror.trim().is_empty() {
        if is_direct { "selectel" } else { "cachefly" }
    } else {
        mirror.trim()
    }
    .to_ascii_lowercase();

    let (proxy_port, mode_label) = if is_direct {
        (None, "direct".to_string())
    } else {
        let d = state.data.read().await;
        let sec_port = if !is_core {
            d.sections
                .iter()
                .find(|s| s.id == sec_trimmed || s.label.eq_ignore_ascii_case(&sec_trimmed))
                .filter(|s| s.enabled && s.mixed_proxy_enabled && s.mixed_proxy_port > 0)
                .map(|s| s.mixed_proxy_port)
        } else {
            None
        };
        let fallback_port = read_fakeip_probe_proxy_port(&d.settings.core_config_path);
        (
            Some(sec_port.unwrap_or(fallback_port)),
            if is_core {
                "core".to_string()
            } else {
                "proxy".to_string()
            },
        )
    };

    // Cancel any previous running job
    let _ = cancel_speedtest_job();

    let cancel_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
    if let Ok(mut slot) = speedtest_cancel_slot().lock() {
        *slot = Some(Arc::clone(&cancel_flag));
    }
    if let Ok(mut st) = speedtest_state().lock() {
        *st = SpeedtestStatusSnapshot {
            running: true,
            done: false,
            cancelled: false,
            size_mb: clamped_mb,
            total_bytes,
            downloaded_bytes: 0,
            elapsed_ms: 0,
            mbps: 0.0,
            mode: mode_label.clone(),
            section: sec_trimmed.clone(),
            mirror: mirror_name.clone(),
            error: String::new(),
        };
    }

    let url = speedtest_mirror_url(&mirror_name, total_bytes);
    let is_cloudflare = mirror_name == "cloudflare";
    tokio::spawn(async move {
        use tokio::io::AsyncReadExt as _;

        let started = Instant::now();
        let mut cmd = Command::new(resolve_curl_bin().await);
        cmd.args([
            "-fsSL",
            "--http1.1",
            "--connect-timeout",
            "8",
            "--max-time",
            "120",
            "--speed-time",
            "12",
            "--speed-limit",
            "1024",
        ]);
        if !is_cloudflare && total_bytes < 100 * 1024 * 1024 {
            cmd.args(["--range", &format!("0-{}", total_bytes.saturating_sub(1))]);
        }
        if let Some(p) = proxy_port {
            cmd.args(["-x", &format!("http://127.0.0.1:{p}")]);
        } else {
            cmd.args(["--noproxy", "*"]);
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt as _;
                cmd.as_std_mut().gid(net_stack::DIRECT_PROBE_SKGID);
            }
        }
        cmd.arg(&url);
        cmd.stdout(std::process::Stdio::piped());
        cmd.stderr(std::process::Stdio::piped());
        cmd.kill_on_drop(true);

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                if !cancel_flag.load(std::sync::atomic::Ordering::SeqCst)
                    && let Ok(mut st) = speedtest_state().lock()
                {
                    st.running = false;
                    st.done = true;
                    st.error = format!("Ошибка запуска curl: {e}");
                }
                return;
            }
        };

        let mut stdout = child.stdout.take();
        let mut stderr = child.stderr.take();
        let mut buf = vec![0u8; 32 * 1024];
        let mut downloaded = 0u64;
        let mut err_msg = String::new();

        if let Some(ref mut reader) = stdout {
            loop {
                if cancel_flag.load(std::sync::atomic::Ordering::SeqCst) {
                    let _ = child.kill().await;
                    break;
                }
                match tokio::time::timeout(Duration::from_secs(15), reader.read(&mut buf)).await {
                    Ok(Ok(0)) => break,
                    Ok(Ok(n)) => {
                        downloaded = downloaded.saturating_add(n as u64).min(total_bytes);
                        let elapsed_ms = started.elapsed().as_millis().max(1) as u64;
                        let mbps = (downloaded as f64 * 8.0) / (elapsed_ms as f64 * 1000.0);
                        if !cancel_flag.load(std::sync::atomic::Ordering::SeqCst)
                            && let Ok(mut st) = speedtest_state().lock()
                        {
                            st.downloaded_bytes = downloaded;
                            st.elapsed_ms = elapsed_ms;
                            st.mbps = (mbps * 100.0).round() / 100.0;
                        }
                        if downloaded >= total_bytes {
                            let _ = child.kill().await;
                            break;
                        }
                    }
                    Ok(Err(e)) => {
                        err_msg = format!("Ошибка чтения потока: {e}");
                        break;
                    }
                    Err(_) => {
                        err_msg = format!(
                            "Таймаут чтения потока от зеркала {mirror_name} — попробуйте другое зеркало или другой канал"
                        );
                        let _ = child.kill().await;
                        break;
                    }
                }
            }
        }

        let mut stderr_tail = String::new();
        if let Some(ref mut err_reader) = stderr {
            let mut ebuf = vec![0u8; 512];
            if let Ok(Ok(n)) =
                tokio::time::timeout(Duration::from_millis(120), err_reader.read(&mut ebuf)).await
            {
                stderr_tail = String::from_utf8_lossy(&ebuf[..n])
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("")
                    .trim()
                    .to_string();
            }
        }

        let cancelled = cancel_flag.load(std::sync::atomic::Ordering::SeqCst);
        let status = tokio::time::timeout(Duration::from_secs(2), child.wait())
            .await
            .ok()
            .and_then(|r| r.ok());
        if !cancelled && err_msg.is_empty() && downloaded == 0 {
            err_msg = match status.and_then(|s| s.code()) {
                Some(code) if code != 0 => {
                    format_speedtest_curl_error(code, &mirror_name, &stderr_tail)
                }
                _ => "Не удалось получить данные от зеркала".to_string(),
            };
        }
        let elapsed_ms = started.elapsed().as_millis().max(1) as u64;
        let mbps = (downloaded as f64 * 8.0) / (elapsed_ms as f64 * 1000.0);
        if let Ok(mut st) = speedtest_state().lock() {
            // Only overwrite if this job is still the active speedtest job
            let is_still_ours = speedtest_cancel_slot()
                .lock()
                .ok()
                .and_then(|g| g.as_ref().map(|arc| Arc::ptr_eq(arc, &cancel_flag)))
                .unwrap_or(true);
            if is_still_ours || !cancelled {
                st.running = false;
                st.done = true;
                st.cancelled = cancelled;
                st.downloaded_bytes = downloaded;
                st.elapsed_ms = elapsed_ms;
                st.mbps = (mbps * 100.0).round() / 100.0;
                st.error = if cancelled { String::new() } else { err_msg };
            }
        }
    });

    get_speedtest_status()
}

pub const MTU_SCAN_SIZES: &[u16] = &[1460, 1452, 1440, 1420, 1400, 1380, 1360, 1320, 1280];

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
pub(super) fn icmp_checksum(data: &[u8]) -> u16 {
    let mut sum: u32 = 0;
    let mut i = 0;
    while i + 1 < data.len() {
        sum += u32::from(u16::from_be_bytes([data[i], data[i + 1]]));
        i += 2;
    }
    if i < data.len() {
        sum += u32::from(data[i]) << 8;
    }
    while (sum >> 16) != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
pub(super) fn build_icmp_echo_packet(ident: u16, seq: u16, payload_bytes: u16) -> Vec<u8> {
    let pay_len = usize::from(payload_bytes).clamp(8, 1500);
    let mut pkt = vec![0u8; 8 + pay_len];
    pkt[0] = 8; // Echo Request
    pkt[1] = 0; // Code 0
    pkt[4..6].copy_from_slice(&ident.to_be_bytes());
    pkt[6..8].copy_from_slice(&seq.to_be_bytes());
    for (idx, b) in pkt[8..].iter_mut().enumerate() {
        *b = (idx & 0xff) as u8;
    }
    let csum = icmp_checksum(&pkt);
    pkt[2..4].copy_from_slice(&csum.to_be_bytes());
    pkt
}

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IcmpProbeReply {
    EchoReply,
    FragNeeded,
    Other,
}

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
pub(super) fn parse_icmp_echo_reply(
    buf: &[u8],
    has_ip_hdr: bool,
    expected_id: Option<u16>,
    expected_seq: u16,
) -> IcmpProbeReply {
    let icmp = if has_ip_hdr {
        if buf.len() < 20 {
            return IcmpProbeReply::Other;
        }
        let ihl = usize::from(buf[0] & 0x0f) * 4;
        if ihl < 20 || buf.len() < ihl + 8 {
            return IcmpProbeReply::Other;
        }
        &buf[ihl..]
    } else {
        if buf.len() < 8 {
            return IcmpProbeReply::Other;
        }
        buf
    };
    let icmp_type = icmp[0];
    let icmp_code = icmp[1];
    if icmp_type == 3 && icmp_code == 4 {
        return IcmpProbeReply::FragNeeded;
    }
    if icmp_type == 0 && icmp_code == 0 {
        let rx_id = u16::from_be_bytes([icmp[4], icmp[5]]);
        let rx_seq = u16::from_be_bytes([icmp[6], icmp[7]]);
        if rx_seq == expected_seq && expected_id.is_none_or(|eid| eid == rx_id) {
            return IcmpProbeReply::EchoReply;
        }
    }
    IcmpProbeReply::Other
}

#[cfg(target_os = "linux")]
pub(super) fn probe_icmp_mtu_linux(
    target_ip: std::net::Ipv4Addr,
    payload_bytes: u16,
    seq: u16,
    timeout_ms: u64,
) -> std::io::Result<Option<u32>> {
    const AF_INET: i32 = 2;
    const SOCK_RAW: i32 = 3;
    const SOCK_DGRAM: i32 = 2;
    const IPPROTO_IP: i32 = 0;
    const IPPROTO_ICMP: i32 = 1;
    const IP_MTU_DISCOVER: i32 = 10;
    const IP_PMTUDISC_DO: i32 = 2;
    const POLLIN: i16 = 1;
    #[cfg(any(
        target_arch = "mips",
        target_arch = "mips32r6",
        target_arch = "mips64",
        target_arch = "mips64r6"
    ))]
    const EMSGSIZE_VAL: i32 = 97;
    #[cfg(not(any(
        target_arch = "mips",
        target_arch = "mips32r6",
        target_arch = "mips64",
        target_arch = "mips64r6"
    )))]
    const EMSGSIZE_VAL: i32 = 90;

    #[repr(C)]
    struct SockAddrIn {
        sin_family: u16,
        sin_port: u16,
        sin_addr: u32,
        sin_zero: [u8; 8],
    }

    #[repr(C)]
    struct PollFd {
        fd: i32,
        events: i16,
        revents: i16,
    }

    unsafe extern "C" {
        fn socket(domain: i32, ty: i32, protocol: i32) -> i32;
        fn setsockopt(
            sockfd: i32,
            level: i32,
            optname: i32,
            optval: *const core::ffi::c_void,
            optlen: u32,
        ) -> i32;
        fn sendto(
            sockfd: i32,
            buf: *const core::ffi::c_void,
            len: usize,
            flags: i32,
            dest_addr: *const SockAddrIn,
            addrlen: u32,
        ) -> isize;
        fn recvfrom(
            sockfd: i32,
            buf: *mut core::ffi::c_void,
            len: usize,
            flags: i32,
            src_addr: *mut SockAddrIn,
            addrlen: *mut u32,
        ) -> isize;
        fn poll(fds: *mut PollFd, nfds: usize, timeout: i32) -> i32;
        fn close(fd: i32) -> i32;
    }

    struct RawFdGuard(i32);
    impl std::os::fd::AsRawFd for RawFdGuard {
        fn as_raw_fd(&self) -> std::os::fd::RawFd {
            self.0
        }
    }
    impl Drop for RawFdGuard {
        fn drop(&mut self) {
            if self.0 >= 0 {
                unsafe {
                    let _ = close(self.0);
                }
            }
        }
    }

    let (fd, has_ip_hdr) = {
        let raw_fd = unsafe { socket(AF_INET, SOCK_RAW, IPPROTO_ICMP) };
        if raw_fd >= 0 {
            (raw_fd, true)
        } else {
            let dgram_fd = unsafe { socket(AF_INET, SOCK_DGRAM, IPPROTO_ICMP) };
            if dgram_fd < 0 {
                return Err(std::io::Error::last_os_error());
            }
            (dgram_fd, false)
        }
    };
    let guard = RawFdGuard(fd);
    let _ = net_stack::set_bypass_fwmark(&guard);

    let pmtud = IP_PMTUDISC_DO;
    let rc = unsafe {
        setsockopt(
            fd,
            IPPROTO_IP,
            IP_MTU_DISCOVER,
            (&raw const pmtud).cast::<core::ffi::c_void>(),
            core::mem::size_of::<i32>() as u32,
        )
    };
    if rc < 0 {
        return Err(std::io::Error::last_os_error());
    }

    let ident = ((std::process::id() & 0xffff) as u16) ^ 0x5a3c;
    let pkt = build_icmp_echo_packet(ident, seq, payload_bytes);
    let dst = SockAddrIn {
        sin_family: AF_INET as u16,
        sin_port: 0,
        sin_addr: u32::from_ne_bytes(target_ip.octets()),
        sin_zero: [0; 8],
    };

    let started = Instant::now();
    let sent = unsafe {
        sendto(
            fd,
            pkt.as_ptr().cast::<core::ffi::c_void>(),
            pkt.len(),
            0,
            &raw const dst,
            core::mem::size_of::<SockAddrIn>() as u32,
        )
    };
    if sent < 0 {
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(EMSGSIZE_VAL) {
            return Ok(None);
        }
        return Err(err);
    }

    let deadline = Instant::now() + Duration::from_millis(timeout_ms.clamp(200, 3000));
    let mut rx_buf = [0u8; 2048];
    let expected_id = if has_ip_hdr { Some(ident) } else { None };
    loop {
        let rem_ms = deadline
            .saturating_duration_since(Instant::now())
            .as_millis();
        if rem_ms == 0 {
            return Ok(None);
        }
        let mut pfd = PollFd {
            fd,
            events: POLLIN,
            revents: 0,
        };
        let prc = unsafe { poll(&raw mut pfd, 1, rem_ms.min(1000) as i32) };
        if prc <= 0 {
            if prc == 0 {
                return Ok(None);
            }
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        let mut src_len = core::mem::size_of::<SockAddrIn>() as u32;
        let mut src = SockAddrIn {
            sin_family: 0,
            sin_port: 0,
            sin_addr: 0,
            sin_zero: [0; 8],
        };
        let rcv = unsafe {
            recvfrom(
                fd,
                rx_buf.as_mut_ptr().cast::<core::ffi::c_void>(),
                rx_buf.len(),
                0,
                &raw mut src,
                &raw mut src_len,
            )
        };
        if rcv <= 0 {
            continue;
        }
        if src.sin_addr != dst.sin_addr {
            continue;
        }
        match parse_icmp_echo_reply(&rx_buf[..rcv as usize], has_ip_hdr, expected_id, seq) {
            IcmpProbeReply::EchoReply => {
                return Ok(Some(started.elapsed().as_millis().max(1) as u32));
            }
            IcmpProbeReply::FragNeeded => return Ok(None),
            IcmpProbeReply::Other => continue,
        }
    }
}

pub async fn run_mtu_auto_scan(target_host: Option<&str>) -> Value {
    let raw_target = target_host
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("1.1.1.1");
    let target: String = raw_target
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
        .collect();
    let target = if target.is_empty() {
        "1.1.1.1".to_string()
    } else {
        target
    };

    let resolved_v4: Option<std::net::Ipv4Addr> =
        if let Ok(ip4) = target.parse::<std::net::Ipv4Addr>() {
            Some(ip4)
        } else if let Ok(Ok(addrs)) = tokio::time::timeout(
            Duration::from_secs(2),
            tokio::net::lookup_host((target.as_str(), 0)),
        )
        .await
        {
            addrs
                .into_iter()
                .find_map(|sa| match sa.ip().to_canonical() {
                    std::net::IpAddr::V4(v4) => Some(v4),
                    _ => None,
                })
        } else {
            None
        };

    let mut results: Vec<Value> = Vec::with_capacity(MTU_SCAN_SIZES.len());
    let mut best_mtu: Option<u16> = None;
    #[allow(unused_mut)]
    let mut probe_method = "ping";

    for (idx, &mtu) in MTU_SCAN_SIZES.iter().enumerate() {
        let payload = mtu.saturating_sub(28);
        let started = Instant::now();
        let mut ok = false;
        let mut rtt_ms = 0u32;
        #[allow(unused_mut)]
        let mut need_ping_fallback = true;

        #[cfg(target_os = "linux")]
        if let Some(ip4) = resolved_v4 {
            let seq = (idx as u16) + 1;
            let native_res =
                tokio::task::spawn_blocking(move || probe_icmp_mtu_linux(ip4, payload, seq, 1000))
                    .await;
            if let Ok(Ok(opt_rtt)) = native_res {
                need_ping_fallback = false;
                probe_method = "icmp_df_raw";
                if let Some(ms) = opt_rtt {
                    ok = true;
                    rtt_ms = ms;
                }
            }
        }

        if need_ping_fallback {
            let _ = resolved_v4;
            let _ = idx;
            let mut cmd = Command::new("ping");
            #[cfg(target_os = "windows")]
            cmd.args([
                "-n",
                "1",
                "-w",
                "1000",
                "-f",
                "-l",
                &payload.to_string(),
                &target,
            ]);
            #[cfg(not(target_os = "windows"))]
            cmd.args([
                "-c",
                "1",
                "-W",
                "1",
                "-M",
                "do",
                "-s",
                &payload.to_string(),
                &target,
            ]);
            cmd.kill_on_drop(true);
            let output = tokio::time::timeout(Duration::from_secs(2), cmd.output())
                .await
                .ok()
                .and_then(|r| r.ok());
            let elapsed_ms = started.elapsed().as_millis().min(2000) as u32;
            let stderr_unsupported = output.as_ref().is_some_and(|o| {
                let err = String::from_utf8_lossy(&o.stderr).to_ascii_lowercase();
                err.contains("unrecognized") || err.contains("invalid") || err.contains("busybox")
            });
            if !stderr_unsupported {
                ok = output.as_ref().is_some_and(|o| o.status.success());
                rtt_ms = output
                    .as_ref()
                    .and_then(|o| extract_ping_rtt_ms(&String::from_utf8_lossy(&o.stdout)))
                    .unwrap_or(if ok { elapsed_ms } else { 0 });
            }
        }

        if ok && best_mtu.is_none() {
            best_mtu = Some(mtu);
        }
        results.push(json!({
            "mtu": mtu,
            "payload_bytes": payload,
            "ok": ok,
            "latency_ms": rtt_ms,
        }));
    }

    let all_failed = best_mtu.is_none();
    let recommended_mtu = best_mtu.unwrap_or(1280);
    let recommended_wg_mtu = recommended_mtu.saturating_sub(60).max(1280);
    json!({
        "ok": true,
        "all_failed": all_failed,
        "probe_method": probe_method,
        "target": target,
        "recommended_mtu": recommended_mtu,
        "recommended_wg_mtu": recommended_wg_mtu,
        "results": results,
    })
}

pub(super) fn extract_ping_rtt_ms(stdout: &str) -> Option<u32> {
    for tok in stdout.split_whitespace() {
        if let Some(val) = tok
            .strip_prefix("time=")
            .or_else(|| tok.strip_prefix("time<"))
        {
            let num = val.trim_end_matches("ms");
            if let Ok(f) = num.parse::<f64>() {
                return Some(f.round().max(1.0) as u32);
            }
        }
    }
    None
}

pub async fn build_desync_scoreboard(core: &Arc<CoreManager>) -> Value {
    let (domains_res, addrs_res, health_res) = tokio::join!(
        Box::pin(core.clash_request("GET", "/tachyon/desync/domains", None)),
        Box::pin(core.clash_request("GET", "/tachyon/addresses", None)),
        Box::pin(core.clash_request("GET", "/tachyon/health", None)),
    );
    #[cfg(feature = "fuzzer")]
    let fuzzer = crate::fuzzer::get_status();
    #[cfg(not(feature = "fuzzer"))]
    let fuzzer = json!({
        "running": false,
        "available": false,
        "edition_blocked": true,
    });

    let mut rows: Vec<Value> = Vec::new();
    if let Ok(dom_val) = &domains_res
        && let Some(items) = dom_val
            .get("domains")
            .or_else(|| dom_val.get("items"))
            .and_then(Value::as_array)
            .or_else(|| dom_val.as_array())
    {
        for item in items {
            let host = item
                .get("domain")
                .or_else(|| item.get("host"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if host.is_empty() {
                continue;
            }
            let recipe = item
                .get("strategy")
                .or_else(|| item.get("recipe"))
                .or_else(|| item.get("preset"))
                .and_then(Value::as_str)
                .unwrap_or("auto")
                .to_string();
            let wins = item
                .get("wins")
                .or_else(|| item.get("successes"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let fails = item
                .get("fails")
                .or_else(|| item.get("failures"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let rtt_ms = item
                .get("rtt_ms")
                .or_else(|| item.get("latency_ms"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let pinned = item.get("pinned").and_then(Value::as_bool).unwrap_or(false);
            rows.push(json!({
                "source": "adaptive",
                "target": host,
                "recipe": recipe,
                "wins": wins,
                "fails": fails,
                "latency_ms": rtt_ms,
                "pinned": pinned,
                "healthy": fails == 0 || wins >= fails,
            }));
        }
    }

    if let Ok(addr_val) = &addrs_res
        && let Some(items) = addr_val
            .get("addresses")
            .or_else(|| addr_val.get("items"))
            .and_then(Value::as_array)
            .or_else(|| addr_val.as_array())
    {
        for item in items {
            let addr = item
                .get("addr")
                .or_else(|| item.get("address"))
                .or_else(|| item.get("ip"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if addr.is_empty() {
                continue;
            }
            let fails = item
                .get("failures")
                .or_else(|| item.get("fail_count"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let quarantined = item
                .get("quarantined")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            rows.push(json!({
                "source": "address_health",
                "target": addr,
                "recipe": if quarantined { "quarantine" } else { "healthy" },
                "wins": item.get("successes").and_then(Value::as_u64).unwrap_or(0),
                "fails": fails,
                "latency_ms": item.get("rtt_ms").and_then(Value::as_u64).unwrap_or(0),
                "pinned": false,
                "healthy": !quarantined,
            }));
        }
    }

    if let Some(f_rows) = fuzzer.get("results").and_then(Value::as_array) {
        for r in f_rows.iter().take(24) {
            let name = r
                .get("name")
                .or_else(|| r.get("preset"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if name.is_empty() {
                continue;
            }
            let ok = r.get("success").and_then(Value::as_bool).unwrap_or(false);
            rows.push(json!({
                "source": "fuzzer",
                "target": fuzzer.get("target").and_then(Value::as_str).unwrap_or("probe"),
                "recipe": name,
                "wins": u64::from(ok),
                "fails": u64::from(!ok),
                "latency_ms": r.get("avg_ttfb_ms").or_else(|| r.get("latency_ms")).and_then(Value::as_u64).unwrap_or(0),
                "pinned": false,
                "healthy": ok,
            }));
        }
    }

    let route_dna = domains_res
        .as_ref()
        .ok()
        .and_then(|v| v.get("route_dna"))
        .cloned()
        .unwrap_or_else(|| json!([]));

    json!({
        "ok": true,
        "rows": rows,
        "route_dna": route_dna,
        "adaptive_domains": domains_res.ok().unwrap_or_else(|| json!({})),
        "address_health": addrs_res.ok().unwrap_or_else(|| json!({})),
        "core_health": health_res.ok().unwrap_or_else(|| json!({})),
        "fuzzer_summary": {
            "running": fuzzer.get("running").and_then(Value::as_bool).unwrap_or(false),
            "best_strategy": fuzzer.get("best_strategy").cloned().unwrap_or(Value::Null),
        }
    })
}
