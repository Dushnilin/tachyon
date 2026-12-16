//! Native Pure-Rust asynchronous WARP endpoint scanner (AWG31 / WG / MASQUE H3 / MASQUE H2).
//!
//! Performs real WireGuard/AmneziaWG Noise_IKpsk2 handshakes, encrypted QUIC v1 Initial probes,
//! and TLS 1.3 ClientHello probes with bounded concurrency, low-RAM conntrack pacing, two-phase
//! RTT/jitter/loss refinement, and cooperative cancellation.

use std::collections::{HashMap, HashSet};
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

use super::policy::{has_geo_filters, subnet_prefix_24, validate_masque_sni};
use super::probe::{expand_custom_target_entries, format_endpoint, is_low_ram_host};
use super::types::{
    BUILTIN_MASQUE_H2_CIDRS, BUILTIN_MASQUE_H3_IPS, BUILTIN_WG_CIDRS, CandidateEndpoint,
    DEFAULT_AWG_I1, DEFAULT_MASQUE_SNI, ResolvedWarpAutoAwgProfile, ScanControl,
    WARP_AUTO_AWG20_JC, WARP_AUTO_AWG20_JMAX, WARP_AUTO_AWG20_JMIN, WARP_AUTO_AWG31_JC,
    WARP_AUTO_AWG31_JMAX, WARP_AUTO_AWG31_JMIN, WarpAutoProtocol, is_awg_protocol,
    is_masque_protocol, is_wg_family_protocol, opt_trimmed, resolve_effective_masque_sni,
};
use super::wg_noise::{
    build_awg_junk_packets, build_quic_initial_probe, build_tls13_client_hello,
    build_wg_handshake_initiation, is_valid_quic_response, is_valid_tls_server_hello,
    parse_awg_cps_packet, verify_wg_handshake_response,
};

/// Default Cloudflare WARP public key used when an account bundle is not supplied.
const DEFAULT_CLOUDFLARE_WARP_PEER_PUB_B64: &str = "bmXOC+F1FxEMF9dyiK2H5/1SUtzH0JuVo51h2wPfgyo=";

pub(crate) const NATIVE_WG_PRIMARY_PORTS: &[u16] = &[2408, 500, 1701, 4500];
pub(crate) const NATIVE_WG_EXTENDED_PORTS: &[u16] = &[
    854, 859, 864, 878, 880, 890, 891, 894, 903, 908, 928, 934, 939, 942, 943, 945, 946, 955, 968,
    987, 988, 1002, 1010, 1014, 1018, 1070, 1074, 1180, 1387, 1843, 2371, 2506, 3138, 3476, 3581,
    3854, 4177, 4198, 4233, 5279, 5956, 7103, 7152, 7156, 7281, 7559, 8319, 8742, 8854, 8886,
];
pub(crate) const MASQUE_FALLBACK_SNIS: &[&str] = &[
    "www.apple.com",
    "www.google.com",
    "www.microsoft.com",
    "cdn.jsdelivr.net",
];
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
    /// Optional custom Noise H1/H2/S1/S2 and junk/CPS overrides for AWG probes.
    pub h1_type: u32,
    pub h2_type: u32,
    pub s1_pad: usize,
    pub s2_pad: usize,
    pub jc: Option<usize>,
    pub jmin: Option<usize>,
    pub jmax: Option<usize>,
    pub extra_cps_packets: Vec<String>,
    /// Preserve both fast (<30ms) and remote (>=30ms) RTT bands across geo-filtered scans.
    pub diversify_rtt: bool,
    /// Spread top results across distinct UDP ports and /24 subnets.
    pub diversify_ports: bool,
    /// Pre-discovered WG/AWG open ports (skips Phase-0 port probe when non-empty).
    pub preferred_wg_ports: Vec<u16>,
    /// Endpoints already tried in an earlier wave (excluded from target generation).
    pub exclude_endpoints: HashSet<String>,
}

impl Default for NativeScanOptions {
    fn default() -> Self {
        let low_ram = is_low_ram_host();
        Self {
            protocol: "awg31".to_string(),
            sni: DEFAULT_MASQUE_SNI.to_string(),
            i1: DEFAULT_AWG_I1.to_string(),
            custom_targets: Vec::new(),
            max_candidates: if low_ram { 32 } else { 44 },
            max_results: 10,
            concurrency: if low_ram { 8 } else { 12 },
            per_probe_timeout: Duration::from_millis(900),
            rounds: 2,
            deadline: Instant::now() + Duration::from_secs(25),
            h1_type: 1,
            h2_type: 2,
            s1_pad: 0,
            s2_pad: 0,
            jc: None,
            jmin: None,
            jmax: None,
            extra_cps_packets: Vec::new(),
            diversify_rtt: false,
            diversify_ports: false,
            preferred_wg_ports: Vec::new(),
            exclude_endpoints: HashSet::new(),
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub discovered_wg_ports: Vec<u16>,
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

fn build_builtin_pool_for_protocol(
    proto_norm: &str,
    sni: &str,
    wg_ports: &[u16],
) -> Vec<CandidateEndpoint> {
    let mut rng = rand::thread_rng();
    let mut pool = Vec::new();
    let mut push = |host: String, port: u16| {
        let ep = format_endpoint(&host, port);
        pool.push(CandidateEndpoint {
            protocol: proto_norm.to_string(),
            endpoint: ep,
            host,
            port,
            sni: if is_masque_protocol(proto_norm) {
                sni.to_string()
            } else {
                String::new()
            },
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
            // Cycle evenly across all discovered open ports (or primary defaults) and all WARP /24s
            // so even small candidate caps cover every /24 range and every open port.
            let ports_src: &[u16] = if wg_ports.is_empty() {
                NATIVE_WG_PRIMARY_PORTS
            } else {
                wg_ports
            };
            let mut port_order: Vec<u16> = ports_src.to_vec();
            port_order.shuffle(&mut rng);
            for round in 0..4 {
                let mut cidrs: Vec<&str> = BUILTIN_WG_CIDRS.to_vec();
                cidrs.shuffle(&mut rng);
                for (cidr_idx, &cidr) in cidrs.iter().enumerate() {
                    if let Some((net_s, _)) = cidr.split_once('/')
                        && let Ok(IpAddr::V4(v4)) = net_s.parse::<IpAddr>()
                    {
                        let o = v4.octets();
                        let host_octet: u8 = (rand::random::<u8>() % 240).saturating_add(1);
                        let ip = format!("{}.{}.{}.{}", o[0], o[1], o[2], host_octet);
                        let port = port_order[(round + cidr_idx) % port_order.len()];
                        push(ip, port);
                    }
                }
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
    collect_native_scan_targets_with_wg_ports(
        opts,
        &protos,
        include_builtin_pool,
        &opts.preferred_wg_ports,
    )
}

fn collect_native_scan_targets_with_wg_ports(
    opts: &NativeScanOptions,
    protos: &[&str],
    include_builtin_pool: bool,
    wg_ports: &[u16],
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
        if opts.exclude_endpoints.contains(&cand.endpoint) {
            return out.len() < max_candidates;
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
                sni: if is_masque_protocol(proto_norm) {
                    sni.clone()
                } else {
                    String::new()
                },
            }) {
                return out;
            }
        }
    }

    if include_builtin_pool && out.len() < max_candidates {
        let mut pools: Vec<std::collections::VecDeque<CandidateEndpoint>> = protos
            .iter()
            .map(|p| build_builtin_pool_for_protocol(p, &sni, wg_ports).into())
            .collect();
        while out.len() < max_candidates {
            let mut progressed = false;
            for pool in &mut pools {
                while let Some(cand) = pool.pop_front() {
                    if opts.exclude_endpoints.contains(&cand.endpoint) {
                        continue;
                    }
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
        for extra_spec in &opts.extra_cps_packets {
            let extra = parse_awg_cps_packet(extra_spec);
            if !extra.is_empty() {
                let _ = sock.send(&extra).await;
            }
        }
        let jc = opts.jc.unwrap_or(usize::from(WARP_AUTO_AWG31_JC));
        let jmin = opts.jmin.unwrap_or(usize::from(WARP_AUTO_AWG31_JMIN));
        let jmax = opts
            .jmax
            .unwrap_or(usize::from(WARP_AUTO_AWG31_JMAX))
            .max(jmin);
        for junk in build_awg_junk_packets(jc, jmin, jmax) {
            let _ = sock.send(&junk).await;
        }
    } else if proto == "awg20" {
        let jc = opts.jc.unwrap_or(usize::from(WARP_AUTO_AWG20_JC));
        let jmin = opts.jmin.unwrap_or(usize::from(WARP_AUTO_AWG20_JMIN));
        let jmax = opts
            .jmax
            .unwrap_or(usize::from(WARP_AUTO_AWG20_JMAX))
            .max(jmin);
        for junk in build_awg_junk_packets(jc, jmin, jmax) {
            let _ = sock.send(&junk).await;
        }
    }

    let (eff_h1, eff_h2, eff_s1, eff_s2) = if is_awg_protocol(proto) {
        (opts.h1_type, opts.h2_type, opts.s1_pad, opts.s2_pad)
    } else {
        (1, 2, 0, 0)
    };
    let eff_reserved = if proto == "wg" || eff_h1 == 0 || eff_h1 == 1 {
        keys.wg_reserved
    } else {
        [0u8; 3]
    };

    let sender_idx = rand::random::<u32>().max(1);
    let (init_pkt, state) = build_wg_handshake_initiation(
        &keys.client_priv,
        &keys.peer_pub,
        sender_idx,
        eff_h1,
        eff_s1,
        eff_reserved,
    );

    let start = Instant::now();
    sock.send(&init_pkt).await.ok()?;

    let recv_deadline = start + opts.per_probe_timeout;
    let mut recv_buf = [0u8; 2048];
    for _ in 0..8 {
        let rem = recv_deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            break;
        }
        let n = match tokio::time::timeout(rem, sock.recv(&mut recv_buf)).await {
            Ok(Ok(len)) => len,
            _ => break,
        };
        if verify_wg_handshake_response(&recv_buf[..n], &state, eff_h2, eff_s2) {
            return Some(start.elapsed().as_millis().min(u32::MAX as u128) as u32);
        }
    }
    None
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

async fn probe_candidate_phase1(
    cand: &CandidateEndpoint,
    keys: &ProbeAuthKeys,
    opts: &NativeScanOptions,
    ctrl: Option<&Arc<ScanControl>>,
) -> Option<u32> {
    if let Some(rtt) = probe_candidate_once(cand, keys, opts).await {
        return Some(rtt);
    }
    if is_wg_family_protocol(&cand.protocol)
        && Instant::now() + opts.per_probe_timeout < opts.deadline
        && !ctrl.is_some_and(|c| c.is_cancelled())
        && !sleep_or_cancel(Duration::from_millis(20), ctrl).await
    {
        return probe_candidate_once(cand, keys, opts).await;
    }
    None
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

fn pick_phase0_anchor_ips() -> Vec<IpAddr> {
    let mut rng = rand::thread_rng();
    let mut anchors = Vec::with_capacity(3);
    let mut pick_from = |cidrs: &[&str]| {
        if let Some(cidr) = cidrs.choose(&mut rng)
            && let Some((net_s, _)) = cidr.split_once('/')
            && let Ok(IpAddr::V4(v4)) = net_s.parse::<IpAddr>()
        {
            let o = v4.octets();
            let host_octet: u8 = (rand::random::<u8>() % 240).saturating_add(1);
            anchors.push(IpAddr::V4(Ipv4Addr::new(o[0], o[1], o[2], host_octet)));
        }
    };
    pick_from(&[
        "188.114.96.0/24",
        "188.114.97.0/24",
        "188.114.98.0/24",
        "188.114.99.0/24",
    ]);
    pick_from(&["162.159.192.0/24", "162.159.195.0/24"]);
    pick_from(&[
        "8.6.112.0/24",
        "8.34.70.0/24",
        "8.35.211.0/24",
        "8.39.204.0/24",
        "8.47.69.0/24",
    ]);
    if anchors.is_empty() {
        anchors.push(IpAddr::V4(Ipv4Addr::new(162, 159, 192, 1)));
    }
    anchors
}

#[allow(clippy::too_many_arguments)]
async fn probe_port_pair_batch(
    addrs: Vec<SocketAddr>,
    proto: &str,
    keys: &Arc<ProbeAuthKeys>,
    opts: &NativeScanOptions,
    concurrency: usize,
    pacing: Duration,
    ctrl: Option<&Arc<ScanControl>>,
    deadline: Instant,
) -> Vec<(SocketAddr, u32)> {
    if addrs.is_empty() {
        return Vec::new();
    }
    let sem = Arc::new(Semaphore::new(concurrency.clamp(1, 16)));
    let opts_arc = Arc::new(opts.clone());
    let mut handles = Vec::with_capacity(addrs.len());
    for (idx, addr) in addrs.into_iter().enumerate() {
        if Instant::now() >= deadline || ctrl.is_some_and(|c| c.is_cancelled()) {
            break;
        }
        let Ok(permit) = Arc::clone(&sem).acquire_owned().await else {
            break;
        };
        if idx > 0 && sleep_or_cancel(pacing, ctrl).await {
            drop(permit);
            break;
        }
        let keys_c = Arc::clone(keys);
        let opts_c = Arc::clone(&opts_arc);
        let proto_s = proto.to_string();
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            if Instant::now() >= deadline {
                return None;
            }
            probe_single_udp_wg(addr, &proto_s, &keys_c, &opts_c)
                .await
                .map(|rtt_ms| (addr, rtt_ms))
        }));
    }
    let mut found = Vec::new();
    for h in handles {
        if let Ok(Some(hit)) = h.await {
            found.push(hit);
        }
    }
    found
}

type Phase0DiscoveryResult = (Vec<u16>, Vec<(CandidateEndpoint, u32)>);

/// Phase-0 polite port discovery: tests the 4 primary WARP ports against 3 anchor IPs first,
/// then probes shuffled extended WARP ports in small batches (8 ports/wave) only if < 3 open
/// ports were found, stopping immediately once 4 open ports are confirmed.
/// Returns both discovered open ports and every verified `(CandidateEndpoint, rtt_ms)` hit.
#[allow(clippy::too_many_arguments)]
async fn discover_open_wg_ports_with_lists(
    primary_ports: &[u16],
    extended_ports: &[u16],
    anchors: &[IpAddr],
    proto: &str,
    keys: &Arc<ProbeAuthKeys>,
    opts: &NativeScanOptions,
    ctrl: Option<&Arc<ScanControl>>,
    p0_deadline: Instant,
) -> Phase0DiscoveryResult {
    if anchors.is_empty() || Instant::now() >= p0_deadline || ctrl.is_some_and(|c| c.is_cancelled())
    {
        return (Vec::new(), Vec::new());
    }
    let eff_sni = if opts.sni.trim().is_empty() {
        DEFAULT_MASQUE_SNI.to_string()
    } else {
        opts.sni.trim().to_string()
    };
    let mut open_ports = Vec::new();
    let mut phase0_hits = Vec::new();
    let mut seen_eps = HashSet::new();
    let mut record_hit = |ports_out: &mut Vec<u16>, addr: SocketAddr, rtt_ms: u32| {
        let port = addr.port();
        if !ports_out.contains(&port) {
            ports_out.push(port);
        }
        let host = addr.ip().to_string();
        let ep = format_endpoint(&host, port);
        if !opts.exclude_endpoints.contains(&ep) && seen_eps.insert(ep.clone()) {
            phase0_hits.push((
                CandidateEndpoint {
                    protocol: proto.to_string(),
                    endpoint: ep,
                    host,
                    port,
                    sni: eff_sni.clone(),
                },
                rtt_ms,
            ));
        }
    };

    let mut primary_addrs = Vec::new();
    for &port in primary_ports {
        for &anchor in anchors {
            primary_addrs.push(SocketAddr::new(anchor, port));
        }
    }
    for (addr, rtt_ms) in probe_port_pair_batch(
        primary_addrs,
        proto,
        keys,
        opts,
        6,
        Duration::from_millis(20),
        ctrl,
        p0_deadline,
    )
    .await
    {
        record_hit(&mut open_ports, addr, rtt_ms);
    }

    if open_ports.len() < 3
        && !extended_ports.is_empty()
        && Instant::now() < p0_deadline
        && !ctrl.is_some_and(|c| c.is_cancelled())
    {
        let mut ext = extended_ports.to_vec();
        ext.shuffle(&mut rand::thread_rng());
        for (wave_idx, chunk) in ext.chunks(8).enumerate() {
            if open_ports.len() >= 4
                || Instant::now() >= p0_deadline
                || ctrl.is_some_and(|c| c.is_cancelled())
            {
                break;
            }
            let addrs: Vec<SocketAddr> = chunk
                .iter()
                .enumerate()
                .map(|(i, &port)| {
                    let anchor = anchors[(wave_idx + i) % anchors.len()];
                    SocketAddr::new(anchor, port)
                })
                .collect();
            for (addr, rtt_ms) in probe_port_pair_batch(
                addrs,
                proto,
                keys,
                opts,
                8,
                Duration::from_millis(25),
                ctrl,
                p0_deadline,
            )
            .await
            {
                record_hit(&mut open_ports, addr, rtt_ms);
            }
        }
    }

    (open_ports, phase0_hits)
}

/// Sequentially probe fallback SNIs for MASQUE (`QUIC`) / MASQUE-H2 (`TLS 1.3`) on primary
/// Cloudflare MASQUE endpoints, stopping immediately on the first responding SNI.
#[allow(clippy::too_many_arguments)]
pub(super) async fn discover_working_masque_sni_for_addrs(
    snis: &[&str],
    quic_addrs: &[SocketAddr],
    tls_addrs: &[SocketAddr],
    proto_spec: &str,
    timeout: Duration,
    ctrl: Option<&Arc<ScanControl>>,
    deadline: Instant,
) -> Option<(&'static str, String)> {
    let parsed = WarpAutoProtocol::parse(proto_spec);
    let try_quic = matches!(parsed, WarpAutoProtocol::Auto | WarpAutoProtocol::Masque);
    let try_tls = matches!(parsed, WarpAutoProtocol::Auto | WarpAutoProtocol::MasqueH2);

    for &sni in snis {
        if Instant::now() >= deadline || ctrl.is_some_and(|c| c.is_cancelled()) {
            break;
        }
        if try_quic {
            for &addr in quic_addrs {
                if Instant::now() >= deadline || ctrl.is_some_and(|c| c.is_cancelled()) {
                    return None;
                }
                if probe_single_udp_quic(addr, sni, timeout).await.is_some() {
                    return Some(("masque", sni.to_string()));
                }
            }
        }
        if try_tls {
            for &addr in tls_addrs {
                if Instant::now() >= deadline || ctrl.is_some_and(|c| c.is_cancelled()) {
                    return None;
                }
                if probe_single_tcp_tls(addr, sni, timeout).await.is_some() {
                    return Some(("masque-h2", sni.to_string()));
                }
            }
        }
    }
    None
}

pub(super) async fn discover_working_masque_sni(
    proto_spec: &str,
    timeout: Duration,
    ctrl: Option<&Arc<ScanControl>>,
    deadline: Instant,
) -> Option<(&'static str, String)> {
    let addrs: Vec<SocketAddr> = BUILTIN_MASQUE_H3_IPS
        .iter()
        .filter_map(|ip_s| {
            ip_s.parse::<IpAddr>()
                .ok()
                .map(|ip| SocketAddr::new(ip, 443))
        })
        .collect();
    discover_working_masque_sni_for_addrs(
        MASQUE_FALLBACK_SNIS,
        &addrs,
        &addrs,
        proto_spec,
        timeout,
        ctrl,
        deadline,
    )
    .await
}

fn select_diverse_phase1_hits(
    mut phase1: Vec<(CandidateEndpoint, u32)>,
    refine_cap: usize,
    diversify_rtt: bool,
    diversify_ports: bool,
) -> Vec<(CandidateEndpoint, u32)> {
    phase1.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.endpoint.cmp(&b.0.endpoint)));
    if phase1.len() <= refine_cap {
        return phase1;
    }

    let mut distinct_protos: Vec<String> = Vec::new();
    for (c, _) in &phase1 {
        if !distinct_protos.contains(&c.protocol) {
            distinct_protos.push(c.protocol.clone());
        }
    }

    if distinct_protos.len() <= 1 && !diversify_rtt && !diversify_ports {
        phase1.truncate(refine_cap);
        return phase1;
    }

    let mut picked = vec![false; phase1.len()];
    let mut selected = Vec::with_capacity(refine_cap);
    let mut port_counts: HashMap<u16, usize> = HashMap::new();
    let mut seen_subnets: HashSet<String> = HashSet::new();

    // Round-robin across protocols while spreading picks across distinct ports, /24 subnets,
    // and (when geo-filtered) alternating <30ms vs >=30ms RTT bands so local colos do not starve EU nodes.
    let mut step = 0usize;
    while selected.len() < refine_cap {
        let mut progressed = false;
        for proto in &distinct_protos {
            if selected.len() >= refine_cap {
                break;
            }
            let want_remote = diversify_rtt && (step % 2 == 1);
            let best_idx = phase1
                .iter()
                .enumerate()
                .filter(|(idx, (cand, _))| !picked[*idx] && cand.protocol == *proto)
                .min_by_key(|(idx, (cand, rtt))| {
                    let rtt_band_mismatch = if diversify_rtt {
                        let is_remote = *rtt >= 30;
                        u8::from(is_remote != want_remote)
                    } else {
                        0
                    };
                    let port_used = if diversify_ports {
                        port_counts.get(&cand.port).copied().unwrap_or(0)
                    } else {
                        0
                    };
                    let subnet_seen =
                        u8::from(seen_subnets.contains(&subnet_prefix_24(&cand.host)));
                    (rtt_band_mismatch, port_used, subnet_seen, *rtt, *idx)
                })
                .map(|(idx, _)| idx);

            if let Some(idx) = best_idx {
                picked[idx] = true;
                let (cand, ms) = phase1[idx].clone();
                *port_counts.entry(cand.port).or_insert(0) += 1;
                seen_subnets.insert(subnet_prefix_24(&cand.host));
                selected.push((cand, ms));
                progressed = true;
            }
        }
        if !progressed {
            break;
        }
        step += 1;
    }

    selected.sort_by_key(|(_, ms)| *ms);
    selected
}

fn order_native_results(
    mut results: Vec<NativeScanResult>,
    diversify_rtt: bool,
    diversify_ports: bool,
    max_results: usize,
) -> Vec<NativeScanResult> {
    let keep = max_results.max(1);
    results.sort_by(|a, b| {
        a.loss_pct
            .total_cmp(&b.loss_pct)
            .then_with(|| a.rtt_ms.cmp(&b.rtt_ms))
            .then_with(|| a.jitter_ms.cmp(&b.jitter_ms))
            .then_with(|| a.endpoint.cmp(&b.endpoint))
    });
    if results.len() <= 1 || (!diversify_rtt && !diversify_ports) {
        results.truncate(keep);
        return results;
    }

    let target = results.len().min(keep);
    let mut picked = vec![false; results.len()];
    let mut ordered = Vec::with_capacity(target);
    let mut port_counts: HashMap<u16, usize> = HashMap::new();
    let mut seen_subnets: HashSet<String> = HashSet::new();

    for step in 0..target {
        let want_remote = diversify_rtt && (step % 2 == 1);
        let Some(best_idx) = results
            .iter()
            .enumerate()
            .filter(|(idx, _)| !picked[*idx])
            .min_by_key(|(idx, r)| {
                let loss_tenths = (r.loss_pct * 10.0).round() as u32;
                let port_used = if diversify_ports {
                    port_counts.get(&r.port).copied().unwrap_or(0)
                } else {
                    0
                };
                let subnet_seen = u8::from(seen_subnets.contains(&subnet_prefix_24(&r.ip)));
                let rtt_band_mismatch = if diversify_rtt {
                    u8::from((r.rtt_ms >= 30) != want_remote)
                } else {
                    0
                };
                (
                    loss_tenths,
                    port_used,
                    rtt_band_mismatch,
                    subnet_seen,
                    r.rtt_ms,
                    r.jitter_ms,
                    *idx,
                )
            })
            .map(|(idx, _)| idx)
        else {
            break;
        };
        picked[best_idx] = true;
        let item = results[best_idx].clone();
        *port_counts.entry(item.port).or_insert(0) += 1;
        seen_subnets.insert(subnet_prefix_24(&item.ip));
        ordered.push(item);
    }

    ordered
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
    let keys = Arc::new(resolve_probe_keys(bundle));
    let probes_wg = protos.iter().any(|p| is_wg_family_protocol(p));
    let used_ephemeral_wg_key = probes_wg && !keys.has_registered_wg_key;

    let mut discovered_wg_ports = opts.preferred_wg_ports.clone();
    let mut phase0_hits: Vec<(CandidateEndpoint, u32)> = Vec::new();
    let mut ran_phase0 = false;
    if discovered_wg_ports.is_empty()
        && include_builtin_pool
        && probes_wg
        && opts.custom_targets.is_empty()
    {
        let remaining = opts.deadline.saturating_duration_since(Instant::now());
        let p0_budget = remaining
            .saturating_sub(Duration::from_secs(3))
            .min(Duration::from_secs(6));
        if p0_budget >= Duration::from_millis(600) {
            ran_phase0 = true;
            let wg_proto = if protos.contains(&"awg31") {
                "awg31"
            } else if protos.contains(&"awg20") {
                "awg20"
            } else {
                "wg"
            };
            let anchors = pick_phase0_anchor_ips();
            let (ports, hits) = discover_open_wg_ports_with_lists(
                NATIVE_WG_PRIMARY_PORTS,
                NATIVE_WG_EXTENDED_PORTS,
                &anchors,
                wg_proto,
                &keys,
                &opts,
                ctrl,
                Instant::now() + p0_budget,
            )
            .await;
            discovered_wg_ports = ports;
            phase0_hits = hits;
            if ctrl.is_some_and(|c| c.is_cancelled()) {
                anyhow::bail!("Сканирование отменено пользователем");
            }
        }
    }

    let mut effective_opts = opts;
    if ran_phase0
        && discovered_wg_ports.is_empty()
        && !protos.iter().any(|p| p.starts_with("masque"))
    {
        // Keep Phase 1 small when Phase 0 found no open UDP WG ports on three distinct blocks.
        effective_opts.max_candidates = effective_opts.max_candidates.min(20);
    }

    let mut phase1: Vec<(CandidateEndpoint, u32)> = phase0_hits;
    let mut seen_phase1: HashSet<String> = phase1
        .iter()
        .map(|(c, _)| format!("{}:{}", c.protocol, c.endpoint))
        .collect();

    let mut targets = collect_native_scan_targets_with_wg_ports(
        &effective_opts,
        &protos,
        include_builtin_pool,
        &discovered_wg_ports,
    );
    targets.retain(|cand| !seen_phase1.contains(&format!("{}:{}", cand.protocol, cand.endpoint)));
    if targets.is_empty() && phase1.is_empty() {
        return Ok(NativeScanReport {
            used_ephemeral_wg_key,
            discovered_wg_ports,
            ..NativeScanReport::default()
        });
    }
    let opts_arc = Arc::new(effective_opts);
    let concurrency = opts_arc.concurrency.clamp(1, 64);
    let sem = Arc::new(Semaphore::new(concurrency));
    let total = targets.len();
    let checked = Arc::new(AtomicUsize::new(0));
    let p1_hits_from_targets = Arc::new(AtomicUsize::new(0));
    let total_found = Arc::new(AtomicUsize::new(phase1.len()));
    let low_ram = is_low_ram_host();
    let pacing = if low_ram {
        Duration::from_millis(25)
    } else {
        Duration::from_millis(15)
    };
    let early_stop_limit = if include_builtin_pool && opts_arc.custom_targets.is_empty() {
        Some(opts_arc.max_results)
    } else {
        None
    };

    if let Some(c) = ctrl {
        c.set_counts(0, total, phase1.len());
    }

    // Phase 1: bounded concurrent discovery pass
    let mut handles = Vec::with_capacity(targets.len());
    for (idx, cand) in targets.into_iter().enumerate() {
        if Instant::now() >= opts_arc.deadline
            || ctrl.is_some_and(|c| c.is_cancelled())
            || early_stop_limit.is_some_and(|limit| total_found.load(Ordering::Relaxed) >= limit)
        {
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
        let p1_hits_c = Arc::clone(&p1_hits_from_targets);
        let total_found_c = Arc::clone(&total_found);
        let ctrl_c = ctrl.cloned();

        handles.push(tokio::spawn(async move {
            let _permit = permit;
            if Instant::now() >= opts_c.deadline
                || ctrl_c.as_ref().is_some_and(|c| c.is_cancelled())
            {
                return None;
            }
            let rtt = probe_candidate_phase1(&cand, &keys_c, &opts_c, ctrl_c.as_ref()).await;
            let c_num = checked_c.fetch_add(1, Ordering::Relaxed) + 1;
            let f_num = if rtt.is_some() {
                p1_hits_c.fetch_add(1, Ordering::Relaxed);
                total_found_c.fetch_add(1, Ordering::Relaxed) + 1
            } else {
                total_found_c.load(Ordering::Relaxed)
            };
            if let Some(ref c) = ctrl_c {
                c.set_counts(c_num.min(total), total, f_num);
            }
            rtt.map(|ms| (cand, ms))
        }));
    }

    for h in handles {
        if let Ok(Some((cand, ms))) = h.await
            && seen_phase1.insert(format!("{}:{}", cand.protocol, cand.endpoint))
        {
            phase1.push((cand, ms));
        }
    }

    if ctrl.is_some_and(|c| c.is_cancelled()) {
        anyhow::bail!("Сканирование отменено пользователем");
    }
    if phase1.is_empty() {
        let scanned = checked.load(Ordering::Relaxed);
        let hits = p1_hits_from_targets.load(Ordering::Relaxed);
        return Ok(NativeScanReport {
            results: Vec::new(),
            scanned,
            total_candidates: total,
            failed: scanned.saturating_sub(hits),
            used_ephemeral_wg_key,
            discovered_wg_ports,
        });
    }

    let refine_cap = opts_arc.max_results.saturating_mul(2).clamp(6, 24);
    let phase1 = select_diverse_phase1_hits(
        phase1,
        refine_cap,
        opts_arc.diversify_rtt,
        opts_arc.diversify_ports,
    );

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
                tokio::time::sleep(Duration::from_millis(30)).await;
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

    let results = order_native_results(
        results,
        opts_arc.diversify_rtt,
        opts_arc.diversify_ports,
        opts_arc.max_results,
    );
    let scanned = checked.load(Ordering::Relaxed);
    let hits = p1_hits_from_targets.load(Ordering::Relaxed);
    Ok(NativeScanReport {
        results,
        scanned,
        total_candidates: total,
        failed: scanned.saturating_sub(hits),
        used_ephemeral_wg_key,
        discovered_wg_ports,
    })
}

pub(super) struct NativeAcceleratorOutcome {
    pub candidates: Vec<CandidateEndpoint>,
    pub discovered_wg_ports: Vec<u16>,
}

fn apply_awg_profile_to_scan_opts(
    src: &OutboundSource,
    awg_proto: &str,
    opts: &mut NativeScanOptions,
) {
    if let Some(prof) = ResolvedWarpAutoAwgProfile::resolve_for_protocol(src, awg_proto) {
        opts.i1 = if prof.is_awg31 {
            prof.i1.clone()
        } else {
            String::new()
        };
        opts.extra_cps_packets = prof.extra_cps_packets();
        opts.jc = Some(usize::from(prof.jc));
        opts.jmin = Some(usize::from(prof.jmin));
        let eff_jmax = prof.jmax.max(prof.jmin);
        opts.jmax = Some(usize::from(eff_jmax));
        opts.s1_pad = usize::from(prof.s1);
        opts.s2_pad = usize::from(prof.s2);
        opts.h1_type = ResolvedWarpAutoAwgProfile::native_h_u32(&prof.h1, 1);
        opts.h2_type = ResolvedWarpAutoAwgProfile::native_h_u32(&prof.h2, 2);
    }
}

/// Convenience wrapper driven by `OutboundSource` + `WarpAccountBundle` for WARP Auto discovery.
pub(super) async fn run_native_warp_accelerator(
    src: &OutboundSource,
    bundle: &WarpAccountBundle,
    ctrl: Option<&Arc<ScanControl>>,
    deadline: Instant,
    max_results: usize,
) -> anyhow::Result<NativeAcceleratorOutcome> {
    let proto_parsed = WarpAutoProtocol::parse(&src.warp_auto_protocol);
    let proto = proto_parsed.as_str();
    let masque_enabled = matches!(
        proto_parsed,
        WarpAutoProtocol::Auto | WarpAutoProtocol::Masque | WarpAutoProtocol::MasqueH2
    );
    let user_sni_opt = if masque_enabled {
        opt_trimmed(src.warp_auto_sni.as_deref())
    } else {
        None
    };
    let user_sni_empty = user_sni_opt.is_none();
    let sni = if let Some(raw_sni) = user_sni_opt {
        validate_masque_sni(raw_sni).map_err(|e| anyhow::anyhow!("{e}"))?
    } else {
        resolve_effective_masque_sni(src)
    };

    let low_ram = is_low_ram_host();
    let is_auto = proto_parsed == WarpAutoProtocol::Auto;
    let has_geo = has_geo_filters(src);
    let max_candidates = if is_auto {
        if low_ram { 40 } else { 52 }
    } else if low_ram {
        32
    } else {
        44
    };
    let mut opts = NativeScanOptions {
        protocol: proto.to_string(),
        sni,
        custom_targets: src.warp_auto_custom_targets.clone(),
        max_candidates,
        max_results: max_results.clamp(4, 24),
        concurrency: if low_ram { 8 } else { 12 },
        per_probe_timeout: Duration::from_millis(850),
        rounds: 2,
        deadline: deadline.min(Instant::now() + Duration::from_secs(25)),
        diversify_rtt: has_geo,
        diversify_ports: true,
        ..NativeScanOptions::default()
    };
    let awg_proto_for_scan = if proto_parsed == WarpAutoProtocol::Awg20 {
        "awg20"
    } else {
        "awg31"
    };
    apply_awg_profile_to_scan_opts(src, awg_proto_for_scan, &mut opts);

    let report = run_native_warp_scan_report_core(opts, Some(bundle), ctrl, true, true).await?;
    let discovered_wg_ports = report.discovered_wg_ports;
    let mut cands = to_candidate_endpoints(&report.results);

    // Lazy MASQUE SNI fallback: when user left SNI empty and default SNI yielded 0 MASQUE hits,
    // test curated public SNIs sequentially and rerun MASQUE discovery on the first working SNI.
    let needs_masque_fallback = user_sni_empty
        && src.warp_auto_custom_targets.is_empty()
        && !bundle.masque_private_key.trim().is_empty()
        && masque_enabled
        && !cands
            .iter()
            .any(|c| c.protocol == "masque" || c.protocol == "masque-h2")
        && Instant::now() + Duration::from_secs(4) < deadline
        && !ctrl.is_some_and(|c| c.is_cancelled());

    if needs_masque_fallback
        && let Some((mq_proto, fallback_sni)) =
            discover_working_masque_sni(proto, Duration::from_millis(850), ctrl, deadline).await
    {
        let mq_opts = NativeScanOptions {
            protocol: mq_proto.to_string(),
            sni: fallback_sni,
            max_candidates: 16,
            max_results: 6,
            concurrency: if low_ram { 6 } else { 10 },
            per_probe_timeout: Duration::from_millis(850),
            rounds: 2,
            deadline: deadline.min(Instant::now() + Duration::from_secs(8)),
            diversify_ports: true,
            ..NativeScanOptions::default()
        };
        if let Ok(mq_hits) = run_native_warp_scan_inner(mq_opts, Some(bundle), ctrl, true).await {
            cands.extend(to_candidate_endpoints(&mq_hits));
        }
    }

    Ok(NativeAcceleratorOutcome {
        candidates: cands,
        discovered_wg_ports,
    })
}

/// Follow-up polite discovery wave reusing Phase-0 `preferred_wg_ports` and excluding tried endpoints.
#[allow(clippy::too_many_arguments)]
pub(super) async fn run_native_warp_accelerator_wave(
    src: &OutboundSource,
    bundle: &WarpAccountBundle,
    ctrl: Option<&Arc<ScanControl>>,
    deadline: Instant,
    wg_proto: &str,
    preferred_wg_ports: &[u16],
    exclude_endpoints: &HashSet<String>,
) -> anyhow::Result<Vec<CandidateEndpoint>> {
    let low_ram = is_low_ram_host();
    let mut opts = NativeScanOptions {
        protocol: wg_proto.to_string(),
        max_candidates: 16,
        max_results: 6,
        concurrency: if low_ram { 6 } else { 8 },
        per_probe_timeout: Duration::from_millis(850),
        rounds: 2,
        deadline: deadline.min(Instant::now() + Duration::from_secs(10)),
        diversify_rtt: has_geo_filters(src),
        diversify_ports: true,
        preferred_wg_ports: preferred_wg_ports.to_vec(),
        exclude_endpoints: exclude_endpoints.clone(),
        ..NativeScanOptions::default()
    };
    apply_awg_profile_to_scan_opts(src, wg_proto, &mut opts);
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

    /// Build a Noise_IKpsk2 / WireGuard 12-byte AEAD nonce (`0u32 || counter_le`).
    /// Handshake messages use counter = 0 with freshly derived single-use KDF keys.
    fn wireguard_handshake_nonce(counter: u64) -> [u8; 12] {
        let encoded = u128::from(counter) << 32;
        encoded.to_le_bytes()[..12]
            .try_into()
            .expect("12-byte Noise nonce")
    }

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
                let hs_nonce = wireguard_handshake_nonce(0);
                let Some(s_i) = chacha20_poly1305_open(&k1, &hs_nonce, &h, &body[40..88]) else {
                    continue;
                };
                h = blake2s_hash_two(&h, &body[40..88]);
                let s_i_arr: [u8; 32] = s_i.try_into().unwrap();
                let s_i_pub = PublicKey::from(s_i_arr);
                let ss = resp_secret.diffie_hellman(&s_i_pub);
                let (next_ck, k2) = wg_kdf2(&ck, ss.as_bytes());
                ck = next_ck;
                if chacha20_poly1305_open(&k2, &hs_nonce, &h, &body[88..116]).is_none() {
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
                let enc_nothing = chacha20_poly1305_seal(&k3, &hs_nonce, &h, &[]);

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
                let hs_nonce = wireguard_handshake_nonce(0);
                let Some(s_i) = chacha20_poly1305_open(&k1, &hs_nonce, &h, &body[40..88]) else {
                    continue;
                };
                h = blake2s_hash_two(&h, &body[40..88]);
                let s_i_arr: [u8; 32] = s_i.try_into().unwrap();
                let s_i_pub = PublicKey::from(s_i_arr);
                let ss = resp_secret.diffie_hellman(&s_i_pub);
                let (next_ck, k2) = wg_kdf2(&ck, ss.as_bytes());
                ck = next_ck;
                if chacha20_poly1305_open(&k2, &hs_nonce, &h, &body[88..116]).is_none() {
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
                let enc_nothing = chacha20_poly1305_seal(&k3, &hs_nonce, &h, &[]);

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

    #[tokio::test]
    async fn phase0_discovers_extended_wg_port_and_awg31_sends_jc16_burst() {
        let resp_priv = [0x51u8; 32];
        let resp_pub = PublicKey::from(&StaticSecret::from(resp_priv)).to_bytes();
        let client_priv = [0x35u8; 32];
        let observed_total_pkts = Arc::new(AtomicUsize::new(0));
        let observed_ref = Arc::clone(&observed_total_pkts);

        let good_addr = spawn_mock_wg_udp_endpoint(resp_priv, Duration::ZERO, 1, 0, 2, 0).await;
        let dead_sock1 = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let dead_sock2 = UdpSocket::bind("127.0.0.1:0").await.unwrap();

        // Also spin up a counting socket that records total packets of one awg31 probe (1 I1 + 16 junk + 1 WG init = 18).
        let burst_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let burst_addr = burst_sock.local_addr().unwrap();
        tokio::spawn(async move {
            let mut buf = [0u8; 2048];
            while let Ok((_, _)) = burst_sock.recv_from(&mut buf).await {
                observed_ref.fetch_add(1, Ordering::Relaxed);
            }
        });

        let bundle = WarpAccountBundle {
            wg_private_key: BASE64_STD.encode(client_priv),
            wg_peer_public_key: BASE64_STD.encode(resp_pub),
            ..Default::default()
        };
        let keys = Arc::new(resolve_probe_keys(Some(&bundle)));
        let opts = NativeScanOptions {
            protocol: "awg31".to_string(),
            per_probe_timeout: Duration::from_millis(250),
            deadline: Instant::now() + Duration::from_secs(5),
            ..NativeScanOptions::default()
        };

        let _ = probe_single_udp_wg(burst_addr, "awg31", &keys, &opts).await;
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert_eq!(
            observed_total_pkts.load(Ordering::Relaxed),
            18,
            "awg31 probe must send 1 I1 + 16 junk (jc=16) + 1 WG init = 18 packets"
        );

        let (discovered, discovered_hits) = discover_open_wg_ports_with_lists(
            &[dead_sock1.local_addr().unwrap().port()],
            &[dead_sock2.local_addr().unwrap().port(), good_addr.port()],
            &[IpAddr::V4(Ipv4Addr::LOCALHOST)],
            "awg31",
            &keys,
            &opts,
            None,
            Instant::now() + Duration::from_secs(4),
        )
        .await;
        assert_eq!(discovered, vec![good_addr.port()]);
        assert_eq!(discovered_hits.len(), 1);
        assert_eq!(discovered_hits[0].0.endpoint, good_addr.to_string());
    }

    #[test]
    fn diversify_phase1_and_final_results_keep_remote_rtt_and_distinct_ports() {
        let mk = |ip: &str, port: u16, ms: u32| -> (CandidateEndpoint, u32) {
            (
                CandidateEndpoint {
                    protocol: "awg31".to_string(),
                    endpoint: format!("{ip}:{port}"),
                    host: ip.to_string(),
                    port,
                    sni: String::new(),
                },
                ms,
            )
        };
        // Simulate 10 fast local (DME 11..18ms on :500) + 4 remote EU (FRA 42..48ms on :1701/:945)
        let p1 = vec![
            mk("188.114.96.1", 500, 11),
            mk("188.114.96.2", 500, 12),
            mk("188.114.97.1", 500, 13),
            mk("188.114.97.2", 500, 14),
            mk("188.114.98.1", 500, 15),
            mk("188.114.98.2", 500, 16),
            mk("188.114.99.1", 500, 17),
            mk("188.114.99.2", 500, 18),
            mk("162.159.192.10", 1701, 42),
            mk("162.159.195.20", 945, 45),
            mk("8.35.211.30", 4233, 48),
        ];
        let picked = select_diverse_phase1_hits(p1, 6, true, true);
        assert_eq!(picked.len(), 6);
        assert!(picked.iter().any(|(_, ms)| *ms >= 30));
        assert!(picked.iter().any(|(c, _)| c.port == 1701));
        assert!(picked.iter().any(|(c, _)| c.port == 945));

        let final_in: Vec<NativeScanResult> = picked
            .into_iter()
            .map(|(c, ms)| NativeScanResult {
                endpoint: c.endpoint,
                ip: c.host,
                port: c.port,
                protocol: c.protocol,
                sni: c.sni,
                rtt_ms: ms,
                jitter_ms: 1,
                loss_pct: 0.0,
                verified_handshake: true,
                torn: false,
            })
            .collect();
        let ordered = order_native_results(final_in, true, true, 4);
        assert!(ordered.iter().any(|r| r.rtt_ms >= 30));
        let unique_ports: HashSet<u16> = ordered.iter().take(3).map(|r| r.port).collect();
        assert_eq!(unique_ports.len(), 3);
    }

    #[tokio::test]
    async fn discover_working_masque_sni_falls_back_when_default_blocked() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tls_addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut buf = [0u8; 2048];
                let Ok(n) = stream.read(&mut buf).await else {
                    continue;
                };
                let slice = &buf[..n];
                // Only respond with ServerHello when fallback SNI is "www.google.com"
                if slice.windows(14).any(|w| w == b"www.google.com") {
                    let mut sh = vec![0u8; 44];
                    sh[0] = 0x16;
                    sh[5] = 0x02;
                    let _ = stream.write_all(&sh).await;
                }
            }
        });

        let found = discover_working_masque_sni_for_addrs(
            &["www.apple.com", "www.google.com"],
            &[],
            &[tls_addr],
            "masque-h2",
            Duration::from_millis(250),
            None,
            Instant::now() + Duration::from_secs(3),
        )
        .await;
        assert_eq!(found, Some(("masque-h2", "www.google.com".to_string())));
    }

    #[tokio::test]
    async fn probe_single_udp_wg_ignores_stray_datagram_before_type2() {
        let resp_priv = [0x61u8; 32];
        let resp_secret = StaticSecret::from(resp_priv);
        let resp_pub = PublicKey::from(&resp_secret).to_bytes();
        let client_priv = [0x41u8; 32];

        let sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let addr = sock.local_addr().unwrap();
        tokio::spawn(async move {
            let mut buf = [0u8; 2048];
            for _ in 0..64 {
                let Ok((n, src)) = sock.recv_from(&mut buf).await else {
                    break;
                };
                if n != 148 || buf[0] != 1 {
                    continue;
                }
                let body = &buf[..n];
                let mac1_key = blake2s_hash_two(b"mac1----", &resp_pub);
                let mut check_body = body[..116].to_vec();
                check_body[1..4].copy_from_slice(&[0, 0, 0]);
                if blake2s_mac128(&mac1_key, &check_body) != body[116..132] {
                    continue;
                }
                let peer_sender_idx = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
                let mut ck = blake2s_256(b"Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s");
                let mut h = blake2s_hash_two(&ck, b"WireGuard v1 zx2c4 Jason@zx2c4.com");
                h = blake2s_hash_two(&h, &resp_pub);
                let e_i: [u8; 32] = body[8..40].try_into().unwrap();
                let e_i_pub = PublicKey::from(e_i);
                h = blake2s_hash_two(&h, &e_i);
                ck = wg_kdf1(&ck, &e_i);
                let (next_ck, k1) = wg_kdf2(&ck, resp_secret.diffie_hellman(&e_i_pub).as_bytes());
                ck = next_ck;
                let hs_nonce = wireguard_handshake_nonce(0);
                let Some(s_i) = chacha20_poly1305_open(&k1, &hs_nonce, &h, &body[40..88]) else {
                    continue;
                };
                h = blake2s_hash_two(&h, &body[40..88]);
                let s_i_arr: [u8; 32] = s_i.try_into().unwrap();
                let s_i_pub = PublicKey::from(s_i_arr);
                let (next_ck, k2) = wg_kdf2(&ck, resp_secret.diffie_hellman(&s_i_pub).as_bytes());
                ck = next_ck;
                if chacha20_poly1305_open(&k2, &hs_nonce, &h, &body[88..116]).is_none() {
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
                let enc_nothing = chacha20_poly1305_seal(&k3, &hs_nonce, &h, &[]);

                // Send 16-byte stray datagram first (simulating middlebox/CF stray packet)
                let _ = sock.send_to(&[0xAAu8; 16], src).await;
                let mut type2 = Vec::with_capacity(92);
                // Stamp non-zero Cloudflare reserved[1..4] on Type-2 response
                type2.extend_from_slice(&[2, 0x01, 0x02, 0x03]);
                type2.extend_from_slice(&0x1122_3344u32.to_le_bytes());
                type2.extend_from_slice(&peer_sender_idx.to_le_bytes());
                type2.extend_from_slice(re_pub.as_bytes());
                type2.extend_from_slice(&enc_nothing);
                let mac1 = blake2s_mac128(&blake2s_hash_two(b"mac1----", &s_i_arr), &type2);
                type2.extend_from_slice(&mac1);
                type2.extend_from_slice(&[0u8; 16]);
                let _ = sock.send_to(&type2, src).await;
                break;
            }
        });

        let bundle = WarpAccountBundle {
            wg_private_key: BASE64_STD.encode(client_priv),
            wg_peer_public_key: BASE64_STD.encode(resp_pub),
            wg_reserved: vec![0x11, 0x22, 0x33],
            ..Default::default()
        };
        let keys = resolve_probe_keys(Some(&bundle));
        let opts = NativeScanOptions {
            protocol: "awg31".to_string(),
            per_probe_timeout: Duration::from_millis(800),
            deadline: Instant::now() + Duration::from_secs(3),
            ..NativeScanOptions::default()
        };

        let rtt = probe_single_udp_wg(addr, "awg31", &keys, &opts).await;
        assert!(
            rtt.is_some(),
            "probe_single_udp_wg must skip leading stray datagrams and accept valid Type-2 response"
        );
    }

    #[tokio::test]
    async fn probe_candidate_phase1_retries_fresh_socket_on_first_miss() {
        let resp_priv = [0x71u8; 32];
        let resp_secret = StaticSecret::from(resp_priv);
        let resp_pub = PublicKey::from(&resp_secret).to_bytes();
        let client_priv = [0x31u8; 32];

        let sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let addr = sock.local_addr().unwrap();
        tokio::spawn(async move {
            let mut buf = [0u8; 2048];
            let mut first_src: Option<SocketAddr> = None;
            for _ in 0..128 {
                let Ok((n, src)) = sock.recv_from(&mut buf).await else {
                    break;
                };
                if first_src.is_none() {
                    first_src = Some(src);
                    continue;
                }
                if first_src == Some(src) {
                    continue;
                }
                if n != 148 || buf[0] != 1 {
                    continue;
                }
                let body = &buf[..n];
                let peer_sender_idx = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
                let mut ck = blake2s_256(b"Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s");
                let mut h = blake2s_hash_two(&ck, b"WireGuard v1 zx2c4 Jason@zx2c4.com");
                h = blake2s_hash_two(&h, &resp_pub);
                let e_i: [u8; 32] = body[8..40].try_into().unwrap();
                let e_i_pub = PublicKey::from(e_i);
                h = blake2s_hash_two(&h, &e_i);
                ck = wg_kdf1(&ck, &e_i);
                let (next_ck, k1) = wg_kdf2(&ck, resp_secret.diffie_hellman(&e_i_pub).as_bytes());
                ck = next_ck;
                let hs_nonce = wireguard_handshake_nonce(0);
                let Some(s_i) = chacha20_poly1305_open(&k1, &hs_nonce, &h, &body[40..88]) else {
                    continue;
                };
                h = blake2s_hash_two(&h, &body[40..88]);
                let s_i_arr: [u8; 32] = s_i.try_into().unwrap();
                let s_i_pub = PublicKey::from(s_i_arr);
                let (next_ck, k2) = wg_kdf2(&ck, resp_secret.diffie_hellman(&s_i_pub).as_bytes());
                ck = next_ck;
                if chacha20_poly1305_open(&k2, &hs_nonce, &h, &body[88..116]).is_none() {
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
                let enc_nothing = chacha20_poly1305_seal(&k3, &hs_nonce, &h, &[]);

                let mut type2 = Vec::with_capacity(92);
                type2.extend_from_slice(&2u32.to_le_bytes());
                type2.extend_from_slice(&0x2233_4455u32.to_le_bytes());
                type2.extend_from_slice(&peer_sender_idx.to_le_bytes());
                type2.extend_from_slice(re_pub.as_bytes());
                type2.extend_from_slice(&enc_nothing);
                let mac1 = blake2s_mac128(&blake2s_hash_two(b"mac1----", &s_i_arr), &type2);
                type2.extend_from_slice(&mac1);
                type2.extend_from_slice(&[0u8; 16]);
                let _ = sock.send_to(&type2, src).await;
                break;
            }
        });

        let bundle = WarpAccountBundle {
            wg_private_key: BASE64_STD.encode(client_priv),
            wg_peer_public_key: BASE64_STD.encode(resp_pub),
            ..Default::default()
        };
        let keys = resolve_probe_keys(Some(&bundle));
        let cand = CandidateEndpoint {
            protocol: "awg31".to_string(),
            endpoint: addr.to_string(),
            host: addr.ip().to_string(),
            port: addr.port(),
            sni: DEFAULT_MASQUE_SNI.to_string(),
        };
        let opts = NativeScanOptions {
            protocol: "awg31".to_string(),
            per_probe_timeout: Duration::from_millis(250),
            deadline: Instant::now() + Duration::from_secs(3),
            ..NativeScanOptions::default()
        };

        let rtt = probe_candidate_phase1(&cand, &keys, &opts, None).await;
        assert!(
            rtt.is_some(),
            "probe_candidate_phase1 must bind a fresh socket and retry once after first-socket miss"
        );
    }

    #[tokio::test]
    async fn awg20_and_custom_awg_overrides_drive_probe_packets_and_reserved_handling() {
        let resp_priv = [0x61u8; 32];
        let resp_pub = PublicKey::from(&StaticSecret::from(resp_priv)).to_bytes();
        let client_priv = [0x41u8; 32];
        let bundle = WarpAccountBundle {
            wg_private_key: BASE64_STD.encode(client_priv),
            wg_peer_public_key: BASE64_STD.encode(resp_pub),
            wg_reserved: vec![7, 8, 9],
            ..Default::default()
        };
        let keys = Arc::new(resolve_probe_keys(Some(&bundle)));

        let count_packets = |proto: &'static str, opts: NativeScanOptions| {
            let keys_c = Arc::clone(&keys);
            async move {
                let count = Arc::new(AtomicUsize::new(0));
                let count_c = Arc::clone(&count);
                let sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
                let addr = sock.local_addr().unwrap();
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    while let Ok((_, _)) = sock.recv_from(&mut buf).await {
                        count_c.fetch_add(1, Ordering::Relaxed);
                    }
                });
                let _ = probe_single_udp_wg(addr, proto, &keys_c, &opts).await;
                tokio::time::sleep(Duration::from_millis(25)).await;
                count.load(Ordering::Relaxed)
            }
        };

        // 1. Default awg20 sends 4 junk + 1 WG initiation = 5 packets (no I1).
        let opts_20_def = NativeScanOptions {
            protocol: "awg20".to_string(),
            per_probe_timeout: Duration::from_millis(80),
            deadline: Instant::now() + Duration::from_secs(2),
            ..NativeScanOptions::default()
        };
        assert_eq!(count_packets("awg20", opts_20_def).await, 5);

        // 2. Custom jc=2 override in awg20 sends 2 junk + 1 WG initiation = 3 packets.
        let opts_20_custom = NativeScanOptions {
            protocol: "awg20".to_string(),
            jc: Some(2),
            jmin: Some(20),
            jmax: Some(30),
            per_probe_timeout: Duration::from_millis(80),
            deadline: Instant::now() + Duration::from_secs(2),
            ..NativeScanOptions::default()
        };
        assert_eq!(count_packets("awg20", opts_20_custom).await, 3);

        // 3. awg31 with extra_cps_packets sends I1 (1) + extra (2) + jc (16) + init (1) = 20 packets.
        let opts_31_cps = NativeScanOptions {
            protocol: "awg31".to_string(),
            extra_cps_packets: vec!["<r 4>".to_string(), "<b 0x1122>".to_string()],
            per_probe_timeout: Duration::from_millis(80),
            deadline: Instant::now() + Duration::from_secs(2),
            ..NativeScanOptions::default()
        };
        assert_eq!(count_packets("awg31", opts_31_cps).await, 20);

        // 4. Custom H1/H2/S1/S2 AWG 2.0 handshake completes and strips reserved when h1 != 1,
        // while plain "wg" ignores AWG options and performs standard handshake.
        let awg20_addr =
            spawn_mock_wg_udp_endpoint(resp_priv, Duration::ZERO, 77, 12, 88, 16).await;
        let opts_h = NativeScanOptions {
            protocol: "awg20".to_string(),
            jc: Some(2),
            jmin: Some(16),
            jmax: Some(32),
            h1_type: 77,
            h2_type: 88,
            s1_pad: 12,
            s2_pad: 16,
            per_probe_timeout: Duration::from_millis(400),
            deadline: Instant::now() + Duration::from_secs(3),
            ..NativeScanOptions::default()
        };
        assert!(
            probe_single_udp_wg(awg20_addr, "awg20", &keys, &opts_h)
                .await
                .is_some(),
            "awg20 handshake must honor custom h1/h2/s1/s2 overrides"
        );
        assert!(
            probe_single_udp_wg(awg20_addr, "wg", &keys, &opts_h)
                .await
                .is_none(),
            "wg probe must ignore AWG h1/h2/s1/s2 options"
        );
    }
}
