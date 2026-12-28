//! DNS Path Doctor: RFC 1035 RCODE classification, RFC 7766 TCP fallback on `TC=1`,
//! non-mutating bootstrap probing, FakeIP loop/collision checks, and DNS-vs-proxy fault isolation.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream as TokioTcpStream, UdpSocket};

use crate::diagnostics::DoctorFinding;
use crate::store::{GlobalSettings, cidrs_overlap, parse_ipv4_cidr};

const DEFAULT_PROBE_DOMAIN: &str = "connectivitycheck.gstatic.com";
const DNS_PROBE_TIMEOUT_MS: u64 = 1000;
const BOOTSTRAP_TIMEOUT_MS: u64 = 1200;
const MAX_TCP_DNS_MESSAGE_BYTES: usize = 4096;
pub(crate) const MAX_BOOTSTRAP_PROBES: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DnsPathClassification {
    Ok,
    FakeIpMapped,
    Timeout,
    Servfail,
    Nxdomain,
    Refused,
    Truncated,
    Malformed,
}

impl DnsPathClassification {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::FakeIpMapped => "fakeip_mapped",
            Self::Timeout => "timeout",
            Self::Servfail => "servfail",
            Self::Nxdomain => "nxdomain",
            Self::Refused => "refused",
            Self::Truncated => "truncated",
            Self::Malformed => "malformed",
        }
    }

    pub fn is_healthy_response(self) -> bool {
        matches!(self, Self::Ok | Self::FakeIpMapped)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DnsProbeObservation {
    pub target: String,
    pub domain: String,
    pub classification: String,
    pub rcode: Option<u8>,
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp_fallback_ok: Option<bool>,
    pub answers_v4: Vec<String>,
    pub latency_ms: u64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BootstrapReachabilityEntry {
    pub server: String,
    pub reachable: bool,
    pub latency_ms: u64,
    pub fakeip_loop: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct DnsPathReport {
    pub verdict: String,
    pub verdict_summary_en: String,
    pub verdict_summary_ru: String,
    pub local_probe: Option<DnsProbeObservation>,
    pub bootstrap_probes: Vec<BootstrapReachabilityEntry>,
    pub fakeip_cidr_collision: bool,
    pub fakeip_collision_detail: Option<String>,
    pub bootstrap_fakeip_loop: bool,
    pub dns_upstream_errors: u64,
    pub proxy_fault_present: bool,
}

pub fn encode_dns_a_query(txid: u16, domain: &str) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(64);
    pkt.extend_from_slice(&txid.to_be_bytes());
    pkt.extend_from_slice(&0x0100u16.to_be_bytes());
    pkt.extend_from_slice(&1u16.to_be_bytes());
    pkt.extend_from_slice(&0u16.to_be_bytes());
    pkt.extend_from_slice(&0u16.to_be_bytes());
    pkt.extend_from_slice(&0u16.to_be_bytes());
    for label in domain.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 {
            continue;
        }
        pkt.push(label.len() as u8);
        pkt.extend_from_slice(label.as_bytes());
    }
    pkt.push(0);
    pkt.extend_from_slice(&1u16.to_be_bytes());
    pkt.extend_from_slice(&1u16.to_be_bytes());
    pkt
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedDnsResponse {
    pub classification: DnsPathClassification,
    pub rcode: Option<u8>,
    pub truncated: bool,
    pub answers_v4: Vec<Ipv4Addr>,
}

fn skip_dns_name(packet: &[u8], mut offset: usize) -> Option<usize> {
    let mut jumped = false;
    let mut end_offset = offset;
    for _ in 0..64 {
        let len = *packet.get(offset)?;
        if len == 0 {
            if !jumped {
                end_offset = offset + 1;
            }
            return Some(end_offset);
        }
        if (len & 0xC0) == 0xC0 {
            let b2 = *packet.get(offset + 1)?;
            let ptr = (usize::from(len & 0x3F) << 8) | usize::from(b2);
            if ptr >= packet.len() {
                return None;
            }
            if !jumped {
                end_offset = offset + 2;
                jumped = true;
            }
            offset = ptr;
        } else if (len & 0xC0) == 0 {
            let next = offset + 1 + usize::from(len);
            if next > packet.len() {
                return None;
            }
            offset = next;
            if !jumped {
                end_offset = offset;
            }
        } else {
            return None;
        }
    }
    None
}

fn ipv4_in_cidr(ip: Ipv4Addr, net: u32, prefix: u8) -> bool {
    let mask = if prefix == 0 {
        0u32
    } else {
        !0u32 << (32 - u32::from(prefix))
    };
    (u32::from(ip) & mask) == net
}

/// Safely decode an RFC 1035 DNS UDP/TCP response without allocating unbounded memory.
pub fn decode_dns_a_response(
    packet: &[u8],
    expected_txid: u16,
    fakeip_cidr: &str,
) -> DecodedDnsResponse {
    if packet.len() < 12 {
        return DecodedDnsResponse {
            classification: DnsPathClassification::Malformed,
            rcode: None,
            truncated: false,
            answers_v4: Vec::new(),
        };
    }
    let resp_txid = u16::from_be_bytes([packet[0], packet[1]]);
    let is_response = (packet[2] & 0x80) != 0;
    if resp_txid != expected_txid || !is_response {
        return DecodedDnsResponse {
            classification: DnsPathClassification::Malformed,
            rcode: None,
            truncated: false,
            answers_v4: Vec::new(),
        };
    }

    let truncated = (packet[2] & 0x02) != 0;
    let rcode = packet[3] & 0x0F;
    let qdcount = u16::from_be_bytes([packet[4], packet[5]]);
    let ancount = u16::from_be_bytes([packet[6], packet[7]]);

    let mut cursor = 12usize;
    let mut answers_v4 = Vec::new();
    let mut parse_ok = true;

    for _ in 0..qdcount.min(8) {
        let Some(after_qname) = skip_dns_name(packet, cursor) else {
            parse_ok = false;
            break;
        };
        if after_qname + 4 > packet.len() {
            parse_ok = false;
            break;
        }
        cursor = after_qname + 4;
    }

    if parse_ok {
        for _ in 0..ancount.min(32) {
            let Some(after_name) = skip_dns_name(packet, cursor) else {
                parse_ok = false;
                break;
            };
            if after_name + 10 > packet.len() {
                parse_ok = false;
                break;
            }
            let rtype = u16::from_be_bytes([packet[after_name], packet[after_name + 1]]);
            let rclass = u16::from_be_bytes([packet[after_name + 2], packet[after_name + 3]]);
            let rdlen = usize::from(u16::from_be_bytes([
                packet[after_name + 8],
                packet[after_name + 9],
            ]));
            let rdata_start = after_name + 10;
            let Some(rdata_end) = rdata_start.checked_add(rdlen) else {
                parse_ok = false;
                break;
            };
            if rdata_end > packet.len() {
                parse_ok = false;
                break;
            }
            if rtype == 1 && rclass == 1 && rdlen == 4 {
                answers_v4.push(Ipv4Addr::new(
                    packet[rdata_start],
                    packet[rdata_start + 1],
                    packet[rdata_start + 2],
                    packet[rdata_start + 3],
                ));
            }
            cursor = rdata_end;
        }
    }

    if rcode == 0 && truncated {
        return DecodedDnsResponse {
            classification: DnsPathClassification::Truncated,
            rcode: Some(rcode),
            truncated: true,
            answers_v4,
        };
    }

    if !parse_ok && rcode == 0 {
        return DecodedDnsResponse {
            classification: DnsPathClassification::Malformed,
            rcode: Some(rcode),
            truncated,
            answers_v4,
        };
    }

    let classification = match rcode {
        2 => DnsPathClassification::Servfail,
        3 => DnsPathClassification::Nxdomain,
        5 => DnsPathClassification::Refused,
        0 if truncated => DnsPathClassification::Truncated,
        0 => {
            if let Some((net, prefix)) = parse_ipv4_cidr(fakeip_cidr)
                && answers_v4.iter().any(|ip| ipv4_in_cidr(*ip, net, prefix))
            {
                DnsPathClassification::FakeIpMapped
            } else {
                DnsPathClassification::Ok
            }
        }
        _ => DnsPathClassification::Malformed,
    };

    DecodedDnsResponse {
        classification,
        rcode: Some(rcode),
        truncated,
        answers_v4,
    }
}

pub fn check_fakeip_cidr_collision(fakeip_cidr: &str) -> Option<String> {
    let reserved = [
        ("10.0.0.0/8", "RFC1918 10.0.0.0/8"),
        ("172.16.0.0/12", "RFC1918 172.16.0.0/12"),
        ("192.168.0.0/16", "RFC1918 192.168.0.0/16"),
        ("127.0.0.0/8", "Loopback 127.0.0.0/8"),
    ];
    let cidr = fakeip_cidr.trim();
    if cidr.is_empty() {
        return None;
    }
    for (res_cidr, label) in reserved {
        if cidrs_overlap(cidr, res_cidr) {
            return Some(format!(
                "FakeIP range '{cidr}' overlaps private/reserved {label}"
            ));
        }
    }
    None
}

fn observation_from_error(
    addr: SocketAddr,
    domain: &str,
    classification: DnsPathClassification,
    latency_ms: u64,
    error: String,
) -> DnsProbeObservation {
    DnsProbeObservation {
        target: addr.to_string(),
        domain: domain.to_string(),
        classification: classification.as_str().to_string(),
        rcode: None,
        truncated: false,
        tcp_fallback_ok: None,
        answers_v4: Vec::new(),
        latency_ms,
        error: Some(error),
    }
}

/// Probe a DNS UDP endpoint once and classify the response strictly without mutating state.
pub async fn probe_dns_udp_classified(
    addr: SocketAddr,
    domain: &str,
    fakeip_cidr: &str,
) -> DnsProbeObservation {
    let bind_addr: SocketAddr = if addr.is_ipv6() {
        SocketAddr::new(IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED), 0)
    } else {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0)
    };
    let t0 = Instant::now();
    let Ok(sock) = UdpSocket::bind(bind_addr).await else {
        return observation_from_error(
            addr,
            domain,
            DnsPathClassification::Malformed,
            0,
            "udp bind failed".to_string(),
        );
    };
    if let Err(e) = sock.connect(addr).await {
        return observation_from_error(
            addr,
            domain,
            DnsPathClassification::Timeout,
            u64::try_from(t0.elapsed().as_millis()).unwrap_or(DNS_PROBE_TIMEOUT_MS),
            format!("udp connect: {e}"),
        );
    }

    let txid: u16 = rand::random();
    let pkt = encode_dns_a_query(txid, domain);
    if let Err(e) = sock.send(&pkt).await {
        return observation_from_error(
            addr,
            domain,
            DnsPathClassification::Timeout,
            u64::try_from(t0.elapsed().as_millis()).unwrap_or(DNS_PROBE_TIMEOUT_MS),
            format!("udp send: {e}"),
        );
    }

    let mut buf = [0u8; 1024];
    match tokio::time::timeout(
        Duration::from_millis(DNS_PROBE_TIMEOUT_MS),
        sock.recv(&mut buf),
    )
    .await
    {
        Ok(Ok(n)) => {
            let ms = u64::try_from(t0.elapsed().as_millis()).unwrap_or(DNS_PROBE_TIMEOUT_MS);
            let decoded = decode_dns_a_response(&buf[..n], txid, fakeip_cidr);
            DnsProbeObservation {
                target: addr.to_string(),
                domain: domain.to_string(),
                classification: decoded.classification.as_str().to_string(),
                rcode: decoded.rcode,
                truncated: decoded.truncated,
                tcp_fallback_ok: None,
                answers_v4: decoded.answers_v4.iter().map(ToString::to_string).collect(),
                latency_ms: ms,
                error: if decoded.classification.is_healthy_response() {
                    None
                } else {
                    Some(format!(
                        "DNS path returned {}",
                        decoded.classification.as_str()
                    ))
                },
            }
        }
        Ok(Err(e)) => observation_from_error(
            addr,
            domain,
            DnsPathClassification::Timeout,
            u64::try_from(t0.elapsed().as_millis()).unwrap_or(DNS_PROBE_TIMEOUT_MS),
            format!("udp recv: {e}"),
        ),
        Err(_) => observation_from_error(
            addr,
            domain,
            DnsPathClassification::Timeout,
            DNS_PROBE_TIMEOUT_MS,
            "DNS UDP query timed out".to_string(),
        ),
    }
}

/// Probe an RFC 7766 DNS-over-TCP endpoint (2-byte length prefix) cleanly within bounded memory.
pub async fn probe_dns_tcp_classified(
    addr: SocketAddr,
    domain: &str,
    fakeip_cidr: &str,
) -> Result<DnsProbeObservation, String> {
    let t0 = Instant::now();
    let timeout_dur = Duration::from_millis(DNS_PROBE_TIMEOUT_MS);
    let mut stream = tokio::time::timeout(timeout_dur, TokioTcpStream::connect(addr))
        .await
        .map_err(|_| "tcp connect timed out".to_string())?
        .map_err(|e| format!("tcp connect: {e}"))?;

    let txid: u16 = rand::random();
    let pkt = encode_dns_a_query(txid, domain);
    let len_hdr = u16::try_from(pkt.len())
        .map_err(|_| "dns query exceeds u16 length".to_string())?
        .to_be_bytes();
    let mut framed = Vec::with_capacity(2 + pkt.len());
    framed.extend_from_slice(&len_hdr);
    framed.extend_from_slice(&pkt);

    tokio::time::timeout(timeout_dur, stream.write_all(&framed))
        .await
        .map_err(|_| "tcp write timed out".to_string())?
        .map_err(|e| format!("tcp write: {e}"))?;

    let mut resp_len_buf = [0u8; 2];
    tokio::time::timeout(timeout_dur, stream.read_exact(&mut resp_len_buf))
        .await
        .map_err(|_| "tcp read length timed out".to_string())?
        .map_err(|e| format!("tcp read length: {e}"))?;
    let resp_len = usize::from(u16::from_be_bytes(resp_len_buf));
    if resp_len == 0 || resp_len > MAX_TCP_DNS_MESSAGE_BYTES {
        return Err(format!("invalid DNS TCP response length {resp_len}"));
    }

    let mut resp_buf = vec![0u8; resp_len];
    tokio::time::timeout(timeout_dur, stream.read_exact(&mut resp_buf))
        .await
        .map_err(|_| "tcp read body timed out".to_string())?
        .map_err(|e| format!("tcp read body: {e}"))?;

    let ms = u64::try_from(t0.elapsed().as_millis()).unwrap_or(DNS_PROBE_TIMEOUT_MS);
    let decoded = decode_dns_a_response(&resp_buf, txid, fakeip_cidr);
    Ok(DnsProbeObservation {
        target: addr.to_string(),
        domain: domain.to_string(),
        classification: decoded.classification.as_str().to_string(),
        rcode: decoded.rcode,
        truncated: decoded.truncated,
        tcp_fallback_ok: Some(decoded.classification.is_healthy_response()),
        answers_v4: decoded.answers_v4.iter().map(ToString::to_string).collect(),
        latency_ms: ms,
        error: if decoded.classification.is_healthy_response() {
            None
        } else {
            Some(format!(
                "DNS TCP path returned {}",
                decoded.classification.as_str()
            ))
        },
    })
}

/// Probe DNS over UDP first, automatically performing RFC 7766 TCP fallback whenever UDP sets `TC=1`.
pub async fn probe_dns_with_tcp_fallback(
    addr: SocketAddr,
    domain: &str,
    fakeip_cidr: &str,
) -> DnsProbeObservation {
    let mut udp_obs = probe_dns_udp_classified(addr, domain, fakeip_cidr).await;
    if udp_obs.classification != DnsPathClassification::Truncated.as_str() {
        return udp_obs;
    }

    match probe_dns_tcp_classified(addr, domain, fakeip_cidr).await {
        Ok(mut tcp_obs) => {
            tcp_obs.truncated = true;
            tcp_obs.latency_ms = udp_obs.latency_ms.saturating_add(tcp_obs.latency_ms);
            if matches!(tcp_obs.classification.as_str(), "ok" | "fakeip_mapped") {
                tcp_obs.tcp_fallback_ok = Some(true);
                tcp_obs.error = None;
            } else {
                tcp_obs.tcp_fallback_ok = Some(false);
            }
            tcp_obs
        }
        Err(err) => {
            udp_obs.tcp_fallback_ok = Some(false);
            udp_obs.error = Some(format!(
                "DNS path returned truncated (TC=1); TCP fallback failed: {err}"
            ));
            udp_obs
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BootstrapEndpointKind {
    Udp(SocketAddr),
    Tcp(SocketAddr),
    Invalid(String),
}

pub fn parse_bootstrap_endpoint(raw: &str) -> BootstrapEndpointKind {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return BootstrapEndpointKind::Invalid("empty bootstrap server".to_string());
    }
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        return BootstrapEndpointKind::Udp(SocketAddr::new(ip, 53));
    }
    if let Ok(sa) = trimmed.parse::<SocketAddr>() {
        return BootstrapEndpointKind::Udp(sa);
    }
    let (scheme, rest) = trimmed
        .split_once("://")
        .map_or(("", trimmed), |(s, r)| (s.trim(), r.trim()));
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    if authority.is_empty() {
        return BootstrapEndpointKind::Invalid(format!("invalid bootstrap '{trimmed}'"));
    }
    let default_port: u16 = match scheme.to_ascii_lowercase().as_str() {
        "https" | "h3" | "doh" => 443,
        "tls" | "dot" | "quic" | "doq" => 853,
        "tcp" => 53,
        "" | "udp" => 53,
        _ => 53,
    };
    let parsed_sa = authority.parse::<SocketAddr>().ok().or_else(|| {
        authority
            .parse::<IpAddr>()
            .ok()
            .map(|ip| SocketAddr::new(ip, default_port))
    });
    let Some(sa) = parsed_sa else {
        return BootstrapEndpointKind::Invalid(format!(
            "bootstrap '{trimmed}' requires static IP (non-mutating check skips hostname resolution)"
        ));
    };
    match scheme.to_ascii_lowercase().as_str() {
        "https" | "h3" | "doh" | "tls" | "dot" | "quic" | "doq" | "tcp" => {
            BootstrapEndpointKind::Tcp(sa)
        }
        _ => BootstrapEndpointKind::Udp(sa),
    }
}

/// Perform non-mutating reachability probes on up to `MAX_BOOTSTRAP_PROBES` bootstrap servers.
pub async fn probe_bootstrap_servers(
    servers: &[String],
    fakeip_cidr: &str,
) -> Vec<BootstrapReachabilityEntry> {
    let mut results = Vec::new();
    for raw in servers.iter().take(MAX_BOOTSTRAP_PROBES) {
        match parse_bootstrap_endpoint(raw) {
            BootstrapEndpointKind::Udp(addr) => {
                let obs =
                    probe_dns_with_tcp_fallback(addr, DEFAULT_PROBE_DOMAIN, fakeip_cidr).await;
                let fakeip_loop =
                    obs.classification == DnsPathClassification::FakeIpMapped.as_str();
                let ok = obs.classification == DnsPathClassification::Ok.as_str();
                results.push(BootstrapReachabilityEntry {
                    server: raw.clone(),
                    reachable: ok || fakeip_loop,
                    latency_ms: obs.latency_ms,
                    fakeip_loop,
                    detail: if fakeip_loop {
                        if obs.truncated && obs.tcp_fallback_ok == Some(true) {
                            format!(
                                "truncated (UDP TC=1, TCP fallback OK) bootstrap {addr} returned FakeIP addresses ({})",
                                obs.answers_v4.join(", ")
                            )
                        } else {
                            format!(
                                "bootstrap {addr} returned FakeIP addresses ({})",
                                obs.answers_v4.join(", ")
                            )
                        }
                    } else if ok {
                        if obs.truncated && obs.tcp_fallback_ok == Some(true) {
                            format!("truncated (UDP TC=1, TCP fallback OK in {}ms)", obs.latency_ms)
                        } else {
                            format!("UDP A reply in {}ms", obs.latency_ms)
                        }
                    } else {
                        format!("{} ({})", obs.classification, obs.error.unwrap_or_default())
                    },
                });
            }
            BootstrapEndpointKind::Tcp(addr) => {
                let t0 = Instant::now();
                let res = tokio::task::spawn_blocking(move || {
                    TcpStream::connect_timeout(&addr, Duration::from_millis(BOOTSTRAP_TIMEOUT_MS))
                })
                .await;
                let ms = u64::try_from(t0.elapsed().as_millis()).unwrap_or(BOOTSTRAP_TIMEOUT_MS);
                let ok = matches!(res, Ok(Ok(_)));
                results.push(BootstrapReachabilityEntry {
                    server: raw.clone(),
                    reachable: ok,
                    latency_ms: ms,
                    fakeip_loop: false,
                    detail: if ok {
                        format!("TCP reachability to {addr} OK ({ms}ms)")
                    } else {
                        format!("TCP reachability to {addr} failed")
                    },
                });
            }
            BootstrapEndpointKind::Invalid(msg) => {
                results.push(BootstrapReachabilityEntry {
                    server: raw.clone(),
                    reachable: false,
                    latency_ms: 0,
                    fakeip_loop: false,
                    detail: msg,
                });
            }
        }
    }
    results
}

#[allow(clippy::too_many_arguments)]
pub fn classify_dns_vs_proxy(
    wan_healthy: bool,
    core_running: bool,
    local_probe: Option<&DnsProbeObservation>,
    bootstrap_probes: &[BootstrapReachabilityEntry],
    fakeip_collision_detail: Option<String>,
    dns_upstream_errors: u64,
    proxy_fault_present: bool,
) -> DnsPathReport {
    let bootstrap_fakeip_loop = bootstrap_probes.iter().any(|b| b.fakeip_loop);
    let fakeip_cidr_collision = fakeip_collision_detail.is_some();

    let local_succeeded =
        local_probe.is_some_and(|p| matches!(p.classification.as_str(), "ok" | "fakeip_mapped"));
    let local_failed = local_probe.is_some() && !local_succeeded;
    let all_bootstrap_failed = !bootstrap_probes.is_empty()
        && bootstrap_probes
            .iter()
            .all(|b| !b.reachable && !b.detail.contains("static IP"));

    let (verdict, summary_en, summary_ru) = if !wan_healthy {
        (
            "wan_down",
            "WAN is offline; DNS path and proxy failures are suppressed.",
            "WAN недоступен; сбои DNS-пути и прокси подавлены.",
        )
    } else if bootstrap_fakeip_loop || fakeip_cidr_collision {
        (
            "fakeip_loop_or_collision",
            "FakeIP loop or private subnet CIDR collision detected on DNS path.",
            "Обнаружена петля FakeIP или коллизия подсети FakeIP на DNS-пути.",
        )
    } else if all_bootstrap_failed {
        (
            "bootstrap_unreachable",
            "Configured Bootstrap DNS servers are unreachable; isolate DoH/DoT/domain node resolution first.",
            "Bootstrap DNS-серверы недоступны; устраните доступность Bootstrap DNS до диагностики узлов.",
        )
    } else if !core_running || local_failed || (!local_succeeded && dns_upstream_errors >= 5) {
        (
            "local_dns_fault",
            "Local DNS path is failing independently of tunnel selection.",
            "Локальный DNS-путь сбоит независимо от выбранного прокси-узла.",
        )
    } else if proxy_fault_present {
        (
            "proxy_only_fault",
            "Local DNS path passed cleanly; faults are isolated to proxy tunnel transport.",
            "DNS-путь работает корректно; сбои изолированы в прокси-туннеле.",
        )
    } else {
        (
            "healthy",
            "Local DNS, Bootstrap DNS, and FakeIP checks passed.",
            "Локальный DNS, Bootstrap DNS и защита FakeIP работают штатно.",
        )
    };

    DnsPathReport {
        verdict: verdict.to_string(),
        verdict_summary_en: summary_en.to_string(),
        verdict_summary_ru: summary_ru.to_string(),
        local_probe: local_probe.cloned(),
        bootstrap_probes: bootstrap_probes.to_vec(),
        fakeip_cidr_collision,
        fakeip_collision_detail,
        bootstrap_fakeip_loop,
        dns_upstream_errors,
        proxy_fault_present,
    }
}

/// Execute a non-mutating DNS Path Doctor audit using an explicit slice of bootstrap DNS servers
/// (safe to call even when `RouterStoreData` came from a compact `DoctorStoreSnapshot`).
pub async fn run_dns_path_audit_with_bootstrap(
    local_dns_addr: SocketAddr,
    settings: &GlobalSettings,
    bootstrap_servers: &[String],
    core_running: bool,
    wan_healthy: bool,
    dns_upstream_errors: u64,
    proxy_fault_present: bool,
) -> DnsPathReport {
    let fakeip_cidr = if settings.fakeip_enabled {
        settings.fakeip_inet4_range.as_str()
    } else {
        ""
    };
    let local_probe = if core_running {
        Some(probe_dns_with_tcp_fallback(local_dns_addr, DEFAULT_PROBE_DOMAIN, fakeip_cidr).await)
    } else {
        None
    };
    let bootstrap_probes = if wan_healthy && !bootstrap_servers.is_empty() {
        probe_bootstrap_servers(bootstrap_servers, fakeip_cidr).await
    } else {
        Vec::new()
    };
    let collision = if settings.fakeip_enabled {
        check_fakeip_cidr_collision(&settings.fakeip_inet4_range)
    } else {
        None
    };

    classify_dns_vs_proxy(
        wan_healthy,
        core_running,
        local_probe.as_ref(),
        &bootstrap_probes,
        collision,
        dns_upstream_errors,
        proxy_fault_present,
    )
}

/// Execute a non-mutating DNS Path Doctor audit using configured settings.
pub async fn run_dns_path_audit(
    local_dns_addr: SocketAddr,
    settings: &GlobalSettings,
    core_running: bool,
    wan_healthy: bool,
    dns_upstream_errors: u64,
    proxy_fault_present: bool,
) -> DnsPathReport {
    run_dns_path_audit_with_bootstrap(
        local_dns_addr,
        settings,
        &settings.bootstrap_dns_servers,
        core_running,
        wan_healthy,
        dns_upstream_errors,
        proxy_fault_present,
    )
    .await
}

/// Emit deterministic Local Doctor findings from `DnsPathReport`.
pub fn append_dns_path_findings(
    findings: &mut Vec<DoctorFinding>,
    report: &DnsPathReport,
    en: bool,
) {
    if report.bootstrap_fakeip_loop {
        findings.push(DoctorFinding {
            id: "dns_bootstrap_fakeip_loop".to_string(),
            severity: "critical".to_string(),
            subsystem: "dns".to_string(),
            title: if en {
                "Bootstrap DNS returned FakeIP addresses (routing loop)".to_string()
            } else {
                "Bootstrap DNS вернул адреса FakeIP (петля маршрутизации)".to_string()
            },
            detail: if en {
                "Bootstrap DNS queries are intercepted by FakeIP instead of bypassing tunnel DNS."
                    .to_string()
            } else {
                "Запросы к Bootstrap DNS перехватываются FakeIP вместо прямого маршрута."
                    .to_string()
            },
            quick_fix_id: "fix_bootstrap_dns".to_string(),
            quick_fix_label: if en {
                "Reset Bootstrap DNS".to_string()
            } else {
                "Сбросить Bootstrap DNS".to_string()
            },
            evidence: json!({ "bootstrap_probes": report.bootstrap_probes }),
            ..Default::default()
        });
    }

    if report.fakeip_cidr_collision
        && let Some(ref detail) = report.fakeip_collision_detail
    {
        findings.push(DoctorFinding {
            id: "dns_fakeip_subnet_collision".to_string(),
            severity: "warning".to_string(),
            subsystem: "dns".to_string(),
            title: if en {
                "FakeIP CIDR overlaps local/private network range".to_string()
            } else {
                "Подсеть FakeIP пересекается с локальным диапазоном".to_string()
            },
            detail: detail.clone(),
            quick_fix_id: "fix_fakeip_cidr".to_string(),
            quick_fix_label: if en {
                "Select non-overlapping FakeIP CIDR".to_string()
            } else {
                "Подобрать неконфликтный диапазон FakeIP".to_string()
            },
            ..Default::default()
        });
    }

    if let Some(ref obs) = report.local_probe
        && !matches!(obs.classification.as_str(), "ok" | "fakeip_mapped")
    {
        let cls_upper = obs.classification.to_ascii_uppercase();
        findings.push(DoctorFinding {
            id: format!("dns_path_{}", obs.classification),
            severity: if matches!(
                obs.classification.as_str(),
                "timeout" | "servfail" | "refused"
            ) {
                "critical".to_string()
            } else {
                "warning".to_string()
            },
            subsystem: "dns".to_string(),
            title: if en {
                format!("DNS path probe returned {cls_upper} ({})", obs.target)
            } else {
                format!("DNS-проба вернула {cls_upper} ({})", obs.target)
            },
            detail: format!(
                "{} (domain={}, latency={}ms, tc={}, answers=[{}])",
                obs.error.as_deref().unwrap_or(&cls_upper),
                obs.domain,
                obs.latency_ms,
                obs.truncated,
                obs.answers_v4.join(", ")
            ),
            quick_fix_id: "flush_core_dns".to_string(),
            quick_fix_label: if en {
                "Flush Core DNS cache".to_string()
            } else {
                "Сбросить кэш DNS ядра".to_string()
            },
            evidence: json!(obs),
            ..Default::default()
        });
    }

    if report.verdict == "bootstrap_unreachable" {
        findings.push(DoctorFinding {
            id: "dns_bootstrap_unreachable".to_string(),
            severity: "warning".to_string(),
            subsystem: "dns".to_string(),
            title: if en {
                "Configured Bootstrap DNS servers are unreachable".to_string()
            } else {
                "Настроенные Bootstrap DNS-серверы недоступны".to_string()
            },
            detail: if en {
                report.verdict_summary_en.clone()
            } else {
                report.verdict_summary_ru.clone()
            },
            quick_fix_id: "fix_bootstrap_dns".to_string(),
            quick_fix_label: if en {
                "Reset Bootstrap DNS".to_string()
            } else {
                "Сбросить Bootstrap DNS".to_string()
            },
            evidence: json!({ "bootstrap_probes": report.bootstrap_probes }),
            ..Default::default()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    fn build_dns_reply(txid: u16, rcode: u8, truncated: bool, a_ips: &[Ipv4Addr]) -> Vec<u8> {
        let mut resp = encode_dns_a_query(txid, DEFAULT_PROBE_DOMAIN);
        resp[2] = 0x81 | if truncated { 0x02 } else { 0x00 };
        resp[3] = 0x80 | (rcode & 0x0F);
        let ans_count = a_ips.len() as u16;
        resp[6..8].copy_from_slice(&ans_count.to_be_bytes());
        for ip in a_ips {
            resp.extend_from_slice(&[0xC0, 0x0C]);
            resp.extend_from_slice(&1u16.to_be_bytes());
            resp.extend_from_slice(&1u16.to_be_bytes());
            resp.extend_from_slice(&60u32.to_be_bytes());
            resp.extend_from_slice(&4u16.to_be_bytes());
            resp.extend_from_slice(&ip.octets());
        }
        resp
    }

    #[test]
    fn test_decode_all_dns_classifications() {
        let tx = 0x1234;
        let fakeip_cidr = "198.18.0.0/15";

        let ok_pkt = build_dns_reply(tx, 0, false, &[Ipv4Addr::new(142, 250, 74, 46)]);
        let dec_ok = decode_dns_a_response(&ok_pkt, tx, fakeip_cidr);
        assert_eq!(dec_ok.classification, DnsPathClassification::Ok);
        assert_eq!(dec_ok.answers_v4, vec![Ipv4Addr::new(142, 250, 74, 46)]);

        let fip_pkt = build_dns_reply(tx, 0, false, &[Ipv4Addr::new(198, 18, 0, 42)]);
        assert_eq!(
            decode_dns_a_response(&fip_pkt, tx, fakeip_cidr).classification,
            DnsPathClassification::FakeIpMapped
        );

        let sf_pkt = build_dns_reply(tx, 2, false, &[]);
        assert_eq!(
            decode_dns_a_response(&sf_pkt, tx, fakeip_cidr).classification,
            DnsPathClassification::Servfail
        );

        let nx_pkt = build_dns_reply(tx, 3, false, &[]);
        assert_eq!(
            decode_dns_a_response(&nx_pkt, tx, fakeip_cidr).classification,
            DnsPathClassification::Nxdomain
        );

        let ref_pkt = build_dns_reply(tx, 5, false, &[]);
        assert_eq!(
            decode_dns_a_response(&ref_pkt, tx, fakeip_cidr).classification,
            DnsPathClassification::Refused
        );

        let tc_pkt = build_dns_reply(tx, 0, true, &[]);
        assert_eq!(
            decode_dns_a_response(&tc_pkt, tx, fakeip_cidr).classification,
            DnsPathClassification::Truncated
        );

        assert_eq!(
            decode_dns_a_response(&[0x01, 0x02], tx, fakeip_cidr).classification,
            DnsPathClassification::Malformed
        );
    }

    #[test]
    fn test_fakeip_collision_and_dns_vs_proxy_isolation() {
        assert!(check_fakeip_cidr_collision("198.18.0.0/15").is_none());
        assert!(check_fakeip_cidr_collision("192.168.100.0/24").is_some());
        assert!(check_fakeip_cidr_collision("10.128.0.0/16").is_some());

        let healthy_local = DnsProbeObservation {
            target: "127.0.0.42:5353".into(),
            domain: DEFAULT_PROBE_DOMAIN.into(),
            classification: "fakeip_mapped".into(),
            rcode: Some(0),
            truncated: false,
            tcp_fallback_ok: None,
            answers_v4: vec!["198.18.0.10".into()],
            latency_ms: 2,
            error: None,
        };
        let bs_ok = vec![BootstrapReachabilityEntry {
            server: "1.1.1.1".into(),
            reachable: true,
            latency_ms: 8,
            fakeip_loop: false,
            detail: "ok".into(),
        }];
        let iso_proxy =
            classify_dns_vs_proxy(true, true, Some(&healthy_local), &bs_ok, None, 0, true);
        assert_eq!(iso_proxy.verdict, "proxy_only_fault");

        let recovered =
            classify_dns_vs_proxy(true, true, Some(&healthy_local), &bs_ok, None, 8, false);
        assert_eq!(recovered.verdict, "healthy");

        let fail_local = DnsProbeObservation {
            target: "127.0.0.42:5353".into(),
            domain: DEFAULT_PROBE_DOMAIN.into(),
            classification: "servfail".into(),
            rcode: Some(2),
            truncated: false,
            tcp_fallback_ok: None,
            answers_v4: Vec::new(),
            latency_ms: 4,
            error: Some("SERVFAIL".into()),
        };
        let iso_dns = classify_dns_vs_proxy(true, true, Some(&fail_local), &bs_ok, None, 3, true);
        assert_eq!(iso_dns.verdict, "local_dns_fault");

        let bs_loop = vec![BootstrapReachabilityEntry {
            server: "1.1.1.1".into(),
            reachable: true,
            latency_ms: 1,
            fakeip_loop: true,
            detail: "loop".into(),
        }];
        let iso_loop =
            classify_dns_vs_proxy(true, true, Some(&healthy_local), &bs_loop, None, 0, true);
        assert_eq!(iso_loop.verdict, "fakeip_loop_or_collision");
    }

    #[tokio::test]
    async fn test_live_ephemeral_udp_mock_dns_probes_servfail_fakeip_and_timeout() {
        async fn spawn_mock(
            rcode: Option<u8>,
            truncated: bool,
            reply_ip: Option<Ipv4Addr>,
        ) -> SocketAddr {
            let sock = UdpSocket::bind("127.0.0.1:0").await.expect("bind");
            let addr = sock.local_addr().expect("addr");
            tokio::spawn(async move {
                let mut buf = [0u8; 512];
                if let Ok((n, peer)) = sock.recv_from(&mut buf).await
                    && let Some(rc) = rcode
                    && n >= 12
                {
                    let txid = u16::from_be_bytes([buf[0], buf[1]]);
                    let ips: Vec<Ipv4Addr> = reply_ip.into_iter().collect();
                    let resp = build_dns_reply(txid, rc, truncated, &ips);
                    let _ = sock.send_to(&resp, peer).await;
                }
            });
            addr
        }

        let a_sf = spawn_mock(Some(2), false, None).await;
        let obs_sf = probe_dns_udp_classified(a_sf, DEFAULT_PROBE_DOMAIN, "198.18.0.0/15").await;
        assert_eq!(obs_sf.classification, "servfail");
        assert_eq!(obs_sf.rcode, Some(2));

        let a_fip = spawn_mock(Some(0), false, Some(Ipv4Addr::new(198, 18, 1, 7))).await;
        let obs_fip = probe_dns_udp_classified(a_fip, DEFAULT_PROBE_DOMAIN, "198.18.0.0/15").await;
        assert_eq!(obs_fip.classification, "fakeip_mapped");

        let silent_sock = UdpSocket::bind("127.0.0.1:0").await.expect("bind");
        let a_to = silent_sock.local_addr().expect("addr");
        let obs_to = probe_dns_udp_classified(a_to, DEFAULT_PROBE_DOMAIN, "198.18.0.0/15").await;
        assert_eq!(obs_to.classification, "timeout");
        drop(silent_sock);
    }

    #[tokio::test]
    async fn test_truncated_triggers_tcp_fallback_and_handles_tcp_success_and_failure() {
        // Case 1: UDP sets TC=1 and same host:port TCP listener answers cleanly with A record
        let tcp_listener = TcpListener::bind("127.0.0.1:0").await.expect("tcp bind");
        let shared_addr = tcp_listener.local_addr().expect("tcp addr");
        let udp_sock = UdpSocket::bind(shared_addr).await.expect("udp bind");

        tokio::spawn(async move {
            let mut ubuf = [0u8; 512];
            if let Ok((n, peer)) = udp_sock.recv_from(&mut ubuf).await
                && n >= 12
            {
                let txid = u16::from_be_bytes([ubuf[0], ubuf[1]]);
                let tc_resp = build_dns_reply(txid, 0, true, &[]);
                let _ = udp_sock.send_to(&tc_resp, peer).await;
            }
        });
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = tcp_listener.accept().await {
                let mut lbuf = [0u8; 2];
                if stream.read_exact(&mut lbuf).await.is_ok() {
                    let qlen = usize::from(u16::from_be_bytes(lbuf));
                    let mut qbuf = vec![0u8; qlen];
                    if stream.read_exact(&mut qbuf).await.is_ok() && qbuf.len() >= 12 {
                        let txid = u16::from_be_bytes([qbuf[0], qbuf[1]]);
                        let full_resp =
                            build_dns_reply(txid, 0, false, &[Ipv4Addr::new(93, 184, 216, 34)]);
                        let mut framed = Vec::with_capacity(2 + full_resp.len());
                        framed.extend_from_slice(&(full_resp.len() as u16).to_be_bytes());
                        framed.extend_from_slice(&full_resp);
                        let _ = stream.write_all(&framed).await;
                    }
                }
            }
        });

        let ok_obs =
            probe_dns_with_tcp_fallback(shared_addr, DEFAULT_PROBE_DOMAIN, "198.18.0.0/15").await;
        assert_eq!(ok_obs.classification, "ok");
        assert!(ok_obs.truncated);
        assert_eq!(ok_obs.tcp_fallback_ok, Some(true));
        assert_eq!(ok_obs.answers_v4, vec!["93.184.216.34"]);

        // Case 2: UDP sets TC=1 while TCP/53 refuses/fails — preserves `truncated` classification
        let udp_only = UdpSocket::bind("127.0.0.1:0").await.expect("udp only");
        let udp_only_addr = udp_only.local_addr().expect("addr");
        tokio::spawn(async move {
            let mut ubuf = [0u8; 512];
            if let Ok((n, peer)) = udp_only.recv_from(&mut ubuf).await
                && n >= 12
            {
                let txid = u16::from_be_bytes([ubuf[0], ubuf[1]]);
                let tc_resp = build_dns_reply(txid, 0, true, &[]);
                let _ = udp_only.send_to(&tc_resp, peer).await;
            }
        });
        let bs = probe_bootstrap_servers(&[udp_only_addr.to_string()], "198.18.0.0/15").await;
        assert_eq!(bs.len(), 1);
        assert!(!bs[0].reachable);
        assert!(bs[0].detail.contains("truncated"));
        assert!(bs[0].detail.contains("TCP fallback failed"));
    }

    #[test]
    fn test_decode_truncated_mid_rr_returns_truncated() {
        let mut resp = build_dns_reply(0x4242, 0, true, &[Ipv4Addr::new(93, 184, 216, 34)]);
        resp.truncate(resp.len().saturating_sub(3));
        let dec = decode_dns_a_response(&resp, 0x4242, "198.18.0.0/15");
        assert_eq!(dec.classification, DnsPathClassification::Truncated);
        assert!(dec.truncated);
    }

    #[test]
    fn test_causal_suppression_for_dns_path_and_wan_down() {
        use crate::diagnostics::{DoctorFinding, apply_causal_suppression};

        let mut findings = vec![
            DoctorFinding {
                id: "wan_down".into(),
                severity: "critical".into(),
                subsystem: "wan".into(),
                title: "WAN down".into(),
                ..Default::default()
            },
            DoctorFinding {
                id: "dns_path_timeout".into(),
                severity: "critical".into(),
                subsystem: "dns".into(),
                title: "DNS timeout".into(),
                ..Default::default()
            },
            DoctorFinding {
                id: "dns_bootstrap_unreachable".into(),
                severity: "warning".into(),
                subsystem: "dns".into(),
                title: "Bootstrap down".into(),
                ..Default::default()
            },
            DoctorFinding {
                id: "outbound_err_dns_fail_node1".into(),
                severity: "warning".into(),
                subsystem: "outbound".into(),
                title: "Node DNS fail".into(),
                ..Default::default()
            },
        ];
        apply_causal_suppression(&mut findings, false);
        assert_eq!(findings[1].suppressed_by.as_deref(), Some("wan_down"));
        assert_eq!(findings[2].suppressed_by.as_deref(), Some("wan_down"));
        assert_eq!(findings[3].suppressed_by.as_deref(), Some("wan_down"));

        let mut dns_root_only = vec![
            DoctorFinding {
                id: "dns_path_servfail".into(),
                severity: "critical".into(),
                subsystem: "dns".into(),
                title: "DNS SERVFAIL".into(),
                ..Default::default()
            },
            DoctorFinding {
                id: "outbound_err_dns_fail_node1".into(),
                severity: "warning".into(),
                subsystem: "outbound".into(),
                title: "Node DNS fail".into(),
                ..Default::default()
            },
        ];
        apply_causal_suppression(&mut dns_root_only, false);
        assert!(dns_root_only[0].root_cause);
        assert_eq!(
            dns_root_only[1].suppressed_by.as_deref(),
            Some("dns_path_root_cause")
        );
    }
}
