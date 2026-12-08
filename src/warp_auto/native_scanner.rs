//! Native Pure-Rust asynchronous WARP endpoint scanner (AWG31 / WG / MASQUE H3 / MASQUE H2).
//!
//! Performs real WireGuard/AmneziaWG Noise_IKpsk2 handshakes, encrypted QUIC v1 Initial probes,
//! and TLS 1.3 ClientHello probes with bounded concurrency, low-RAM conntrack pacing, two-phase
//! RTT/jitter/loss refinement, and cooperative cancellation.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64_STD};
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UdpSocket;
use tokio::sync::Semaphore;
use x25519_dalek::{PublicKey, StaticSecret};

use crate::core_mgr::WarpAccountBundle;
use crate::store::OutboundSource;

use super::probe::{expand_custom_target_entries, format_endpoint, is_low_ram_host};
use super::types::{
    BUILTIN_MASQUE_H2_CIDRS, BUILTIN_MASQUE_H3_IPS, BUILTIN_WG_CIDRS, CandidateEndpoint,
    DEFAULT_AWG_I1, DEFAULT_MASQUE_SNI, ScanControl, WARP_AUTO_AWG31_JC, WARP_AUTO_AWG31_JMAX,
    WARP_AUTO_AWG31_JMIN, WarpAutoProtocol,
};
use super::wg_noise::{
    build_awg_junk_packets, build_quic_initial_probe, build_tls13_client_hello,
    build_wg_handshake_initiation, is_valid_quic_response, is_valid_tls_server_hello,
    parse_awg_cps_packet, verify_wg_handshake_response,
};

/// Default Cloudflare WARP public key used when an account bundle is not supplied.
const DEFAULT_CLOUDFLARE_WARP_PEER_PUB_B64: &str = "bmXOC+F1FxEMF9dyiK2H5/1SUtzH0JuVo51h2wPfgyo=";

const NATIVE_WG_SCAN_PORTS: &[u16] = &[2408, 500, 1701, 4500, 894, 908];
const NATIVE_MASQUE_PRIMARY_PORTS: &[u16] = &[443, 8443];
const NATIVE_MASQUE_FALLBACK_PORTS: &[u16] = &[8095, 4500, 1701, 500, 4443];
const NATIVE_MASQUE_H2_FALLBACK_PORTS: &[u16] = &[4443, 8095, 1701];

#[derive(Debug, Clone)]
pub struct NativeScanOptions {
    pub protocol: String,
    pub sni: String,
    pub i1: String,
    pub custom_targets: Vec<String>,
    pub max_candidates: usize,
    pub max_results: usize,
    pub concurrency: usize,
    pub per_probe_timeout: Duration,
    pub rounds: usize,
    pub deadline: Instant,
    /// Optional custom Noise H1/H2/S1/S2 for AWG tests/servers (defaults to `(1, 2, 0, 0)`).
    pub h1_type: u32,
    pub h2_type: u32,
    pub s1_pad: usize,
    pub s2_pad: usize,
}

impl Default for NativeScanOptions {
    fn default() -> Self {
        let low_ram = is_low_ram_host();
        Self {
            protocol: "awg31".to_string(),
            sni: DEFAULT_MASQUE_SNI.to_string(),
            i1: DEFAULT_AWG_I1.to_string(),
            custom_targets: Vec::new(),
            max_candidates: if low_ram { 48 } else { 80 },
            max_results: 10,
            concurrency: if low_ram { 16 } else { 40 },
            per_probe_timeout: Duration::from_millis(900),
            rounds: 3,
            deadline: Instant::now() + Duration::from_secs(25),
            h1_type: 1,
            h2_type: 2,
            s1_pad: 0,
            s2_pad: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativeScanResult {
    pub endpoint: String,
    pub ip: String,
    pub port: u16,
    pub protocol: String,
    pub sni: String,
    pub rtt_ms: u32,
    pub jitter_ms: u32,
    pub loss_pct: f32,
    pub verified_handshake: bool,
    pub torn: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NativeScanReport {
    pub results: Vec<NativeScanResult>,
    pub scanned: usize,
    pub total_candidates: usize,
    pub failed: usize,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub used_ephemeral_wg_key: bool,
}

#[derive(Debug, Clone)]
struct ProbeAuthKeys {
    client_priv: [u8; 32],
    peer_pub: [u8; 32],
    wg_reserved: [u8; 3],
    has_registered_wg_key: bool,
}

fn decode_key_32(b64: &str) -> Option<[u8; 32]> {
    let raw = BASE64_STD.decode(b64.trim()).ok()?;
    raw.try_into().ok()
}

fn resolve_probe_keys(bundle: Option<&WarpAccountBundle>) -> ProbeAuthKeys {
    let registered_priv = bundle.and_then(|b| decode_key_32(&b.wg_private_key));
    let has_registered_wg_key = registered_priv.is_some();
    let client_priv = registered_priv.unwrap_or_else(|| {
        let mut raw = [0u8; 32];
        rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut raw);
        StaticSecret::from(raw).to_bytes()
    });
    let peer_pub = bundle
        .and_then(|b| decode_key_32(&b.wg_peer_public_key))
        .or_else(|| decode_key_32(DEFAULT_CLOUDFLARE_WARP_PEER_PUB_B64))
        .unwrap_or_else(|| {
            let s = StaticSecret::from(client_priv);
            PublicKey::from(&s).to_bytes()
        });
    let wg_reserved = bundle
        .filter(|b| b.wg_reserved.len() >= 3)
        .map(|b| [b.wg_reserved[0], b.wg_reserved[1], b.wg_reserved[2]])
        .unwrap_or([0u8; 3]);
    ProbeAuthKeys {
        client_priv,
        peer_pub,
        wg_reserved,
        has_registered_wg_key,
    }
}

fn expand_native_protocols(
    protocol_spec: &str,
    bundle: Option<&WarpAccountBundle>,
) -> Vec<&'static str> {
    match WarpAutoProtocol::parse(protocol_spec) {
        WarpAutoProtocol::Auto => {
            if let Some(b) = bundle {
                let mut protos = Vec::new();
                if !b.wg_private_key.trim().is_empty() {
                    protos.push("awg31");
                }
                if !b.masque_private_key.trim().is_empty() {
                    protos.push("masque");
                    protos.push("masque-h2");
                }
                if !protos.is_empty() {
                    return protos;
                }
            }
            vec!["awg31", "masque", "masque-h2"]
        }
        other => vec![other.as_str()],
    }
}

fn build_builtin_pool_for_protocol(proto_norm: &str, sni: &str) -> Vec<CandidateEndpoint> {
    let mut rng = rand::thread_rng();
    let mut pool = Vec::new();
    let mut push = |host: String, port: u16| {
        let ep = format_endpoint(&host, port);
        pool.push(CandidateEndpoint {
            protocol: proto_norm.to_string(),
            endpoint: ep,
            host,
            port,
            sni: sni.to_string(),
        });
    };
    match proto_norm {
        "masque" => {
            for &port_tier in &[NATIVE_MASQUE_PRIMARY_PORTS, NATIVE_MASQUE_FALLBACK_PORTS] {
                let mut pairs = Vec::new();
                for &port in port_tier {
                    for &ip in BUILTIN_MASQUE_H3_IPS {
                        pairs.push((ip.to_string(), port));
                    }
                }
                if port_tier != NATIVE_MASQUE_PRIMARY_PORTS {
                    pairs.shuffle(&mut rng);
                }
                for (ip, port) in pairs {
                    push(ip, port);
                }
            }
        }
        "masque-h2" => {
            let mut ips = Vec::new();
            for cidr in BUILTIN_MASQUE_H2_CIDRS {
                for (ip, _) in expand_custom_target_entries(&[cidr.to_string()]) {
                    ips.push(ip);
                }
            }
            ips.shuffle(&mut rng);
            // Probe :443 / :8443 across all sampled IPs before falling back to non-443 ports.
            for &port in NATIVE_MASQUE_PRIMARY_PORTS {
                for ip in &ips {
                    push(ip.clone(), port);
                }
            }
            for &port in NATIVE_MASQUE_H2_FALLBACK_PORTS {
                for ip in &ips {
                    push(ip.clone(), port);
                }
            }
        }
        _ => {
            // Sample diverse IPs across Cloudflare WARP /24 ranges
            let mut cidrs: Vec<&str> = BUILTIN_WG_CIDRS.to_vec();
            cidrs.shuffle(&mut rng);
            let mut extra = Vec::new();
            for round in 0..5 {
                for &cidr in &cidrs {
                    if let Some((net_s, _)) = cidr.split_once('/')
                        && let Ok(IpAddr::V4(v4)) = net_s.parse::<IpAddr>()
                    {
                        let o = v4.octets();
                        let host_octet: u8 = (rand::random::<u8>() % 240).saturating_add(1);
                        let ip = format!("{}.{}.{}.{}", o[0], o[1], o[2], host_octet);
                        let port = NATIVE_WG_SCAN_PORTS
                            [(round + usize::from(o[2])) % NATIVE_WG_SCAN_PORTS.len()];
                        extra.push((ip, port));
                    }
                }
            }
            extra.shuffle(&mut rng);
            for (ip, port) in extra {
                push(ip, port);
            }
        }
    }
    pool
}

/// Build an unbiased shuffled candidate pool for native scanning.
/// Notice: if `custom_targets` already provides explicit host:port or IPs and `include_builtin_pool`
/// is disabled, only those targets are probed (useful for deterministic scanning & testing).
#[cfg(test)]
pub fn collect_native_scan_targets(
    opts: &NativeScanOptions,
    include_builtin_pool: bool,
) -> Vec<CandidateEndpoint> {
    let protos = expand_native_protocols(&opts.protocol, None);
    collect_native_scan_targets_for_protocols(opts, &protos, include_builtin_pool)
}

fn collect_native_scan_targets_for_protocols(
    opts: &NativeScanOptions,
    protos: &[&str],
    include_builtin_pool: bool,
) -> Vec<CandidateEndpoint> {
    let sni = if opts.sni.trim().is_empty() {
        DEFAULT_MASQUE_SNI.to_string()
    } else {
        opts.sni.trim().to_string()
    };

    let max_candidates = opts.max_candidates;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut try_push = |cand: CandidateEndpoint| -> bool {
        if out.len() >= max_candidates {
            return false;
        }
        if seen.insert(format!("{}:{}", cand.protocol, cand.endpoint)) {
            out.push(cand);
        }
        out.len() < max_candidates
    };

    let custom_entries = expand_custom_target_entries(&opts.custom_targets);
    for (host, opt_port) in custom_entries {
        for &proto_norm in protos {
            let default_port = if proto_norm.starts_with("masque") {
                443u16
            } else {
                2408u16
            };
            let port = opt_port.unwrap_or(default_port);
            let ep = format_endpoint(&host, port);
            if !try_push(CandidateEndpoint {
                protocol: proto_norm.to_string(),
                endpoint: ep,
                host: host.clone(),
                port,
                sni: sni.clone(),
            }) {
                return out;
            }
        }
    }

    if include_builtin_pool && out.len() < max_candidates {
        let mut pools: Vec<std::collections::VecDeque<CandidateEndpoint>> = protos
            .iter()
            .map(|p| build_builtin_pool_for_protocol(p, &sni).into())
            .collect();
        while out.len() < max_candidates {
            let mut progressed = false;
            for pool in &mut pools {
                while let Some(cand) = pool.pop_front() {
                    let key = format!("{}:{}", cand.protocol, cand.endpoint);
                    if seen.insert(key) {
                        out.push(cand);
                        progressed = true;
                        break;
                    }
                }
                if out.len() >= max_candidates {
                    break;
                }
            }
            if !progressed {
                break;
            }
        }
    }

    out.truncate(max_candidates);
    out
}

async fn probe_single_udp_wg(
    addr: SocketAddr,
    proto: &str,
    keys: &ProbeAuthKeys,
    opts: &NativeScanOptions,
) -> Option<u32> {
    let bind_addr: SocketAddr = if addr.is_ipv6() {
        "[::]:0".parse().ok()?
    } else {
        "0.0.0.0:0".parse().ok()?
    };
    let sock = UdpSocket::bind(bind_addr).await.ok()?;
    let _ = crate::net_stack::set_bypass_fwmark(&sock);
    sock.connect(addr).await.ok()?;

    if proto == "awg31" {
        let i1_spec = if opts.i1.trim().is_empty() {
            DEFAULT_AWG_I1
        } else {
            opts.i1.trim()
        };
        let cps = parse_awg_cps_packet(i1_spec);
        if !cps.is_empty() {
            let _ = sock.send(&cps).await;
        }
        for junk in build_awg_junk_packets(
            usize::from(WARP_AUTO_AWG31_JC),
            usize::from(WARP_AUTO_AWG31_JMIN),
            usize::from(WARP_AUTO_AWG31_JMAX),
        ) {
            let _ = sock.send(&junk).await;
        }
    }

    let sender_idx = rand::random::<u32>().max(1);
    let (init_pkt, state) = build_wg_handshake_initiation(
        &keys.client_priv,
        &keys.peer_pub,
        sender_idx,
        opts.h1_type,
        opts.s1_pad,
        keys.wg_reserved,
    );

    let start = Instant::now();
    sock.send(&init_pkt).await.ok()?;

    let mut recv_buf = vec![0u8; 2048];
    let recv_res = tokio::time::timeout(opts.per_probe_timeout, sock.recv(&mut recv_buf)).await;
    let n = match recv_res {
        Ok(Ok(len)) => len,
        _ => return None,
    };

    if verify_wg_handshake_response(&recv_buf[..n], &state, opts.h2_type, opts.s2_pad) {
        Some(start.elapsed().as_millis().min(u32::MAX as u128) as u32)
    } else {
        None
    }
}

async fn probe_single_udp_quic(addr: SocketAddr, sni: &str, timeout: Duration) -> Option<u32> {
    let bind_addr: SocketAddr = if addr.is_ipv6() {
        "[::]:0".parse().ok()?
    } else {
        "0.0.0.0:0".parse().ok()?
    };
    let sock = UdpSocket::bind(bind_addr).await.ok()?;
    let _ = crate::net_stack::set_bypass_fwmark(&sock);
    sock.connect(addr).await.ok()?;

    let probe = build_quic_initial_probe(sni);
    let start = Instant::now();
    sock.send(&probe).await.ok()?;

    let mut recv_buf = vec![0u8; 2048];
    let n = match tokio::time::timeout(timeout, sock.recv(&mut recv_buf)).await {
        Ok(Ok(len)) => len,
        _ => return None,
    };

    if is_valid_quic_response(&recv_buf[..n]) {
        Some(start.elapsed().as_millis().min(u32::MAX as u128) as u32)
    } else {
        None
    }
}

async fn probe_single_tcp_tls(addr: SocketAddr, sni: &str, timeout: Duration) -> Option<u32> {
    let start = Instant::now();
    let mut stream = tokio::time::timeout(timeout, crate::net_stack::connect_tcp_bypass(addr))
        .await
        .ok()?
        .ok()?;
    let ch = build_tls13_client_hello(sni, &["h2", "http/1.1"]);
    tokio::time::timeout(timeout, stream.write_all(&ch))
        .await
        .ok()?
        .ok()?;

    let mut recv_buf = vec![0u8; 2048];
    let n = tokio::time::timeout(timeout, stream.read(&mut recv_buf))
        .await
        .ok()?
        .ok()?;
    if is_valid_tls_server_hello(&recv_buf[..n]) {
        Some(start.elapsed().as_millis().min(u32::MAX as u128) as u32)
    } else {
        None
    }
}

async fn probe_candidate_once(
    cand: &CandidateEndpoint,
    keys: &ProbeAuthKeys,
    opts: &NativeScanOptions,
) -> Option<u32> {
    let ip: IpAddr = cand.host.parse().ok()?;
    let addr = SocketAddr::new(ip, cand.port);
    match cand.protocol.as_str() {
        "masque" => probe_single_udp_quic(addr, &cand.sni, opts.per_probe_timeout).await,
        "masque-h2" => probe_single_tcp_tls(addr, &cand.sni, opts.per_probe_timeout).await,
        other => probe_single_udp_wg(addr, other, keys, opts).await,
    }
}

fn summarize_rtts(rtts: &[u32], total_attempts: usize) -> (u32, u32, f32) {
    if rtts.is_empty() || total_attempts == 0 {
        return (u32::MAX, 0, 100.0);
    }
    let mut sorted = rtts.to_vec();
    sorted.sort_unstable();
    let median = sorted[sorted.len() / 2];
    let jitter = sorted
        .last()
        .copied()
        .unwrap_or(0)
        .saturating_sub(sorted.first().copied().unwrap_or(0));
    let failed = total_attempts.saturating_sub(rtts.len());
    let loss_pct = ((failed as f32) / (total_attempts as f32)) * 100.0;
    (median, jitter, loss_pct)
}

async fn sleep_or_cancel(dur: Duration, ctrl: Option<&Arc<ScanControl>>) -> bool {
    if dur.is_zero() {
        return ctrl.is_some_and(|c| c.is_cancelled());
    }
    if let Some(c) = ctrl {
        if c.is_cancelled() {
            return true;
        }
        tokio::select! {
            _ = c.cancel_notify.notified() => true,
            _ = tokio::time::sleep(dur) => c.is_cancelled(),
        }
    } else {
        tokio::time::sleep(dur).await;
        false
    }
}

/// Run the native Pure-Rust two-phase WARP endpoint scan (public CLI/API entry).
#[cfg_attr(not(test), allow(dead_code))]
pub async fn run_native_warp_scan(
    opts: NativeScanOptions,
    include_builtin_pool: bool,
) -> anyhow::Result<Vec<NativeScanResult>> {
    let report = run_native_warp_scan_report(opts, include_builtin_pool).await?;
    Ok(report.results)
}

/// Run the native Pure-Rust two-phase WARP endpoint scan and return real attempt counters.
#[cfg_attr(not(test), allow(dead_code))]
pub async fn run_native_warp_scan_report(
    opts: NativeScanOptions,
    include_builtin_pool: bool,
) -> anyhow::Result<NativeScanReport> {
    run_native_warp_scan_report_with_bundle(opts, None, include_builtin_pool).await
}

/// Run the native Pure-Rust two-phase WARP endpoint scan with an optional account bundle and return full report.
pub async fn run_native_warp_scan_report_with_bundle(
    opts: NativeScanOptions,
    bundle: Option<&WarpAccountBundle>,
    include_builtin_pool: bool,
) -> anyhow::Result<NativeScanReport> {
    run_native_warp_scan_report_core(opts, bundle, None, include_builtin_pool, false).await
}

/// Run the native Pure-Rust two-phase WARP endpoint scan with optional account bundle and cancel controller.
pub(super) async fn run_native_warp_scan_inner(
    opts: NativeScanOptions,
    bundle: Option<&WarpAccountBundle>,
    ctrl: Option<&Arc<ScanControl>>,
    include_builtin_pool: bool,
) -> anyhow::Result<Vec<NativeScanResult>> {
    run_native_warp_scan_report_core(opts, bundle, ctrl, include_builtin_pool, true)
        .await
        .map(|report| report.results)
}

fn select_diverse_phase1_hits(
    mut phase1: Vec<(CandidateEndpoint, u32)>,
    refine_cap: usize,
) -> Vec<(CandidateEndpoint, u32)> {
    phase1.sort_by_key(|(_, ms)| *ms);
    if phase1.len() <= refine_cap {
        return phase1;
    }
    let mut distinct_protos: Vec<String> = Vec::new();
    for (c, _) in &phase1 {
        if !distinct_protos.contains(&c.protocol) {
            distinct_protos.push(c.protocol.clone());
        }
    }
    if distinct_protos.len() <= 1 {
        phase1.truncate(refine_cap);
        return phase1;
    }
    let per_proto_quota = (refine_cap / distinct_protos.len()).max(2);
    let mut picked = vec![false; phase1.len()];
    let mut selected = Vec::with_capacity(refine_cap);
    for proto in &distinct_protos {
        let mut taken = 0usize;
        for (idx, (cand, ms)) in phase1.iter().enumerate() {
            if cand.protocol == *proto && !picked[idx] {
                picked[idx] = true;
                selected.push((cand.clone(), *ms));
                taken += 1;
                if taken >= per_proto_quota || selected.len() >= refine_cap {
                    break;
                }
            }
        }
    }
    for (idx, (cand, ms)) in phase1.into_iter().enumerate() {
        if selected.len() >= refine_cap {
            break;
        }
        if !picked[idx] {
            selected.push((cand, ms));
        }
    }
    selected.sort_by_key(|(_, ms)| *ms);
    selected
}

async fn run_native_warp_scan_report_core(
    opts: NativeScanOptions,
    bundle: Option<&WarpAccountBundle>,
    ctrl: Option<&Arc<ScanControl>>,
    include_builtin_pool: bool,
    filter_protos_by_bundle: bool,
) -> anyhow::Result<NativeScanReport> {
    if ctrl.is_some_and(|c| c.is_cancelled()) {
        anyhow::bail!("Сканирование отменено пользователем");
    }

    let protos = expand_native_protocols(
        &opts.protocol,
        if filter_protos_by_bundle {
            bundle
        } else {
            None
        },
    );
    let targets = collect_native_scan_targets_for_protocols(&opts, &protos, include_builtin_pool);
    let keys = Arc::new(resolve_probe_keys(bundle));
    let probes_wg = protos.iter().any(|p| *p == "awg31" || *p == "wg");
    let used_ephemeral_wg_key = probes_wg && !keys.has_registered_wg_key;
    if targets.is_empty() {
        return Ok(NativeScanReport {
            used_ephemeral_wg_key,
            ..NativeScanReport::default()
        });
    }
    let opts_arc = Arc::new(opts);
    let concurrency = opts_arc.concurrency.clamp(1, 64);
    let sem = Arc::new(Semaphore::new(concurrency));
    let total = targets.len();
    let checked = Arc::new(AtomicUsize::new(0));
    let found = Arc::new(AtomicUsize::new(0));
    let low_ram = is_low_ram_host();
    let pacing = if low_ram {
        Duration::from_millis(8)
    } else {
        Duration::from_millis(2)
    };

    if let Some(c) = ctrl {
        c.set_counts(0, total, 0);
    }

    // Phase 1: bounded concurrent discovery pass
    let mut handles = Vec::with_capacity(targets.len());
    for (idx, cand) in targets.into_iter().enumerate() {
        if Instant::now() >= opts_arc.deadline || ctrl.is_some_and(|c| c.is_cancelled()) {
            break;
        }
        let Ok(permit) = Arc::clone(&sem).acquire_owned().await else {
            break;
        };
        if idx > 0 && sleep_or_cancel(pacing, ctrl).await {
            drop(permit);
            break;
        }

        let keys_c = Arc::clone(&keys);
        let opts_c = Arc::clone(&opts_arc);
        let checked_c = Arc::clone(&checked);
        let found_c = Arc::clone(&found);
        let ctrl_c = ctrl.cloned();

        handles.push(tokio::spawn(async move {
            let _permit = permit;
            if Instant::now() >= opts_c.deadline
                || ctrl_c.as_ref().is_some_and(|c| c.is_cancelled())
            {
                return None;
            }
            let rtt = probe_candidate_once(&cand, &keys_c, &opts_c).await;
            let c_num = checked_c.fetch_add(1, Ordering::Relaxed) + 1;
            let f_num = if rtt.is_some() {
                found_c.fetch_add(1, Ordering::Relaxed) + 1
            } else {
                found_c.load(Ordering::Relaxed)
            };
            if let Some(ref c) = ctrl_c {
                c.set_counts(c_num.min(total), total, f_num);
            }
            rtt.map(|ms| (cand, ms))
        }));
    }

    let mut phase1 = Vec::new();
    for h in handles {
        if let Ok(Some(hit)) = h.await {
            phase1.push(hit);
        }
    }

    if ctrl.is_some_and(|c| c.is_cancelled()) {
        anyhow::bail!("Сканирование отменено пользователем");
    }
    if phase1.is_empty() {
        let scanned = checked.load(Ordering::Relaxed);
        let hits = found.load(Ordering::Relaxed);
        return Ok(NativeScanReport {
            results: Vec::new(),
            scanned,
            total_candidates: total,
            failed: scanned.saturating_sub(hits),
            used_ephemeral_wg_key,
        });
    }

    let refine_cap = opts_arc.max_results.saturating_mul(2).clamp(6, 24);
    let phase1 = select_diverse_phase1_hits(phase1, refine_cap);

    // Phase 2: multi-round RTT/jitter/loss refinement on top candidates
    let total_rounds = opts_arc.rounds.clamp(1, 5);
    let extra_rounds = total_rounds.saturating_sub(1);

    let mut results = Vec::with_capacity(phase1.len());
    let mut refine_handles = Vec::with_capacity(phase1.len());
    let refine_sem = Arc::new(Semaphore::new(concurrency.min(16)));

    for (cand, first_rtt) in phase1 {
        if Instant::now() >= opts_arc.deadline || ctrl.is_some_and(|c| c.is_cancelled()) {
            results.push(NativeScanResult {
                endpoint: cand.endpoint,
                ip: cand.host,
                port: cand.port,
                protocol: cand.protocol,
                sni: cand.sni,
                rtt_ms: first_rtt,
                jitter_ms: 0,
                loss_pct: 0.0,
                verified_handshake: true,
                torn: false,
            });
            continue;
        }
        let Ok(permit) = Arc::clone(&refine_sem).acquire_owned().await else {
            break;
        };
        let keys_c = Arc::clone(&keys);
        let opts_c = Arc::clone(&opts_arc);
        let ctrl_c = ctrl.cloned();

        refine_handles.push(tokio::spawn(async move {
            let _permit = permit;
            let mut rtts = vec![first_rtt];
            let mut attempts = 1usize;
            for _ in 0..extra_rounds {
                if Instant::now() >= opts_c.deadline
                    || ctrl_c.as_ref().is_some_and(|c| c.is_cancelled())
                {
                    break;
                }
                attempts += 1;
                if let Some(ms) = probe_candidate_once(&cand, &keys_c, &opts_c).await {
                    rtts.push(ms);
                }
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
            let (rtt_ms, jitter_ms, loss_pct) = summarize_rtts(&rtts, attempts);
            NativeScanResult {
                endpoint: cand.endpoint,
                ip: cand.host,
                port: cand.port,
                protocol: cand.protocol,
                sni: cand.sni,
                rtt_ms,
                jitter_ms,
                loss_pct,
                verified_handshake: true,
                torn: false,
            }
        }));
    }

    for h in refine_handles {
        if let Ok(item) = h.await {
            results.push(item);
        }
    }

    results.sort_by(|a, b| {
        a.loss_pct
            .total_cmp(&b.loss_pct)
            .then_with(|| a.rtt_ms.cmp(&b.rtt_ms))
            .then_with(|| a.jitter_ms.cmp(&b.jitter_ms))
    });
    results.truncate(opts_arc.max_results.max(1));
    let scanned = checked.load(Ordering::Relaxed);
    let hits = found.load(Ordering::Relaxed);
    Ok(NativeScanReport {
        results,
        scanned,
        total_candidates: total,
        failed: scanned.saturating_sub(hits),
        used_ephemeral_wg_key,
    })
}

/// Convenience wrapper driven by `OutboundSource` + `WarpAccountBundle` for WARP Auto discovery.
pub(super) async fn run_native_warp_accelerator(
    src: &OutboundSource,
    bundle: &WarpAccountBundle,
    ctrl: Option<&Arc<ScanControl>>,
    deadline: Instant,
    max_results: usize,
) -> anyhow::Result<Vec<CandidateEndpoint>> {
    let proto = WarpAutoProtocol::parse(&src.warp_auto_protocol).as_str();
    let sni = if src.warp_auto_sni.trim().is_empty() {
        DEFAULT_MASQUE_SNI.to_string()
    } else {
        super::policy::validate_masque_sni(&src.warp_auto_sni)
            .map_err(|e| anyhow::anyhow!("{e}"))?
    };
    let i1 = if src.warp_auto_awg_i1.trim().is_empty() {
        DEFAULT_AWG_I1.to_string()
    } else {
        src.warp_auto_awg_i1.trim().to_string()
    };

    let low_ram = is_low_ram_host();
    let opts = NativeScanOptions {
        protocol: proto.to_string(),
        sni,
        i1,
        custom_targets: src.warp_auto_custom_targets.clone(),
        max_candidates: if low_ram { 36 } else { 64 },
        max_results: max_results.clamp(4, 24),
        concurrency: if low_ram { 16 } else { 36 },
        per_probe_timeout: Duration::from_millis(850),
        rounds: 3,
        deadline: deadline.min(Instant::now() + Duration::from_secs(25)),
        ..NativeScanOptions::default()
    };

    let hits = run_native_warp_scan_inner(opts, Some(bundle), ctrl, true).await?;
    Ok(to_candidate_endpoints(&hits))
}

pub fn to_candidate_endpoints(results: &[NativeScanResult]) -> Vec<CandidateEndpoint> {
    results
        .iter()
        .filter(|r| !r.torn)
        .map(|r| CandidateEndpoint {
            protocol: r.protocol.clone(),
            endpoint: r.endpoint.clone(),
            host: r.ip.clone(),
            port: r.port,
            sni: r.sni.clone(),
        })
        .collect()
}

#[cfg(test)]
pub fn format_native_scan_json(
    results: &[NativeScanResult],
    scanned_count: usize,
) -> serde_json::Value {
    serde_json::json!({
        "schema_version": 1,
        "scanner": "native",
        "version": env!("CARGO_PKG_VERSION"),
        "scanned": scanned_count,
        "working": results,
    })
}

pub fn format_native_scan_report_json(report: &NativeScanReport) -> serde_json::Value {
    serde_json::json!({
        "schema_version": 1,
        "scanner": "native",
        "version": env!("CARGO_PKG_VERSION"),
        "scanned": report.scanned,
        "total_candidates": report.total_candidates,
        "failed": report.failed,
        "working": report.results,
    })
}

/// Verify an IPv4 CIDR token helper sanity check (unused helper avoided).
#[allow(dead_code)]
fn _parse_v4(raw: &str) -> Option<Ipv4Addr> {
    raw.parse::<Ipv4Addr>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::warp_auto::wg_noise::{
        blake2s_256, blake2s_hash_two, blake2s_mac128, chacha20_poly1305_open,
        chacha20_poly1305_seal, wg_kdf1, wg_kdf2, wg_kdf3,
    };
    use tokio::net::TcpListener;

    async fn spawn_mock_wg_udp_endpoint(
        responder_priv: [u8; 32],
        delay: Duration,
        h1_type: u32,
        s1_pad: usize,
        h2_type: u32,
        s2_pad: usize,
    ) -> SocketAddr {
        let sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let addr = sock.local_addr().unwrap();
        tokio::spawn(async move {
            let mut buf = vec![0u8; 2048];
            let resp_secret = StaticSecret::from(responder_priv);
            let resp_pub = PublicKey::from(&resp_secret);
            loop {
                let Ok((n, peer)) = sock.recv_from(&mut buf).await else {
                    break;
                };
                if n != s1_pad + 148 {
                    continue;
                }
                let body = &buf[s1_pad..n];
                if u32::from_le_bytes([body[0], body[1], body[2], body[3]]) != h1_type {
                    continue;
                }
                let peer_sender_idx = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
                let mut ck = blake2s_256(b"Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s");
                let mut h = blake2s_hash_two(&ck, b"WireGuard v1 zx2c4 Jason@zx2c4.com");
                h = blake2s_hash_two(&h, resp_pub.as_bytes());
                let e_i: [u8; 32] = body[8..40].try_into().unwrap();
                let e_i_pub = PublicKey::from(e_i);
                h = blake2s_hash_two(&h, &e_i);
                ck = wg_kdf1(&ck, &e_i);
                let es = resp_secret.diffie_hellman(&e_i_pub);
                let (next_ck, k1) = wg_kdf2(&ck, es.as_bytes());
                ck = next_ck;
                let Some(s_i) = chacha20_poly1305_open(&k1, &[0u8; 12], &h, &body[40..88]) else {
                    continue;
                };
                h = blake2s_hash_two(&h, &body[40..88]);
                let s_i_arr: [u8; 32] = s_i.try_into().unwrap();
                let s_i_pub = PublicKey::from(s_i_arr);
                let ss = resp_secret.diffie_hellman(&s_i_pub);
                let (next_ck, k2) = wg_kdf2(&ck, ss.as_bytes());
                ck = next_ck;
                if chacha20_poly1305_open(&k2, &[0u8; 12], &h, &body[88..116]).is_none() {
                    continue;
                }
                h = blake2s_hash_two(&h, &body[88..116]);

                let mut re_raw = [0u8; 32];
                rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut re_raw);
                let re_secret = StaticSecret::from(re_raw);
                let re_pub = PublicKey::from(&re_secret);
                h = blake2s_hash_two(&h, re_pub.as_bytes());
                ck = wg_kdf1(&ck, re_pub.as_bytes());
                ck = wg_kdf1(&ck, re_secret.diffie_hellman(&e_i_pub).as_bytes());
                ck = wg_kdf1(&ck, re_secret.diffie_hellman(&s_i_pub).as_bytes());
                let (_ck, tau, k3) = wg_kdf3(&ck, &[0u8; 32]);
                h = blake2s_hash_two(&h, &tau);
                let enc_nothing = chacha20_poly1305_seal(&k3, &[0u8; 12], &h, &[]);

                let mut resp = vec![0x33u8; s2_pad];
                resp.extend_from_slice(&h2_type.to_le_bytes());
                resp.extend_from_slice(&0x1122_3344u32.to_le_bytes());
                resp.extend_from_slice(&peer_sender_idx.to_le_bytes());
                resp.extend_from_slice(re_pub.as_bytes());
                resp.extend_from_slice(&enc_nothing);
                let mac1 =
                    blake2s_mac128(&blake2s_hash_two(b"mac1----", &s_i_arr), &resp[s2_pad..]);
                resp.extend_from_slice(&mac1);
                resp.extend_from_slice(&[0u8; 16]);

                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                let _ = sock.send_to(&resp, peer).await;
            }
        });
        addr
    }

    #[tokio::test]
    async fn native_scanner_ranks_fast_wg_endpoints_rejects_bad_keys_and_formats_schema() {
        let resp_priv = [0x42u8; 32];
        let resp_pub = PublicKey::from(&StaticSecret::from(resp_priv)).to_bytes();
        let client_priv = [0x24u8; 32];

        let fast_addr =
            spawn_mock_wg_udp_endpoint(resp_priv, Duration::from_millis(5), 1, 0, 2, 0).await;
        let slow_addr =
            spawn_mock_wg_udp_endpoint(resp_priv, Duration::from_millis(75), 1, 0, 2, 0).await;
        // Dead / silent port
        let silent_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let dead_addr = silent_sock.local_addr().unwrap();
        // Wrong key responder
        let wrong_addr =
            spawn_mock_wg_udp_endpoint([0x99u8; 32], Duration::from_millis(1), 1, 0, 2, 0).await;

        let bundle = WarpAccountBundle {
            wg_private_key: BASE64_STD.encode(client_priv),
            wg_peer_public_key: BASE64_STD.encode(resp_pub),
            ..Default::default()
        };

        let opts = NativeScanOptions {
            protocol: "awg31".to_string(),
            custom_targets: vec![
                slow_addr.to_string(),
                dead_addr.to_string(),
                wrong_addr.to_string(),
                fast_addr.to_string(),
            ],
            max_candidates: 10,
            max_results: 5,
            concurrency: 4,
            per_probe_timeout: Duration::from_millis(250),
            rounds: 3,
            deadline: Instant::now() + Duration::from_secs(10),
            ..NativeScanOptions::default()
        };

        let results = run_native_warp_scan_inner(opts, Some(&bundle), None, false)
            .await
            .unwrap();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].endpoint, fast_addr.to_string());
        assert_eq!(results[1].endpoint, slow_addr.to_string());
        assert!(results[0].rtt_ms <= results[1].rtt_ms);
        assert!(results[0].verified_handshake);

        // Verify native scan JSON output structure
        let json_val = format_native_scan_json(&results, 4);
        assert_eq!(json_val["schema_version"], 1);
        let working = json_val["working"].as_array().unwrap();
        assert_eq!(working.len(), 2);
        assert_eq!(working[0]["endpoint"], fast_addr.to_string());
    }

    #[tokio::test]
    async fn native_scanner_probes_masque_h2_tls_and_honors_cancellation() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 1024];
                    if let Ok(n) = stream.read(&mut buf).await
                        && n > 5
                        && buf[0] == 0x16
                    {
                        let mut sh = vec![0u8; 48];
                        sh[0] = 0x16;
                        sh[1] = 0x03;
                        sh[2] = 0x03;
                        sh[4] = 43;
                        sh[5] = 0x02;
                        let _ = stream.write_all(&sh).await;
                    }
                });
            }
        });

        let opts = NativeScanOptions {
            protocol: "masque-h2".to_string(),
            custom_targets: vec![addr.to_string()],
            max_candidates: 4,
            max_results: 4,
            concurrency: 2,
            per_probe_timeout: Duration::from_millis(400),
            rounds: 2,
            deadline: Instant::now() + Duration::from_secs(5),
            ..NativeScanOptions::default()
        };
        let hits = run_native_warp_scan_inner(opts.clone(), None, None, false)
            .await
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].protocol, "masque-h2");

        let ctrl = Arc::new(ScanControl::new(1));
        ctrl.request_cancel();
        let cancelled = run_native_warp_scan_inner(opts.clone(), None, Some(&ctrl), false).await;
        assert!(cancelled.is_err());

        // Report with 0 working candidates on closed UDP port still records real scanned/failed counts.
        let closed_sock = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let closed_port = closed_sock.local_addr().unwrap().port();
        drop(closed_sock);
        let miss_opts = NativeScanOptions {
            protocol: "awg31".to_string(),
            custom_targets: vec![format!("127.0.0.1:{closed_port}")],
            max_candidates: 1,
            max_results: 4,
            concurrency: 1,
            per_probe_timeout: Duration::from_millis(120),
            rounds: 1,
            deadline: Instant::now() + Duration::from_secs(3),
            ..NativeScanOptions::default()
        };
        let report = run_native_warp_scan_report(miss_opts, false).await.unwrap();
        assert_eq!(report.total_candidates, 1);
        assert_eq!(report.scanned, 1);
        assert_eq!(report.failed, 1);
        assert!(report.results.is_empty());

        let report_json = format_native_scan_report_json(&report);
        assert_eq!(report_json["scanned"], 1);
        assert_eq!(report_json["total_candidates"], 1);
        assert_eq!(report_json["failed"], 1);
    }

    #[test]
    fn auto_collect_scans_multiprotocol_with_balanced_443_priority() {
        let opts = NativeScanOptions {
            protocol: "auto".to_string(),
            max_candidates: 24,
            ..NativeScanOptions::default()
        };
        let targets = collect_native_scan_targets(&opts, true);
        assert_eq!(targets.len(), 24);
        assert!(targets.iter().any(|c| c.protocol == "awg31"));
        assert!(
            targets
                .iter()
                .any(|c| c.protocol == "masque" && c.port == 443)
        );
        assert!(
            targets
                .iter()
                .any(|c| c.protocol == "masque-h2" && c.port == 443)
        );
        let first_mq_443 = targets
            .iter()
            .position(|c| c.protocol == "masque" && c.port == 443)
            .unwrap();
        if let Some(first_mq_non443) = targets
            .iter()
            .position(|c| c.protocol == "masque" && !NATIVE_MASQUE_PRIMARY_PORTS.contains(&c.port))
        {
            assert!(first_mq_443 < first_mq_non443);
        }

        let mq_only = WarpAccountBundle {
            masque_private_key: "MQ_PRIV".to_string(),
            ..Default::default()
        };
        assert_eq!(
            expand_native_protocols("auto", Some(&mq_only)),
            vec!["masque", "masque-h2"]
        );

        let both = WarpAccountBundle {
            wg_private_key: "WG_PRIV".to_string(),
            masque_private_key: "MQ_PRIV".to_string(),
            ..Default::default()
        };
        assert_eq!(
            expand_native_protocols("auto", Some(&both)),
            vec!["awg31", "masque", "masque-h2"]
        );
    }

    #[tokio::test]
    async fn native_scanner_embeds_wg_reserved_and_reports_real_scanned_count() {
        let resp_priv = [0x42u8; 32];
        let resp_pub = PublicKey::from(&StaticSecret::from(resp_priv)).to_bytes();
        let client_priv = [0x24u8; 32];
        let expected_reserved = [0x11u8, 0x22, 0x33];

        let sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let wg_addr = sock.local_addr().unwrap();
        tokio::spawn(async move {
            let mut buf = vec![0u8; 2048];
            let resp_secret = StaticSecret::from(resp_priv);
            let resp_pub_k = PublicKey::from(&resp_secret);
            loop {
                let Ok((n, peer)) = sock.recv_from(&mut buf).await else {
                    break;
                };
                if n != 148 {
                    continue;
                }
                let body = &buf[..n];
                if body[0] != 1 || body[1..4] != expected_reserved {
                    continue;
                }
                let mac1_key = blake2s_hash_two(b"mac1----", resp_pub_k.as_bytes());
                let mut check_body = body[..116].to_vec();
                check_body[1..4].copy_from_slice(&[0, 0, 0]);
                if blake2s_mac128(&mac1_key, &check_body) != body[116..132] {
                    continue;
                }
                let peer_sender_idx = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
                let mut ck = blake2s_256(b"Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s");
                let mut h = blake2s_hash_two(&ck, b"WireGuard v1 zx2c4 Jason@zx2c4.com");
                h = blake2s_hash_two(&h, resp_pub_k.as_bytes());
                let e_i: [u8; 32] = body[8..40].try_into().unwrap();
                let e_i_pub = PublicKey::from(e_i);
                h = blake2s_hash_two(&h, &e_i);
                ck = wg_kdf1(&ck, &e_i);
                let es = resp_secret.diffie_hellman(&e_i_pub);
                let (next_ck, k1) = wg_kdf2(&ck, es.as_bytes());
                ck = next_ck;
                let Some(s_i) = chacha20_poly1305_open(&k1, &[0u8; 12], &h, &body[40..88]) else {
                    continue;
                };
                h = blake2s_hash_two(&h, &body[40..88]);
                let s_i_arr: [u8; 32] = s_i.try_into().unwrap();
                let s_i_pub = PublicKey::from(s_i_arr);
                let ss = resp_secret.diffie_hellman(&s_i_pub);
                let (next_ck, k2) = wg_kdf2(&ck, ss.as_bytes());
                ck = next_ck;
                if chacha20_poly1305_open(&k2, &[0u8; 12], &h, &body[88..116]).is_none() {
                    continue;
                }
                h = blake2s_hash_two(&h, &body[88..116]);

                let mut re_raw = [0u8; 32];
                rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut re_raw);
                let re_secret = StaticSecret::from(re_raw);
                let re_pub = PublicKey::from(&re_secret);
                h = blake2s_hash_two(&h, re_pub.as_bytes());
                ck = wg_kdf1(&ck, re_pub.as_bytes());
                ck = wg_kdf1(&ck, re_secret.diffie_hellman(&e_i_pub).as_bytes());
                ck = wg_kdf1(&ck, re_secret.diffie_hellman(&s_i_pub).as_bytes());
                let (_ck, tau, k3) = wg_kdf3(&ck, &[0u8; 32]);
                h = blake2s_hash_two(&h, &tau);
                let enc_nothing = chacha20_poly1305_seal(&k3, &[0u8; 12], &h, &[]);

                let mut resp = Vec::with_capacity(92);
                resp.extend_from_slice(&2u32.to_le_bytes());
                resp.extend_from_slice(&0x1122_3344u32.to_le_bytes());
                resp.extend_from_slice(&peer_sender_idx.to_le_bytes());
                resp.extend_from_slice(re_pub.as_bytes());
                resp.extend_from_slice(&enc_nothing);
                let mac1 = blake2s_mac128(&blake2s_hash_two(b"mac1----", &s_i_arr), &resp);
                resp.extend_from_slice(&mac1);
                resp.extend_from_slice(&[0u8; 16]);
                let _ = sock.send_to(&resp, peer).await;
            }
        });

        let dead_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let dead_addr = dead_sock.local_addr().unwrap();

        let bundle = WarpAccountBundle {
            wg_private_key: BASE64_STD.encode(client_priv),
            wg_peer_public_key: BASE64_STD.encode(resp_pub),
            wg_reserved: expected_reserved.to_vec(),
            ..Default::default()
        };
        let opts = NativeScanOptions {
            protocol: "wg".to_string(),
            custom_targets: vec![wg_addr.to_string(), dead_addr.to_string()],
            max_candidates: 4,
            max_results: 4,
            concurrency: 2,
            per_probe_timeout: Duration::from_millis(200),
            rounds: 2,
            deadline: Instant::now() + Duration::from_secs(5),
            ..NativeScanOptions::default()
        };
        let report = run_native_warp_scan_report_with_bundle(opts, Some(&bundle), false)
            .await
            .unwrap();
        assert_eq!(report.scanned, 2);
        assert_eq!(report.results.len(), 1);
        assert_eq!(report.results[0].endpoint, wg_addr.to_string());
        assert!(!report.used_ephemeral_wg_key);

        let empty_opts = NativeScanOptions {
            protocol: "masque".to_string(),
            ..NativeScanOptions::default()
        };
        assert!(
            run_native_warp_scan(empty_opts, false)
                .await
                .unwrap()
                .is_empty()
        );
    }
}
